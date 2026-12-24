#!/usr/bin/env node
// Checks the text of every card in an import run, calibration or triage: what
// the card holds that its question does not (scripts/lib/triage-invariants.mjs
// cardTextFindings), faults in how it is set (cardFormatFindings), what the
// app's display code does to it (displayFindings),
// and, with --latex, the LaTeX errors its paper's question paper compiles with
// (each card's text set as the worksheet sets it).
//
//   node scripts/card-text-check.mjs <run dir> [--latex]
//
// Writes <run dir>/card-text-check.json and prints a summary. Exit code is 1
// when a strict card (not flagged for review) has a fail finding. It needs
// pdflatex for --latex, and says so when it has none.

import { execFile, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { promisify } from "node:util";

import { cardFormatFindings, cardTextFindings, displayFindings } from "./lib/triage-invariants.mjs";

const run = process.argv[2];
const latex = process.argv.includes("--latex");
if (!run || !existsSync(run)) {
  console.error("usage: node scripts/card-text-check.mjs <run dir> [--latex]");
  process.exit(2);
}

const cardFiles = [];
const walk = (dir) => {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory() && e.name !== "latex-check") walk(p);
    else if (e.name.endsWith("_cards.json")) cardFiles.push(p);
  }
};
walk(run);
cardFiles.sort();

const findings = [];
const papers = [];
for (const file of cardFiles) {
  let cards;
  try {
    cards = JSON.parse(readFileSync(file, "utf8"));
  } catch {
    continue;
  }
  const paper = path.basename(file).replace(/_cards\.json$/, "");
  papers.push({ paper, file, cards });
  for (const c of cards) {
    for (const f of [...cardTextFindings(c.content), ...cardFormatFindings(c.content), ...displayFindings(c.content)]) findings.push({ paper, question: c.question_number, strict: !c.needs_review, ...f });
  }
}

// --latex: each paper's cards as one question paper, through pdflatex
const run_ = promisify(execFile);
let latexNote = null;
if (latex) {
  const which = spawnSync("pdflatex", ["--version"], { encoding: "utf8" });
  if (which.error || which.status !== 0) {
    latexNote = "skipped: pdflatex not found";
  } else {
    const build = spawnSync("cargo", ["build", "--quiet", "--example", "worksheet_sample", "--manifest-path", "src-tauri/Cargo.toml"], { stdio: "inherit" });
    const exe = path.resolve(process.env.CARGO_TARGET_DIR ?? "src-tauri/target", "debug/examples", process.platform === "win32" ? "worksheet_sample.exe" : "worksheet_sample");
    if (build.status !== 0 || !existsSync(exe)) {
      latexNote = "skipped: the worksheet_sample example did not build";
    } else {
      const out = path.resolve(run, "latex-check");
      mkdirSync(out, { recursive: true });
      const queue = papers.filter((p) => p.cards.some((c) => c.question_number != null));
      const one = async ({ paper, file, cards }) => {
        const numbers = [...new Set(cards.map((c) => c.question_number).filter((n) => n != null))];
        const tex = path.join(out, `${paper}.tex`);
        await run_(exe, [tex, "gcse", "cover", `${path.resolve(file)}:${numbers.join(",")}`]);
        // Figures are named from the repository root
        await run_("pdflatex", ["-interaction=nonstopmode", "-output-directory", out, tex], { maxBuffer: 64 * 1024 * 1024 }).catch(() => null);
        const log = readFileSync(path.join(out, `${paper}.log`), "latin1").split(/\r?\n/);
        const source = readFileSync(tex, "utf8").split(/\r?\n/);
        // The paper's line on which each question starts (the cover's instructions are items too)
        const questions = source.findIndex((l) => l.startsWith("\\begin{enumerate}"));
        const starts = source.flatMap((l, i) => (i > questions && l.startsWith("\\item\\relax") ? [i + 1] : []));
        const strict = new Map(cards.map((c) => [c.question_number, !c.needs_review]));
        for (let i = 0; i < log.length; i += 1) {
          if (!log[i].startsWith("! ")) continue;
          const at = log.slice(i + 1, i + 12).find((l) => /^l\.\d+/.test(l));
          const lineNo = at ? Number(/^l\.(\d+)/.exec(at)[1]) : null;
          const item = lineNo ? starts.filter((s) => s <= lineNo).length : 0;
          const question = item > 0 ? numbers[item - 1] : null;
          // A figure missing from this machine is not the card's text
          // (pdflatex wraps the message, the file's name included, over several lines.)
          if (/File `[\s\S]*' not found/.test(log.slice(i, i + 5).join(""))) continue;
          findings.push({ paper, question, strict: question != null ? strict.get(question) : null, severity: "warn", code: "latex-error", detail: `${log[i].slice(2)}${at ? ` at ${at.slice(0, 80)}` : ""}` });
        }
        if (!existsSync(path.join(out, `${paper}.pdf`))) findings.push({ paper, question: null, strict: null, severity: "fail", code: "latex-no-pdf", detail: "the question paper did not compile" });
      };
      const pool = Array.from({ length: 4 }, async () => {
        while (queue.length) await one(queue.shift()).catch((e) => findings.push({ paper: "?", question: null, strict: null, severity: "fail", code: "latex-check-failed", detail: String(e).slice(0, 200) }));
      });
      await Promise.all(pool);
      latexNote = `${papers.length} papers compiled`;
    }
  }
}

writeFileSync(path.join(run, "card-text-check.json"), JSON.stringify({ papers: papers.length, latex: latexNote, findings }, null, 2));
const cards = papers.reduce((a, p) => a + p.cards.length, 0);
console.log(`[card-text] ${papers.length} papers, ${cards} cards${latex ? `; LaTeX ${latexNote}` : ""}`);
const byCode = new Map();
for (const f of findings) {
  const k = `${f.severity}:${f.code}`;
  const v = byCode.get(k) ?? { strict: 0, flagged: 0, papers: new Set() };
  if (f.strict === false) v.flagged += 1;
  else v.strict += 1;
  v.papers.add(f.paper);
  byCode.set(k, v);
}
for (const [k, v] of byCode) console.log(`  ${k}: ${v.strict} on strict cards, ${v.flagged} on flagged, in ${v.papers.size} papers`);
for (const f of findings.filter((x) => x.strict !== false)) console.log(`  ${f.severity} ${f.code} ${f.paper} Q${f.question ?? "?"}: ${f.detail.slice(0, 120)}`);
if (findings.some((f) => f.severity === "fail" && f.strict !== false)) process.exitCode = 1;
