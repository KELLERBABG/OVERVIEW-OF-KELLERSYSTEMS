// src/service/metrics.js — in-process Prometheus metrics.
//
// Deliberately dependency-free: counters, a DSP latency histogram and a few gauges,
// rendered in the Prometheus text exposition format. Labels are bounded (route names and
// status classes), so a hostile caller cannot create unbounded series.

const HISTOGRAM_BUCKETS = [0.05, 0.1, 0.25, 0.5, 1, 2.5, 5, 10, 30, 60, 120];

function label(value) {
  return String(value).replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\n/g, "\\n");
}

export function createMetrics() {
  const startedAt = Date.now();
  const requests = new Map(); // `${route}|${status}` -> count
  const dsp = new Map(); // `${op}` -> { count, sum, buckets: number[] }
  let queueDepth = 0;
  let workerBusy = 0;
  let workerPending = 0;

  function dspSeries(op) {
    let s = dsp.get(op);
    if (!s) {
      s = { count: 0, sum: 0, buckets: HISTOGRAM_BUCKETS.map(() => 0) };
      dsp.set(op, s);
    }
    return s;
  }

  return {
    observeRequest(route, status, durationMs) {
      const key = `${route}|${status}`;
      requests.set(key, (requests.get(key) ?? 0) + 1);
      void durationMs;
    },
    observeDsp(op, seconds) {
      const s = dspSeries(op);
      s.count += 1;
      s.sum += seconds;
      for (let i = 0; i < HISTOGRAM_BUCKETS.length; i++) {
        if (seconds <= HISTOGRAM_BUCKETS[i]) s.buckets[i] += 1;
      }
    },
    setGauges({ queue = 0, busy = 0, pending = 0 } = {}) {
      queueDepth = queue;
      workerBusy = busy;
      workerPending = pending;
    },
    render() {
      const lines = [];
      lines.push("# HELP aureal_http_requests_total HTTP requests by route and status.");
      lines.push("# TYPE aureal_http_requests_total counter");
      for (const [key, value] of [...requests.entries()].sort()) {
        const [route, status] = key.split("|");
        lines.push(`aureal_http_requests_total{route="${label(route)}",status="${label(status)}"} ${value}`);
      }

      lines.push("# HELP aureal_dsp_seconds DSP time by operation.");
      lines.push("# TYPE aureal_dsp_seconds histogram");
      for (const [op, s] of [...dsp.entries()].sort()) {
        let cumulative = 0;
        for (let i = 0; i < HISTOGRAM_BUCKETS.length; i++) {
          cumulative = s.buckets[i];
          lines.push(`aureal_dsp_seconds_bucket{op="${label(op)}",le="${HISTOGRAM_BUCKETS[i]}"} ${cumulative}`);
        }
        lines.push(`aureal_dsp_seconds_bucket{op="${label(op)}",le="+Inf"} ${s.count}`);
        lines.push(`aureal_dsp_seconds_sum{op="${label(op)}"} ${s.sum.toFixed(6)}`);
        lines.push(`aureal_dsp_seconds_count{op="${label(op)}"} ${s.count}`);
      }

      lines.push("# HELP aureal_dsp_queue_depth Requests waiting for a DSP worker.");
      lines.push("# TYPE aureal_dsp_queue_depth gauge");
      lines.push(`aureal_dsp_queue_depth ${queueDepth}`);
      lines.push("# HELP aureal_dsp_workers_busy Workers currently running a job.");
      lines.push("# TYPE aureal_dsp_workers_busy gauge");
      lines.push(`aureal_dsp_workers_busy ${workerBusy}`);
      lines.push("# HELP aureal_dsp_workers_pending Workers in the pool.");
      lines.push("# TYPE aureal_dsp_workers_pending gauge");
      lines.push(`aureal_dsp_workers_pending ${workerPending}`);
      lines.push("# HELP aureal_process_resident_memory_bytes Resident memory.");
      lines.push("# TYPE aureal_process_resident_memory_bytes gauge");
      lines.push(`aureal_process_resident_memory_bytes ${process.memoryUsage().rss}`);
      lines.push("# HELP aureal_uptime_seconds Seconds since the service started.");
      lines.push("# TYPE aureal_uptime_seconds gauge");
      lines.push(`aureal_uptime_seconds ${Math.floor((Date.now() - startedAt) / 1000)}`);
      return `${lines.join("\n")}\n`;
    },
  };
}
