/**
 * Hard block on every outbound network primitive.
 *
 * Loaded with `node --import ./tools/no_egress_guard.mjs`, it makes any
 * socket, DNS lookup or fetch throw `EGRESS_GUARD_TRIPPED`. That turns the
 * zero-egress promise from a static reading exercise into a runtime property:
 * if the analysis or report path ever gains a network call, the test fails.
 *
 * The companion test also runs a positive control (an actual `fetch`), because a
 * guard that cannot trip proves nothing about the code that allegedly avoids it.
 */
import net from "node:net";
import dns from "node:dns";
import dnsPromises from "node:dns/promises";
import dgram from "node:dgram";
import http from "node:http";
import https from "node:https";
import http2 from "node:http2";
import tls from "node:tls";
import { syncBuiltinESMExports } from "node:module";

function deny(where) {
  return function blocked() {
    throw new Error(`EGRESS_GUARD_TRIPPED: ${where}`);
  };
}

net.Socket.prototype.connect = deny("net.Socket.connect");
net.connect = deny("net.connect");
net.createConnection = deny("net.createConnection");
tls.connect = deny("tls.connect");
http.request = deny("http.request");
http.get = deny("http.get");
https.request = deny("https.request");
https.get = deny("https.get");
dns.lookup = deny("dns.lookup");
dns.resolve = deny("dns.resolve");
dns.resolve4 = deny("dns.resolve4");
dns.resolve6 = deny("dns.resolve6");
// The promise API is a separate object and would otherwise stay usable.
dnsPromises.lookup = deny("dns.promises.lookup");
dnsPromises.resolve = deny("dns.promises.resolve");
dnsPromises.resolve4 = deny("dns.promises.resolve4");
dnsPromises.resolve6 = deny("dns.promises.resolve6");
// UDP and HTTP/2 are their own modules, not covered by net/http.
dgram.createSocket = deny("dgram.createSocket");
http2.connect = deny("http2.connect");
globalThis.fetch = deny("fetch");
// Propagate the monkey-patched bindings to named ESM imports (`import { lookup } from "node:dns/promises"`).
syncBuiltinESMExports();
