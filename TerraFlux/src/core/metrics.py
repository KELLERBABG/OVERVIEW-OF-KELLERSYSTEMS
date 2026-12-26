"""Minimal dependency-free metrics.

A pilot does not need a metrics platform, but it does need to answer two questions
without manual SQL: "are advisories being delivered?" and "are probes still
reporting?". Counters are process-local (one API worker is the supported topology
until Postgres/Redis arrive); the scheduler is the only writer for dispatch metrics.
"""
import threading
from collections import defaultdict
from datetime import datetime, timezone
from typing import Dict, Tuple

_LOCK = threading.Lock()
_COUNTERS: Dict[Tuple[str, Tuple[Tuple[str, str], ...]], float] = defaultdict(float)
_GAUGES: Dict[str, float] = {}
_LAST_EVENTS: Dict[str, str] = {}


def inc(name: str, labels: Dict[str, str] = None, value: float = 1.0) -> None:
    key = (name, tuple(sorted((labels or {}).items())))
    with _LOCK:
        _COUNTERS[key] += value


def gauge(name: str, value: float) -> None:
    with _LOCK:
        _GAUGES[name] = float(value)


def mark_event(name: str, when: datetime = None) -> None:
    with _LOCK:
        _LAST_EVENTS[name] = (when or datetime.now(timezone.utc)).isoformat()


def snapshot() -> dict:
    with _LOCK:
        counters = [
            {'name': name, 'labels': dict(labels), 'value': value}
            for (name, labels), value in sorted(_COUNTERS.items(), key=lambda item: str(item[0]))
        ]
        return {
            'counters': counters,
            'gauges': dict(_GAUGES),
            'last_events': dict(_LAST_EVENTS),
        }


def reset() -> None:
    """Clear all metrics (tests, or a controlled restart)."""
    with _LOCK:
        _COUNTERS.clear()
        _GAUGES.clear()
        _LAST_EVENTS.clear()


def _escape_label(value: str) -> str:
    return str(value).replace('\\', '\\\\').replace('"', '\\"').replace('\n', '\\n')


def render_prometheus() -> str:
    """Render the counters in Prometheus text exposition format."""
    lines = []
    with _LOCK:
        counters = list(_COUNTERS.items())
        gauges = dict(_GAUGES)
    for (name, labels), value in sorted(counters, key=lambda item: str(item[0])):
        if labels:
            label_text = ','.join(f'{k}="{_escape_label(v)}"' for k, v in labels)
            lines.append(f'{name}{{{label_text}}} {value}')
        else:
            lines.append(f'{name} {value}')
    for name, value in sorted(gauges.items()):
        lines.append(f'{name} {value}')
    return '\n'.join(lines) + ('\n' if lines else '')
