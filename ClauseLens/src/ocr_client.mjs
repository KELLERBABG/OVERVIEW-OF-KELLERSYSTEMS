"use strict";

// Synchronous bridge keeps extractTextFromBuffer synchronous while the OCR
// sidecar itself can be an arbitrary local HTTP service.
const url = process.argv[2];
if (!url) process.exit(2);

const chunks = [];
for await (const chunk of process.stdin) chunks.push(chunk);
const body = Buffer.concat(chunks);

try {
  const response = await fetch(url, {
    method: "POST",
    headers: {
      "Content-Type": "application/pdf",
      Accept: "application/json, text/plain",
      "X-ClauseLens-OCR": "1",
    },
    body,
    signal: AbortSignal.timeout(110_000),
  });
  if (!response.ok) process.exit(3);
  const contentType = response.headers.get("content-type") || "";
  if (contentType.includes("application/json")) {
    const parsed = await response.json();
    process.stdout.write(JSON.stringify(parsed));
  } else {
    process.stdout.write(JSON.stringify({ text: await response.text() }));
  }
} catch {
  process.exit(4);
}
