// Stay attached to the MergeMark window and append every console error/warning,
// uncaught exception and failed network load to events.jsonl.
import { appendFileSync } from 'node:fs';
const PORT = process.env.CDP_PORT || 9333;
const out = new URL('./events.jsonl', import.meta.url);
const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
const page = targets.find((t) => t.type === 'page');
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0;
const send = (method, params = {}) => ws.send(JSON.stringify({ id: ++id, method, params }));
const log = (o) => appendFileSync(out, JSON.stringify({ t: new Date().toISOString().slice(11, 19), ...o }) + '\n');
const urls = new Map();
ws.onmessage = (m) => {
  const { method, params } = JSON.parse(m.data);
  if (method === 'Runtime.consoleAPICalled' && ['error', 'warning', 'assert'].includes(params.type)) {
    log({ kind: 'console.' + params.type, msg: params.args.map((a) => a.value ?? a.description ?? a.type).join(' ').slice(0, 1500) });
  } else if (method === 'Runtime.exceptionThrown') {
    const d = params.exceptionDetails;
    log({ kind: 'exception', msg: (d.exception?.description || d.text || '').slice(0, 1500) });
  } else if (method === 'Log.entryAdded' && ['error', 'warning'].includes(params.entry.level)) {
    log({ kind: 'log.' + params.entry.level, msg: params.entry.text.slice(0, 1000), url: params.entry.url });
  } else if (method === 'Network.requestWillBeSent') {
    urls.set(params.requestId, params.request.url);
  } else if (method === 'Network.loadingFailed' && !params.canceled) {
    log({ kind: 'net.failed', url: urls.get(params.requestId), msg: params.errorText });
  } else if (method === 'Network.responseReceived' && params.response.status >= 400) {
    log({ kind: 'net.' + params.response.status, url: params.response.url });
  } else if (method === 'Page.frameNavigated' && !params.frame.parentId) {
    log({ kind: 'navigated', url: params.frame.url });
  }
};
ws.onclose = () => { log({ kind: 'watcher-closed' }); process.exit(0); };
for (const d of ['Runtime.enable', 'Log.enable', 'Network.enable', 'Page.enable']) send(d);
log({ kind: 'watcher-attached', url: page.url });
