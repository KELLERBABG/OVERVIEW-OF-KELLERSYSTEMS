// src/service/log.js — structured JSON logs, one line per event.
//
// Audio bytes, watermark keys and bearer tokens are never passed to the logger. The
// redactor is a second line of defence: any field named like a secret is replaced, and
// typed arrays are described by length instead of content, so a future caller cannot
// accidentally pipe a buffer into a log line.

const SECRET_KEYS = new Set(["key", "token", "authorization", "audio", "audiobase64", "pcm", "secret"]);

function redactValue(value) {
  if (ArrayBuffer.isView(value)) return { type: value.constructor.name, length: value.length };
  return value;
}

export function redact(fields = {}) {
  const out = {};
  for (const [name, value] of Object.entries(fields)) {
    if (SECRET_KEYS.has(String(name).toLowerCase())) {
      out[name] = "[redacted]";
    } else {
      out[name] = redactValue(value);
    }
  }
  return out;
}

/**
 * Creates a logger. `sink` receives one object per event; the default writes one JSON
 * line to stdout. `level` is "debug" | "info" | "warn" | "error".
 */
export function createLogger({ sink, level = "info" } = {}) {
  const order = { debug: 10, info: 20, warn: 30, error: 40 };
  const threshold = order[level] ?? 20;
  const write = sink ?? ((line) => process.stdout.write(`${JSON.stringify(line)}\n`));
  function emit(eventLevel, event, fields) {
    if ((order[eventLevel] ?? 20) < threshold) return;
    write({ ts: new Date().toISOString(), level: eventLevel, event, ...redact(fields) });
  }
  return {
    debug: (event, fields) => emit("debug", event, fields),
    info: (event, fields) => emit("info", event, fields),
    warn: (event, fields) => emit("warn", event, fields),
    error: (event, fields) => emit("error", event, fields),
  };
}
