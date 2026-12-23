#!/usr/bin/env node
// Pictures of an audit pack's cards as the app shows them: the app's own
// QuestionCard component (Markdown, KaTeX, its styles), at the width a card has
// in the app's default window, in headless Chrome or Edge.
//
//   node scripts/render-cards.mjs <pack dir> [--width 390] [--only substr]
//
// For each item of <pack>/manifest.json (scripts/build-audit-pack.mjs):
//   <id>/card.png          the whole card
//   <id>/card-part-N.png   the same card in overlapping parts, when it is long
//   <id>/card-wide.png     the card opened out, when a part of it scrolls sideways
// and the item gains `cardPngs`, which scripts/blind.mjs passes to the auditors.
//
// The review badge is left off, so a picture does not say which cards the
// import flagged. Nothing of the app is changed: Tauri's calls are stubbed, and
// the Vite server has its own port and cache beside any running `tauri dev`.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { createServer } from "vite";

const args = process.argv.slice(2);
const arg = (n, d = null) => (args.includes(n) ? args[args.indexOf(n) + 1] : d);
const pack = args[0];
if (!pack || !existsSync(path.join(pack, "manifest.json"))) {
  console.error("usage: node scripts/render-cards.mjs <pack dir> [--width 390] [--only substr]");
  process.exit(2);
}
// The app's default window is 1200 wide: less the worksheet panel (350), the
// feed's padding (48) and its scrollbar (6), two columns of 390 with a gap of 16.
const width = Number(arg("--width", "390"));
const only = arg("--only");
const SCALE = 2;
const PART = 800; // CSS pixels of card in one part
const OVERLAP = 60;

const manifestPath = path.join(pack, "manifest.json");
const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
const root = process.cwd();
// Imported diagrams are named from the repository root here, by full path in the app
const absolute = (md) => md.replace(/(!\[[^\]]*\]\()([^)]+)(\))/g, (all, a, src, b) => (/^(?:[a-z]+:\/\/|data:|[A-Za-z]:[\\/]|\/)/.test(src) ? all : `${a}${path.resolve(src).replaceAll("\\", "/")}${b}`));
const cards = manifest.items.map((it) => ({ id: it.id, subject: it.subject ?? "Question", marks: it.marks ?? 0, content: absolute(readFileSync(it.cardFile, "utf8")) }));

const ENTRY = "virtual:render-cards";
const entry = `
import React from "react";
import { createRoot } from "react-dom/client";
import "/src/index.css";
import "katex/dist/katex.min.css";
import { ThemeProvider } from "/src/components/theme-provider.tsx";
import { TaxonomyProvider } from "/src/lib/TaxonomyContext.tsx";
import { QuestionCard } from "/src/components/repository/QuestionCard.tsx";
const h = React.createElement;
const root = createRoot(document.getElementById("root"));
const frame = () => new Promise((r) => requestAnimationFrame(() => r()));
window.showCard = async (card, width) => {
  document.getElementById("wide")?.remove();
  root.render(h(ThemeProvider, { defaultTheme: "dark", storageKey: "render-cards-theme" }, h(TaxonomyProvider, null,
    h("div", { key: card.id, id: "frame", style: { width: width + "px" } },
      h(QuestionCard, { id: card.id, subject: card.subject, subtopic: "", topics: "[]", marks: card.marks, content: card.content, mathSnippet: "", needsReview: false })))));
  for (let i = 0; i < 4; i += 1) await frame();
  for (const img of document.images) img.loading = "eager";
  await Promise.all([...document.images].map((img) => (img.complete ? null : new Promise((r) => { img.onload = r; img.addEventListener("error", r); }))));
  await document.fonts.ready;
  for (let i = 0; i < 6; i += 1) await frame();
  const article = document.querySelector("article[data-question-card]");
  const scrolls = [...article.querySelectorAll("*")].filter((e) => e.scrollWidth > e.clientWidth + 2 && /auto|scroll/.test(getComputedStyle(e).overflowX));
  const box = article.getBoundingClientRect();
  return {
    x: box.x + scrollX, y: box.y + scrollY, w: box.width, h: box.height,
    wide: scrolls.length ? Math.ceil(Math.max(...scrolls.map((e) => e.scrollWidth - e.clientWidth)) + box.width) : 0,
    broken: [...article.querySelectorAll("img")].filter((i) => !i.naturalWidth).map((i) => i.src),
    mathErrors: article.querySelectorAll(".katex-error").length,
    text: article.innerText.length,
  };
};
window.cardsReady = true;
`;
const html = `<!doctype html><html class="dark"><head><meta charset="utf-8">
<style>html, body, #root { overflow: visible !important; height: auto !important; } #frame { padding: 0; } *, *::before, *::after { animation: none !important; transition: none !important; }</style>
<script>
window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
window.__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
  transformCallback: () => 0,
  convertFileSrc: (p) => "/__figure?path=" + encodeURIComponent(p),
  // (A subject with a topic, so the card does not add its "No topics yet" hint)
  invoke: async (cmd) => (cmd === "get_taxonomy_tree" ? ${JSON.stringify([...new Set(cards.map((c) => c.subject))].map((name) => ({ id: name, name, modules: [{ id: name, name: "All", topics: [{ id: name, name: "Topic" }] }] })))} : 0),
};
</script></head><body><div id="root"></div><script type="module" src="/@id/__x00__${ENTRY}"></script></body></html>`;

const temp = mkdtempSync(path.join(os.tmpdir(), "render-cards-"));
const server = await createServer({
  root,
  configFile: path.join(root, "vite.config.ts"),
  // Kept between runs (its first start is the slow part), and apart from the app's own cache
  cacheDir: path.join(os.tmpdir(), "mergemark-render-cards-vite"),
  logLevel: "error",
  server: { port: 5190, strictPort: false, hmr: false, watch: null },
  plugins: [{
    name: "render-cards",
    resolveId: (id) => (id === ENTRY || id === `\0${ENTRY}` ? `\0${ENTRY}` : null),
    load: (id) => (id === `\0${ENTRY}` ? entry : null),
    configureServer(s) {
      s.middlewares.use((req, res, next) => {
        const url = new URL(req.url, "http://localhost");
        if (url.pathname === "/__cards") {
          res.setHeader("content-type", "text/html");
          res.end(html);
        } else if (url.pathname === "/__figure") {
          const file = path.resolve(url.searchParams.get("path"));
          if (!/\.(png|jpe?g|webp|svg)$/i.test(file) || !existsSync(file)) {
            res.statusCode = 404;
            res.end();
          } else {
            res.setHeader("content-type", /\.svg$/i.test(file) ? "image/svg+xml" : `image/${path.extname(file).slice(1).toLowerCase().replace("jpg", "jpeg")}`);
            res.end(readFileSync(file));
          }
        } else next();
      });
    },
  }],
});
await server.listen();
const base = server.resolvedUrls.local[0];

const browser = [process.env.CHROME_PATH, "C:/Program Files/Google/Chrome/Application/chrome.exe", "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"].find((p) => p && existsSync(p));
if (!browser) throw new Error("no Chrome or Edge found; set CHROME_PATH");
const chrome = spawn(browser, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${path.join(temp, "chrome")}`, "--no-first-run", "--hide-scrollbars", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const wsUrl = await new Promise((resolve, reject) => {
  let err = "";
  chrome.stderr.on("data", (d) => {
    err += d;
    const m = /DevTools listening on (ws:\/\/\S+)/.exec(err);
    if (m) resolve(m[1]);
  });
  chrome.on("exit", () => reject(new Error(`the browser closed: ${err.slice(-300)}`)));
});
const port = new URL(wsUrl).port;
const page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
let seq = 0;
const waiting = new Map();
const pageErrors = [];
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id) {
    waiting.get(msg.id)?.(msg);
    waiting.delete(msg.id);
  } else if (msg.method === "Runtime.exceptionThrown") pageErrors.push(msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text);
};
const send = (method, params = {}) => new Promise((resolve, reject) => {
  seq += 1;
  waiting.set(seq, (m) => (m.error ? reject(new Error(`${method}: ${m.error.message}`)) : resolve(m.result)));
  ws.send(JSON.stringify({ id: seq, method, params }));
});
const evaluate = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
};
const shot = async (file, clip) => {
  const r = await send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { ...clip, scale: 1 } });
  writeFileSync(file, Buffer.from(r.data, "base64"));
  return path.resolve(file);
};

let failed = 0;
try {
  await send("Page.enable");
  await send("Runtime.enable");
  await send("Emulation.setDeviceMetricsOverride", { width: 1200, height: 800, deviceScaleFactor: SCALE, mobile: false });
  await send("Page.navigate", { url: `${base}__cards` });
  for (let i = 0; !(await evaluate("window.cardsReady === true").catch(() => false)); i += 1) {
    if (i > 240) throw new Error(`the page did not start: ${pageErrors.join("; ").slice(0, 600)}`);
    await new Promise((r) => setTimeout(r, 250));
  }
  for (const [i, card] of cards.entries()) {
    if (only && !card.id.includes(only)) continue;
    const dir = path.dirname(manifest.items[i].cardFile);
    for (const f of readdirSync(dir)) if (/^card(-part-\d+|-wide)?\.png$/.test(f)) rmSync(path.join(dir, f));
    const box = await evaluate(`window.showCard(${JSON.stringify(card)}, ${width})`);
    const pngs = [await shot(path.join(dir, "card.png"), { x: box.x, y: box.y, width: box.w, height: box.h })];
    if (box.h > PART * 1.2) {
      for (let y = 0, n = 1; y < box.h - OVERLAP; y += PART - OVERLAP, n += 1) {
        pngs.push(await shot(path.join(dir, `card-part-${n}.png`), { x: box.x, y: box.y + y, width: box.w, height: Math.min(PART, box.h - y) }));
      }
    }
    if (box.wide) {
      const open = await evaluate(`window.showCard(${JSON.stringify(card)}, ${Math.min(box.wide + 8, 1600)})`);
      pngs.push(await shot(path.join(dir, "card-wide.png"), { x: open.x, y: open.y, width: open.w, height: open.h }));
    }
    manifest.items[i].cardPngs = pngs;
    if (box.broken.length || !box.text) failed += 1;
    console.log(`${card.id.padEnd(60)} ${Math.round(box.w)}x${Math.round(box.h)} ${pngs.length} picture(s)${box.wide ? ` scrolls sideways to ${box.wide}` : ""}${box.mathErrors ? ` MATH ERRORS ${box.mathErrors}` : ""}${box.broken.length ? ` BROKEN IMAGES ${box.broken.length}` : ""}`);
  }
  writeFileSync(manifestPath, JSON.stringify(manifest, null, 2));
  if (pageErrors.length) console.log(`page errors: ${[...new Set(pageErrors)].join("; ").slice(0, 800)}`);
} finally {
  ws.close();
  chrome.removeAllListeners("exit");
  chrome.kill();
  await server.close();
  await new Promise((r) => setTimeout(r, 500));
  try { rmSync(temp, { recursive: true, force: true }); } catch { /* the browser may still hold its profile */ }
}
if (failed) process.exitCode = 1;
