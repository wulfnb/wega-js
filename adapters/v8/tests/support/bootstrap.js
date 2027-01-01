// A minimal stand-in for the browser's bootstrap: the globals `V8Host` calls, plus fetch,
// WebSocket and timers from the same adapted Deno extensions the browser uses.
const core = Deno.core;
const load = (name) => core.loadExtScript(name);
const event = load("ext:deno_web/02_event.js");
const abort = load("ext:deno_web/03_abort_signal.js");
const url = load("ext:deno_web/00_url.js");
const timers = load("ext:deno_web/02_timers.js");
const headers = load("ext:deno_fetch/20_headers.js");
const request = load("ext:deno_fetch/23_request.js");
const response = load("ext:deno_fetch/23_response.js");
const internals = __bootstrap.internals;
internals.__telemetry = {
  TRACING_ENABLED: false,
  PROPAGATORS: [],
  DID_NOT_ENTER: undefined,
  exitSpan() {},
};
internals.__telemetryUtil = {};
const { fetch } = load("ext:deno_fetch/26_fetch.js");
const { crypto, CryptoKey } = load("ext:deno_crypto/00_crypto.js");
const location = load("ext:deno_web/12_location.js");
const call = (op, text) => core.ops.op_dom_read(op, text, "", "");
core.setReportExceptionCallback((error) => globalThis.__wega_report(error));
core.setUnhandledPromiseRejectionHandler((_promise, reason) => {
  call("rejection", String(reason));
  return true;
});
location.setLocationHref(call("url", ""));
const { WebSocket } = core.createLazyLoader("ext:deno_websocket/01_websocket.js")();
const hidden = (name, value) =>
  Object.defineProperty(globalThis, name, { value, configurable: true });
hidden("__wega_report", (error) => call("error", String(error)));
hidden("__wega_missing", () => {});
hidden("__wega_timers", () => {});
hidden("__wega_next_timer", () => null);
hidden("__wega_frame", () => {});
hidden("__wega_has_frame", () => false);
hidden("__wega_preview", (value) => JSON.stringify({ kind: typeof value }));
// Only these tests see the native operations; the browser removes them from the page.
hidden("ops", core.ops);
for (
  const [name, value] of Object.entries({
    Event: event.Event,
    AbortController: abort.AbortController,
    URL: url.URL,
    Headers: headers.Headers,
    Request: request.Request,
    Response: response.Response,
    WebSocket,
    crypto,
    CryptoKey,
    fetch,
    setTimeout: (fn, delay) => timers.setTimeout.call(globalThis, fn, delay),
    clearTimeout: (id) => timers.clearTimeout.call(globalThis, id),
  })
) {
  Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
}
delete globalThis.Deno;
delete globalThis.__bootstrap;
