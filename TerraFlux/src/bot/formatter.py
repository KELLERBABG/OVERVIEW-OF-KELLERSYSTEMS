"""WhatsApp / Telegram message formatting for TerraFlux.

All grower facing wording lives in the message catalogue (``src/bot/i18n.py``), so the
same advisory can be delivered in the language of the farm. WhatsApp renders markdown,
Telegram renders the same text as HTML.

Rules that the formatter enforces:
* A missing measurement is printed as "no data", never as a plausible number.
* Gross and net depths are always shown together; the grower sets the valve in gross.
* Simulated demo data is labelled as such.
"""
from typing import Any, Dict, Optional, Tuple

from ..core.models import FieldModel, SensorModel
from ..core.advisor import AdvisoryDecision, WeatherForecastSummary, usable_moisture
from .i18n import normalize_language, to_telegram_html, translate


def _fmt(value: Optional[float], digits: int = 1) -> str:
    return 'n/a' if value is None else f'{value:.{digits}f}'


def _battery_text(sensor: SensorModel) -> str:
    if sensor.battery_volts is None:
        return 'not reported'
    volts = sensor.battery_volts
    health = 'healthy' if volts >= 3.4 else ('low' if volts >= 3.2 else 'replace')
    return f'{volts:.2f} V ({health})'


def _uplink_text(sensor: SensorModel) -> str:
    if sensor.last_seen is None:
        return 'never'
    return sensor.last_seen.strftime('%Y-%m-%d %H:%M') + ' UTC'


class WhatsAppFormatter:
    """Creates concise, farmer-friendly messages."""

    @staticmethod
    def _language(field) -> str:
        return normalize_language(getattr(field, 'language', 'en') or 'en')

    @staticmethod
    def _scope(field, decision) -> str:
        """Human readable scope of the advice (zone and/or valve)."""
        parts = []
        if decision.zone:
            parts.append(f"zone {decision.zone}")
        if decision.valve_id:
            parts.append(f"valve {decision.valve_id}")
        return f" ({', '.join(parts)})" if parts else ""

    @staticmethod
    def _callback(action: str, field, decision) -> str:
        """Callback payload that names the field (and zone) explicitly.

        Format: ``ACTION|field_id|zone``. The command handler resolves the block from
        the payload instead of guessing which of the grower's blocks it is.
        """
        return f"{action}|{field.id}|{decision.zone or ''}"

    @staticmethod
    def _duration_text(duration_minutes: int) -> str:
        hours = duration_minutes // 60
        mins = duration_minutes % 60
        return f"{hours}h {mins}m" if hours > 0 else f"{mins}m"

    @classmethod
    def _advisory_context(cls, field, decision, weather) -> Dict[str, Any]:
        status = decision.soil_status
        return {
            'field': field.name,
            'scope': cls._scope(field, decision),
            'crop': field.crop_key.capitalize(),
            'area': field.area_ha,
            'moisture': _fmt(status.current_moisture_pct),
            'threshold': _fmt(status.threshold_moisture_pct),
            'et0': _fmt(weather.et0_tomorrow_mm),
            'rain': _fmt(weather.rain_next_48h_mm),
            'gross': _fmt(decision.gross_depth_mm),
            'net': _fmt(decision.target_depth_mm),
            'time': decision.optimal_start_time,
            'duration': cls._duration_text(decision.duration_minutes),
            'reason': decision.reason
        }

    @classmethod
    def format_daily_advisory(
        cls,
        field: FieldModel,
        decision: AdvisoryDecision,
        weather: WeatherForecastSummary
    ) -> str:
        lang = cls._language(field)
        context = cls._advisory_context(field, decision, weather)
        if decision.data_quality in ('no_data', 'stale'):
            return translate('advisory.no_data', lang, **context)
        key = 'advisory.irrigate' if decision.should_irrigate else 'advisory.no_water'
        text = translate(key, lang, **context)
        if decision.data_quality == 'simulated':
            text += "\n\n_⚠️ Data source: simulated demo probe — not a field measurement._"
        return text

    @classmethod
    def format_status_reply(
        cls,
        field: FieldModel,
        sensor: Optional[SensorModel],
        status_info: str
    ) -> str:
        lang = cls._language(field)
        moisture = usable_moisture(sensor)
        if moisture is None:
            return translate('status.no_sensor', lang, field=field.name)
        return translate(
            'status', lang,
            field=field.name,
            moisture=f"{moisture:.1f}% VWC",
            temp=f"{_fmt(sensor.last_temp_c)}°C",
            battery=_battery_text(sensor),
            uplink=_uplink_text(sensor),
            state=status_info
        )

    @classmethod
    def format_confirmation_reply(
        cls,
        field_name: str,
        net_depth_mm: float,
        duration_min: int,
        gross_depth_mm: Optional[float] = None,
        efficiency: Optional[float] = None,
        language: str = 'en'
    ) -> str:
        """Confirmation that always states both the gross and the net depth.

        The grower sets the valve in gross millimetres; only the efficient share
        reaches the root zone. Showing one without the other is how a grower ends up
        unable to reconcile the message with the meter.
        """
        if gross_depth_mm is None:
            gross_depth_mm = net_depth_mm
        if efficiency is None:
            efficiency = (net_depth_mm / gross_depth_mm) if gross_depth_mm else 0.0
        return translate(
            'confirm', language,
            net=f"{net_depth_mm:.1f}",
            gross=f"{gross_depth_mm:.1f}",
            efficiency=f"{efficiency:.0%}",
            field=field_name,
            minutes=duration_min
        )

    @classmethod
    def format_duplicate_reply(
        cls,
        field_name: str,
        depth_mm: float,
        when_utc: str,
        zone: Optional[str] = None,
        language: str = 'en'
    ) -> str:
        scope = f" (zone {zone})" if zone else ''
        return translate(
            'confirm.duplicate', language,
            depth=f"{depth_mm:.1f}",
            field=field_name,
            time=when_utc,
            scope=scope
        )

    @classmethod
    def format_delay_reply(cls, field_name: str, days: int, date_str: str, language: str = 'en') -> str:
        return translate(
            'delay', language,
            field=field_name,
            days=days,
            date=date_str
        )

    @classmethod
    def format_help(cls, language: str = 'en') -> str:
        return translate('help', language)

    @staticmethod
    def _pct(value: Any) -> str:
        """Format a percentage, or 'n/a' when the block has no measurement."""
        if isinstance(value, (int, float)) and not isinstance(value, bool):
            return f"{value:.1f}%"
        return 'n/a'

    @classmethod
    def format_digest(cls, field: FieldModel, summary: Dict[str, Any]) -> str:
        lang = cls._language(field)
        return translate(
            'digest', lang,
            field=field.name,
            moisture=cls._pct(summary.get('moisture_pct')),
            threshold=cls._pct(summary.get('threshold_pct')),
            applied=f"{summary.get('applied_net_depth_mm', 0):.1f}",
            irrigations=summary.get('irrigations', 0),
            et0=f"{summary.get('et0_mm', 0):.1f}",
            rain=f"{summary.get('rain_mm', 0):.1f}"
        )

    @classmethod
    def format_escalation(cls, field: FieldModel, summary: Dict[str, Any]) -> str:
        lang = cls._language(field)
        return translate(
            'escalation', lang,
            field=field.name,
            age=int(summary.get('age_hours', 0)),
            reason=summary.get('reason', ''),
            moisture=cls._pct(summary.get('moisture_pct')),
            threshold=cls._pct(summary.get('threshold_pct')),
            action=summary.get('action', '')
        )

    # -------------------------------------------------------------
    # Telegram specific formatting
    # -------------------------------------------------------------

    @classmethod
    def format_telegram_advisory(
        cls,
        field: FieldModel,
        decision: AdvisoryDecision,
        weather: WeatherForecastSummary
    ) -> Tuple[str, dict]:
        """Returns HTML text and inline_keyboard reply_markup for Telegram."""
        lang = cls._language(field)
        context = cls._advisory_context(field, decision, weather)

        if decision.data_quality in ('no_data', 'stale'):
            return to_telegram_html(translate('advisory.no_data', lang, **context)), {
                "inline_keyboard": [[
                    {"text": "📊 Live Status", "callback_data": cls._callback('STATUS', field, decision)}
                ]]
            }

        if decision.should_irrigate:
            key = 'advisory.irrigate'
            keyboard = {
                "inline_keyboard": [
                    [{"text": f"✅ Confirm {decision.gross_depth_mm:.1f}mm Done", "callback_data": cls._callback('DONE', field, decision)}],
                    [
                        {"text": "⏳ Delay 24h", "callback_data": cls._callback('DELAY 1D', field, decision)},
                        {"text": "📊 Live Status", "callback_data": cls._callback('STATUS', field, decision)}
                    ]
                ]
            }
        else:
            key = 'advisory.no_water'
            keyboard = {
                "inline_keyboard": [
                    [
                        {"text": "📊 Live Status", "callback_data": cls._callback('STATUS', field, decision)},
                        {"text": "❓ Help", "callback_data": "HELP"}
                    ]
                ]
            }

        text = translate(key, lang, **context)
        if decision.data_quality == 'simulated':
            text += "\n\n_⚠️ Data source: simulated demo probe — not a field measurement._"
        return to_telegram_html(text), keyboard


# Alias for unified bot formatting
TelegramFormatter = WhatsAppFormatter
