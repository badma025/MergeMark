// Drive the MergeMark dev window over WebView2's DevTools port.
//   node cdp.mjs eval "<js expression>"      -> prints JSON result (await allowed)
//   node cdp.mjs evalfile <file.js>
//   node cdp.mjs shot <out.png> [width height]
//   node cdp.mjs console                     -> errors/warnings captured since page load (via injected hook)
import { readFileSync, writeFileSync } from 'node:fs';

const PORT = process.env.CDP_PORT || 9333;
const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
const page = targets.find((t) => t.type === 'page' && !t.url.startsWith('devtools'));
if (!page) throw new Error('no page target: ' + JSON.stringify(targets));
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
let id = 0;
const pending = new Map();
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
};
const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });

async function evaluate(expr) {
  const res = await send('Runtime.evaluate', { expression: `(async () => { return (${expr}); })()`, awaitPromise: true, returnByValue: true, userGesture: true });
  if (res.result?.exceptionDetails) return { error: res.result.exceptionDetails.exception?.description || res.result.exceptionDetails.text };
  return res.result?.result?.value;
}

const [cmd, a, b, c] = process.argv.slice(2);
if (cmd === 'eval') console.log(JSON.stringify(await evaluate(a), null, 2));
else if (cmd === 'evalfile') console.log(JSON.stringify(await evaluate(readFileSync(a, 'utf8')), null, 2));
else if (cmd === 'shot') {
  if (b) await send('Emulation.setDeviceMetricsOverride', { width: +b, height: +c, deviceScaleFactor: 1, mobile: false });
  const r = await send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(a, Buffer.from(r.result.data, 'base64'));
  if (b) await send('Emulation.clearDeviceMetricsOverride');
  console.log('saved', a);
} else if (cmd === 'hook') {
  // Record console errors/warnings and uncaught errors from the next page load on, then reload.
  await send('Page.enable');
  await send('Page.addScriptToEvaluateOnNewDocument', { source: `
    window.__e2eLog = [];
    for (const level of ['error', 'warn']) {
      const orig = console[level].bind(console);
      console[level] = (...args) => { try { window.__e2eLog.push({ level, t: Date.now(), msg: args.map(a => a instanceof Error ? a.stack : typeof a === 'string' ? a : (() => { try { return JSON.stringify(a); } catch { return String(a); } })()).join(' ').slice(0, 2000) }); } catch {} orig(...args); };
    }
    window.addEventListener('error', e => window.__e2eLog.push({ level: 'uncaught', msg: (e.message || '') + ' ' + (e.filename || '') + ':' + (e.lineno || '') + (e.target && e.target.src ? ' resource ' + e.target.src : '') }), true);
    window.addEventListener('unhandledrejection', e => window.__e2eLog.push({ level: 'rejection', msg: String(e.reason && (e.reason.stack || e.reason)) }));
  ` });
  await send('Page.reload', { ignoreCache: true });
  console.log('hooked + reloaded');
} else if (cmd === 'nav') {
  console.log(JSON.stringify((await send('Page.navigate', { url: a || 'http://localhost:1420/' })).result));
} else if (cmd === 'log') {
  console.log(JSON.stringify(await evaluate(`(window.__e2eLog || []).splice(0)`), null, 2));
} else console.log('unknown command');
ws.close();
process.exit(0);
