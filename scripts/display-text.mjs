// What the app shows for every card of a run: the card's stored text after the
// display code (answer gaps, option lists, maths repairs), before Markdown.
//   node scripts/display-text.mjs <run dir>... --out <file.json>
//   node scripts/display-text.mjs --diff <before.json> <after.json> [max lines per card]
// Works on triage and calibration run directories. Use it around a change to
// src/lib: record, change, record again, diff.
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { displayMarkdown } from "../src/lib/display-markdown.ts";

export function cardsOf(run) {
  const stamp = path.basename(path.resolve(run)).replace(/^run-/, "");
  const out = [];
  for (const e of fs.readdirSync(run, { withFileTypes: true })) {
    if (!e.isDirectory() || !e.name.endsWith(`-${stamp}`)) continue;
    const paper = e.name.slice(0, -(stamp.length + 1));
    const file = path.join(run, e.name, paper, `${paper}_cards.json`);
    if (!fs.existsSync(file)) continue;
    for (const c of JSON.parse(fs.readFileSync(file, "utf8"))) out.push({ id: `${paper} Q${c.question_number}`, ...c });
  }
  return out;
}

// (Imported for cardsOf: nothing runs)
const args = import.meta.url === pathToFileURL(process.argv[1] ?? "").href ? process.argv.slice(2) : [];
if (args[0] === "--diff") {
  const [a, b] = [args[1], args[2]].map((f) => JSON.parse(fs.readFileSync(f, "utf8")));
  const max = Number(args[3] ?? 6);
  const lines = (s) => s.split("\n").map((l) => l.trim()).filter(Boolean);
  const minus = (x, y) => {
    const left = new Map();
    for (const l of y) left.set(l, (left.get(l) ?? 0) + 1);
    return x.filter((l) => ((left.get(l) ?? 0) > 0 ? (left.set(l, left.get(l) - 1), false) : true));
  };
  let changed = 0;
  for (const [id, after] of Object.entries(b)) {
    const before = a[id];
    if (before === undefined || before === after) continue;
    changed += 1;
    console.log(id);
    const lost = minus(lines(before), lines(after)), got = minus(lines(after), lines(before));
    for (const l of lost.slice(0, max)) console.log(`   - ${l.slice(0, 170)}`);
    if (lost.length > max) console.log(`   - … ${lost.length - max} more`);
    for (const l of got.slice(0, max)) console.log(`   + ${l.slice(0, 170)}`);
    if (got.length > max) console.log(`   + … ${got.length - max} more`);
    if (!lost.length && !got.length) console.log("   (blank lines or order only)");
  }
  console.log(`changed cards: ${changed}`);
} else if (args.length) {
  const out = args[args.indexOf("--out") + 1];
  const shown = {};
  for (const run of args.slice(0, args.indexOf("--out"))) for (const c of cardsOf(run)) shown[c.id] = displayMarkdown(c.content);
  fs.writeFileSync(out, JSON.stringify(shown, null, 1));
  console.log(`${Object.keys(shown).length} cards -> ${out}`);
}
