// Source-independent invariants for triaging an import of a paper that has no
// hand-made expected-IDs entry. Nothing here knows about a specific paper.
//
// Findings have a severity:
//   fail  - the import is wrong or untrustworthy (duplicate IDs, U+FFFD,
//           missing figure file, mark total that contradicts the printed total)
//   flag  - the pipeline itself marked the card for review (needs_review,
//           quarantine, placeholder). Honest, but not a clean import.
//   warn  - a heuristic worth a human look (ID gap, low text coverage)
//
// The module only reads: the cards JSON, the source PDF text (via pdftotext)
// and the figure files the cards reference.

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, statSync } from "node:fs";
import path from "node:path";

import { displayMarkdown } from "../../src/lib/display-markdown.ts";

export function pdfPages(pdfPath) {
  try {
    const raw = execFileSync("pdftotext", ["-layout", pdfPath, "-"], {
      encoding: "utf8",
      maxBuffer: 256 * 1024 * 1024,
    });
    return raw.split("\f");
  } catch {
    return null;
  }
}

/// Totals printed on the paper itself. Several wordings exist across boards;
/// every distinct number found is a candidate. Section totals are collected
/// too, so a paper whose sections sum correctly is not failed for lacking one
/// overall figure.
export function printedTotals(pages) {
  const text = pages.join("\n");
  const paper = new Set();
  const section = [];
  const grab = (re, into) => {
    for (const m of text.matchAll(re)) into(Number(m[1]), m);
  };
  const addPaper = (n) => Number.isFinite(n) && n > 0 && n <= 400 && paper.add(n);
  grab(/TOTAL\s+FOR\s+(?:THIS\s+)?PAPER\s*(?:IS|=|:)?\s*(\d{1,3})\s*MARKS?/gi, addPaper);
  grab(/total\s+(?:mark|marks)\s+for\s+(?:this|the)\s+(?:question\s+)?paper\s+(?:is|are)\s*(\d{1,3})/gi, addPaper);
  grab(/maximum\s+mark\s+for\s+this\s+paper\s+is\s*(\d{1,3})/gi, addPaper);
  grab(/total\s+number\s+of\s+marks\s+(?:for\s+this\s+paper\s+)?(?:is|are)\s*(\d{1,3})/gi, addPaper);
  grab(/Total\s+marks?\s*[:=]?\s*(\d{1,3})\s*$/gim, addPaper);
  grab(/^\s*TOTAL\s+(\d{1,3})\s*$/gm, addPaper);
  grab(/\[Total:?\s*(\d{1,3})\]/gi, addPaper);
  grab(/total\s+mark\s+for\s+this\s+paper\s+is\s*(\d{1,3})/gi, addPaper);
  grab(/marks?\s+for\s+this\s+paper\s+(?:is|are)\s*(\d{1,3})/gi, addPaper);
  grab(/TOTAL\s+FOR\s+SECTION\s+[A-Z]\s*(?:IS|=|:)?\s*(\d{1,3})\s*MARKS?/gi, (n) => section.push(n));
  grab(/Total\s+for\s+Section\s+[A-Z]\s*(?:is|=|:)?\s*(\d{1,3})\s*marks?/gi, (n) => section.push(n));
  const sectionSum = section.length >= 2 ? section.reduce((a, b) => a + b, 0) : null;
  if (sectionSum) addPaper(sectionSum);
  return { candidates: [...paper].sort((a, b) => a - b), sections: section };
}

const MARK_TAG = /\*\*\[(\d+)\s*marks?\]\*\*/gi;

// A choice instruction as papers print it ("In Section A, answer EITHER
// Context 1 OR Context 2", "answer ONE essay").
const CHOICE_INSTRUCTION = /\banswer\s+(?:either\b|one\s+(?:essay|question|context|section)\b)/i;

// The letters of the parts a sentence offers to choose from: one of a list of
// them that starts at "(a)", as the sentence says ("Select the language of
// your choice from section (a), (b) or (c)").
function alternativesNamed(line) {
  const text = line.replaceAll("*", "");
  const list = /\(a\)(?:,?\s*(?:(?:or|and|o|ou|oder)\s+)?(?:(?:question|section|part)\s+)?\d{0,2}\([b-h]\))+/i.exec(text)?.[0];
  const picks = /\b(?:either|one\s+of|one\s+(?:section|part|question)|only\s+one|your\s+choice|uno|una|eine[nrs]?)\b/i;
  return list && picks.test(text) && /\b(?:or|o|ou|oder)\b/i.test(list) ? [...list.matchAll(/\(([a-h])\)/g)].map((m) => m[1]) : [];
}

// A card's tagged marks, with parts printed "EITHER (f) … OR (g) …" counted
// once (the largest): a candidate answers one of them. The choice ends at
// the next part of the alternatives' own kind ("(h)" after "(f)" and "(g)");
// a sub-part ("(ii)" inside "(f)") stays in its alternative. Parts a sentence
// before them names as alternatives count as one too, as the import has them
// (`sum_inline_marks` in validate.rs: the two are to say the same).
export function taggedMarks(content) {
  const marks = (line) => [...line.matchAll(MARK_TAG)].reduce((a, m) => a + Number(m[1]), 0);
  const label = (line) => {
    const m = /^(?:\((?:([a-h])|i{1,3}|iv|vi{0,3}|ix|x)\)|(\*\*\d+\.\d+\*\*))(?:\s|$)/.exec(line);
    return m ? (m[1] || m[2] ? "letter" : "roman") : null;
  };
  const largest = (c) => Math.max(...c.answered, c.current);
  let total = 0;
  let choice = null;
  let chosen = [];
  for (const raw of content.split("\n")) {
    const line = raw.trim();
    if (!chosen.length && !choice && !total) chosen = alternativesNamed(line);
    const part = chosen.indexOf(/^\**\(([a-h])\)/.exec(line)?.[1]);
    if (part > 0 && choice) {
      choice.answered.push(choice.current);
      choice.current = marks(line);
      continue;
    }
    if (part >= 0) {
      if (choice) total += largest(choice);
      choice = { answered: [], current: marks(line), kind: "letter", opening: false };
      continue;
    }
    // ("Either", "**OR**," too, as the import reads them)
    const word = line.replace(/^[*_,:\s]+|[*_,:\s]+$/g, "").toUpperCase();
    if (word === "EITHER") {
      if (choice) total += largest(choice);
      choice = { answered: [], current: 0, kind: null, opening: true };
    } else if (!choice) {
      total += marks(line);
    } else if (word === "OR") {
      choice.answered.push(choice.current);
      choice.current = 0;
      choice.opening = true;
    } else if (choice.opening && line) {
      choice.opening = false;
      choice.kind ??= label(line);
      choice.current += marks(line);
    } else if (label(line) && choice.kind && (label(line) === choice.kind || (choice.kind === "roman" && label(line) === "letter"))) {
      total += largest(choice) + marks(line);
      choice = null;
    } else {
      choice.current += marks(line);
    }
  }
  return choice ? total + largest(choice) : total;
}

function pngSize(file) {
  try {
    const b = readFileSync(file);
    if (b.length < 24 || b.readUInt32BE(0) !== 0x89504e47) return null;
    return { w: b.readUInt32BE(16), h: b.readUInt32BE(20), bytes: b.length };
  } catch {
    return null;
  }
}

const tokenize = (s) =>
  new Set(
    s
      .toLowerCase()
      .replace(/\\[a-z]+/g, " ")
      .match(/[a-z]{5,}/g) ?? [],
  );

/// Share of the source's longer words that appear somewhere in the cards.
/// Cover pages and instructions are excluded by dropping words that appear on
/// most pages (running furniture) and the first page.
export function textCoverage(pages, cards) {
  const body = pages.slice(1);
  const pageSets = body.map((p) => tokenize(p));
  const df = new Map();
  for (const set of pageSets) for (const t of set) df.set(t, (df.get(t) ?? 0) + 1);
  const limit = Math.max(3, Math.floor(body.length * 0.4));
  const source = new Set();
  for (const set of pageSets) for (const t of set) if ((df.get(t) ?? 0) < limit) source.add(t);
  if (source.size === 0) return null;
  const got = tokenize(cards.map((c) => c.content ?? "").join("\n"));
  let hit = 0;
  for (const t of source) if (got.has(t)) hit += 1;
  return hit / source.size;
}

// Maths spans, `\$` (an escaped currency sign) not being a delimiter.
const MATH_SPAN = /\$\$[\s\S]*?\$\$|(?<!\\)\$[^$\n]+?(?<!\\)\$/g;
// Outside maths, a `\` before a number, or alone in brackets, is what is left
// of a currency sign `\$` that lost its `$`: "earns \336", "dollars (\)".
const LOST_CURRENCY = /(?<!\\)\\(?= ?\d)|\((?<!\\)\\\)/;

// A card line as it reads, for matching printed furniture: maths delimiters,
// bold, letters set one by one as maths and a stray subscript letter (AQA's
// bold "Turn over ▶") taken off.
const plainLine = (line) =>
  line
    .replace(/\\math(?:bf|rm|it)\{(\w)\}/g, "$1")
    .replace(/_\{?[A-Za-z]\}?/g, "")
    .replace(/[$*�▶►]/g, "")
    .replace(/\s+/g, " ")
    .trim();

// Lines a paper prints on its pages, not in its questions.
const FURNITURE = [
  // "Turn over", after the paper's reference and the page number ("N10605A 3 Turn over", "(1420U50-1A) Turn over.")
  /^(?:\(?(?=[A-Z0-9-]*\d)[A-Z0-9][A-Z0-9-]{4,}\)?\s+)?(?:\d{1,3}\s+)?turn over\.?$/i,
  /^turn over for (?:question|section)\b/i,
  /^question \d+ continued\.?$/i,
  /^do not write (?:in|outside) (?:this|the) (?:area|margin|box|space)\.?$/i,
  /^© (?:wjec|aqa|ocr|pearson|ucles|cambridge|edexcel)\b/i,
  /^(?:you (?:may|can|should) use|use) this space (?:to plan|for (?:rough )?(?:work|notes))/i,
  /^the space below can be used to plan\b/i,
  /^space for (?:calculations?|rough work|working)[.:]?$/i,
  /^there is space for you to write notes on page \d+/i,
  // The code at the foot of an Edexcel page, as it is read off a scan
  /^P ?\d[\dOIl ]{3,}A[\dOIl ]{2,}$/,
  /^\[(?:PAUSE|gesamtpunktzahl\s*:\s*\d+)\]$/i,
];

/// What a card's text holds that the paper's question does not: a currency
/// sign that lost its `$`, a line of page furniture.
export function cardTextFindings(content) {
  const findings = [];
  const text = String(content ?? "");
  const outsideMaths = text.replace(MATH_SPAN, " ");
  const lost = LOST_CURRENCY.exec(outsideMaths);
  if (lost) {
    findings.push({ severity: "fail", code: "lost-currency", detail: `a currency sign lost its $: "${outsideMaths.slice(Math.max(0, lost.index - 30), lost.index + 12).replace(/\s+/g, " ")}"` });
  }
  const furniture = text.split("\n").find((line) => FURNITURE.some((re) => re.test(plainLine(line))));
  if (furniture !== undefined) {
    findings.push({ severity: "fail", code: "page-furniture", detail: `page furniture in the card: "${furniture.trim().slice(0, 60)}"` });
  }
  return findings;
}

// The faults a blind audit found in how cards are set (docs/CARD_FORMAT_1_0_PLAN.md),
// each as something no question prints. `text` is the card's, `plain` the same
// without tables, code and maths, `lines` its lines.
const OPTION_LINE = /^- \[MCQ:([A-Z])\]\s*(.+)$/gm;
const repeated = (list) => list.find((x, i) => list.indexOf(x) !== i);
const between = (lines, middle, before, after) => {
  for (let i = 1; i < lines.length; i += 1) {
    const next = lines[i + 1] ?? "";
    if (middle.test(lines[i]) && before.test(lines[i - 1]) && after.test(next)) return `${lines[i - 1].slice(-30)} / ${lines[i].slice(0, 30)} / ${next.slice(0, 30)}`;
  }
  return null;
};
// What a question asks to complete is on its card: a table or a drawing
// anywhere on it (or the labels of its boxes, or it is in the answer booklet);
// anything else within the task's own part, as a gap, a picture, a table, a
// program, an open equation, or words to choose from.
const COMPLETE_TASK = /^\W*(?:(?:\((?:[a-z]|[ivx]+)\)|\d+\.\d+\*\*)\s*)*complete (?:the|this|these|each)(?: (?!table|diagram|graph)[\w-]+){0,3}? (sentences?|statements?|equations?|expressions?|formulae?|calculation|sum|interval|inequality|inequalities|configurations?|coordinates|order|sequence|box(?:es)?|tables?|diagrams?|graphs?|grid)\b[^\n]*/gim;
const nothingToComplete = (text) => {
  for (const task of text.matchAll(COMPLETE_TASK)) {
    const after = text.slice(task.index + task[0].length);
    const [rest, next = ""] = after.split(/\n\s*(?=\W*\((?:[a-z]|[ivx]+)\)\s|\*\*\d+\.\d+\*\*)/);
    // (A task set over several parts: "Complete these sentences.", then (a), (b))
    const part = task[0] + rest + (/^(?:\W*\([ai]\)|\*\*\d+\.1\*\*)/.test(next) ? next : "");
    if (/answer (?:book|sheet)/i.test(part)) continue;
    const shown = /^(?:table|diagram|graph|grid)/i.test(task[1])
      ? /!\[|^\|/m.test(text) || /:\s*\n[^\n]*:\s*$/m.test(after)
      : /[_….]{4,}|…|\\ldots|!\[|\||□|\\square|\\rightarrow|```|=\$?\s*$|^- \[MCQ:/m.test(part) || /\bring\b/i.test(part) || (!/^(?:order|sequence)/i.test(task[1]) && /^[A-E]\b/m.test(part));
    if (!shown) return task[0].trim();
  }
  return null;
};
// What stands between a pair of `$`, code left out.
const formulas = (text) => [...text.replace(/```[\s\S]*?```|`[^`\n]*`/g, " ").matchAll(/(?<!\\)\$((?:\\.|[^$\\])+)\$/g)].map((m) => m[1]);
const CARD_FORMAT = [
  ["lost-tick", "the tick asked for is not shown", ({ text }) => /\b(?:tick|cross|ticks)\s*\(\s*\)/i.exec(text)?.[0]],
  ["bracket-piece", "a tall bracket came apart", ({ text }) => /[⎛⎜⎝⎞⎟⎠⎡⎢⎣⎤⎥⎦⎧⎨⎩⎪⎫⎬⎭]/.exec(text)?.[0]],
  ["empty-root", "a root or fraction with nothing in it", ({ text }) => /\\sqrt(?:\[[^\]]*\])?\{\s*\}|\\frac\{\s*\}|\\frac\{[^{}]*\}\{\s*\}/.exec(text)?.[0]],
  ["loose-script", "a raised or lowered part stands on nothing", ({ text }) => (/(?<![A-Za-z}\)\]])\{\}_\{\w\}\s*[+=−-]|\{\}\^\{[-−–]\}|\{\}[\^_]\{\\text\{[a-z ]{3,}/.exec(text) ?? /\\text\{(?!(?:cm|mm|km|dm|nm|kg|ms|mol|bar|units?)\})[a-z]{2,}\}\^\{\d+\}\\(?:mathrm|text)\{[A-Z]/.exec(text))?.[0]],
  ["words-subtracted", "a hyphen between words is a minus sign", ({ text }) => /\\(?:text|mathrm)\{[a-z]{3,}\}\s*-\s*\\(?:text|mathrm)\{[a-z]{3,}\}/.exec(text)?.[0]],
  ["ends-in-choice", "the next question's EITHER or OR is on the card", ({ text }) => /\n\W*(?:[Ee]ither|EITHER|[Oo]r|OR|[Oo]u|OU|[Oo]der|ODER|O)\W*$/.exec(text.replace(MARK_TAG, "").trimEnd())?.[0]],
  ["starts-mid-sentence", "the card starts in the middle of a sentence", ({ text }) => /^\**[a-z]{2,} [a-z]+/.exec(text.trimStart())?.[0]],
  ["lone-bullet", "a bullet without its text", ({ text }) => /^\s*[•●▪■◦]\s*$/m.exec(text)?.[0]],
  ["answer-label", "the label of an answer space is on the card", ({ text }) => /^\W*Your answer\W*$/m.exec(text)?.[0]],
  ["part-number", "the paper's own part number is on the card", ({ text }) => (/^\W*0 [1-9] ?\. ?[1-9]/m.exec(text) ?? /^\\?\*\d{1,2}(?=\s)/.exec(text.trimStart()))?.[0]],
  ["hyphen-minus", "the hyphen after a Greek letter is a minus sign", ({ text }) => /\\(?:alpha|beta|gamma)\s*-\s*\\(?:text|mathrm)\{[a-z]{3,}/.exec(text)?.[0]],
  ["emphasis-open", "bold print is opened and never closed", ({ plain }) => plain.replace(/\\\*/g, "").split("\n").find((line) => (line.match(/\*\*/g) ?? []).length % 2)],
  ["equal-options", "two options say the same", ({ text }) => repeated([...text.matchAll(OPTION_LINE)].map((m) => m[2].trim()).filter((o) => !o.startsWith("![")))],
  ["missing-option", "an option is missing", ({ text }) => {
    const letters = [...text.matchAll(OPTION_LINE)].map((m) => m[1]);
    const before = (letter) => String.fromCharCode(letter.charCodeAt(0) - 1);
    return letters.find((letter) => letter !== "A" && !letters.includes(before(letter)));
  }],
  ["repeated-picture", "the same picture is shown twice", ({ text }) => repeated([...text.matchAll(/!\[[^\]]*\]\(([^)]+)\)/g)].map((m) => m[1]))],
  ["nothing-to-complete", "nothing is left to complete", ({ text }) => nothingToComplete(text)],
  ["number-in-sentence", "a page or line number is in a sentence", ({ lines }) => between(lines, /^\d{1,3}$/, /.{25}[a-z,]$/, /^[a-z]{2,} /)],
  ["prose-table", "text is set as a table", ({ text }) => /^\|\s*\|\s*[A-Za-z][^|]{60,}\|\s*$\n^\| --- \| --- \|/m.exec(text)?.[0]],
  ["odd-sign", "a sign is a look-alike the app has no form for", ({ plain }) => /.{0,20}(?:\d ?◦|[ө⦵⏐〈〉])/.exec(plain)?.[0]],
  ["dollar-in-maths", "a dollar sign inside maths ends it on screen", ({ text }) => formulas(text).find((f) => /\\\$/.test(f))],
  ["digits-together", "a printed space between digits is lost in maths", ({ text }) => formulas(text).find((f) => /(?:^|[^_^\d.])[\d.]*\d \d/.test(f))],
  ["loose-atoms", "a structure's letters are loose in the text", ({ lines }) => {
    const atoms = (line) => /^\$?(?:\\mathrm\{)?[CHON](?:\}| [CHON])*\$?(?: +\$?(?:\\mathrm\{)?[CHON]\}?\$?)*$/.test(line ?? "");
    return lines.find((line, i) => atoms(line) && atoms(lines[i + 1]));
  }],
  ["tag-in-code", "a mark tag is inside a listing", ({ text }) => [...text.matchAll(/```[\s\S]*?```/g)].map((m) => /\*\*\[\d+ marks?\]\*\*/.exec(m[0])?.[0]).find(Boolean)],
  ["options-in-rows", "a row of option letters is loose under the options", ({ lines }) => {
    const entries = (line) => (line ?? "").split(/\s{2,}/).length;
    return lines.find((line, i) => /^\**A\**\s{2,}\**B\**\s{2,}\**C\**(?:\s{2,}\**D\**)?$/.test(line) && entries(lines[i - 1]) === entries(line));
  }],
];
const SPOKEN_DRAWING = /\b(?:the|this|a) (probability scale|number line|punnett square|tree diagram|venn diagram|arrangement|bar chart|pie chart|scatter diagram|histogram|graph|diagram|photograph)\b[^.\n]{0,40}\b(?:is shown|shows|below)\b/gi;
// The same, where a question may print something like it.
const CARD_FORMAT_LIKELY = [
  ["empty-gap", "a gap to fill in may be lost", ({ plain }) => /^.*\b[a-z]{2,} \.(?:\s|$)(?!\s*[.…_]).*$/m.exec(plain)?.[0]],
  ["lone-sign", "a sign stands on a line of its own", ({ lines }) => lines.find((line) => /^(?:°|\$\^\{?\\circ\}?\$|±|\$\\pm\$|[_^~|]|[,.;:)\]])$/.test(line))],
  ["notice", "a notice of the paper is on the card", ({ text }) => /^\W*(?:permission to reproduce|copyright (?:information|acknowledgements?)|acknowledge?ments?\W*$|[^\n]{0,40}\bgratefully acknowledges\b|blank page|end of (?:questions?|paper|examination))[^\n]*/im.exec(text)?.[0]],
  ["first-part", "the first part's label may be lost", ({ text }) => {
    const parts = [...text.matchAll(/^\\?\**(?:\([ivx]+\)\**\s*\**)?\(([a-h])\)/gm)].map((m) => m[1]);
    const printed = [...text.matchAll(/^\*\*(\d+)\.(\d+)\*\*/gm)].map((m) => m[2]);
    if (printed.length && !printed.includes("1")) return `.${printed.join(" .")}`;
    return parts.length && !parts.includes("a") ? `(${parts.join(")(")})` : null;
  }],
  ["raised-point", "a decimal point is a multiplication dot", ({ text }) => /\d\\cdot\d+/.exec(text)?.[0]],
  ["heading-row", "a table's headings are in its first row of values", ({ text }) => {
    const cells = (line) => (line ?? "").split("|").slice(1, -1).map((cell) => cell.trim());
    const word = (cell) => /[A-Za-z]{3}/.test(cell.replace(/\\[a-z]+/g, "")) && !/^\W*\d/.test(cell);
    const value = (cell) => /^[^A-Za-z]*$/.test(cell);
    const lines = text.split("\n");
    return lines.find((line, i) => {
      if (!/^\|(?:\s*\|)+\s*$/.test(lines[i - 2] ?? "") || !/^\|(?: *:?-+:? *\|)+/.test(lines[i - 1] ?? "")) return false;
      const rows = [];
      for (let j = i + 1; lines[j]?.startsWith("|"); j += 1) rows.push(cells(lines[j]));
      const head = cells(line);
      return head.length >= 2 && head.every(word) && rows.length >= 2 && rows.every((row) => row.slice(1).every(value)) && rows.some((row) => row.slice(1).some((cell) => /\d/.test(cell)));
    });
  }],
  ["no-arrow", "an equation may have lost its arrow", ({ lines }) =>
    lines.find((line) => {
      const said = line.replace(/\\(?:rightarrow|leftarrow|longrightarrow|rightleftharpoons|xrightarrow|to)\b/g, "→").replace(/\\[a-z]+/g, "");
      return !/^[-|!•]/.test(line) && (said.match(/\+/g) ?? []).length >= 2 && /\\(?:mathrm|text)\{[A-Z][a-z]?\}_/.test(line) && !/[=→⇌⟶≡←]|[a-z]{4,}/.test(said);
    })],
  ["nothing-to-draw-on", "the grid or axes to draw on are not shown", ({ text }) => (/!\[|\||\b(?:answer book(?:let)?|insert)\b/i.test(text) ? null : /[^.\n]*\b(?:plot|draw|sketch|shade)\b[^.\n]*\bon the (?:grid|axes|graph paper)\b[^.\n]*/i.exec(text)?.[0])],
  ["lone-letter", "a label of a picture may be loose in the text", ({ lines }) => {
    // (Spanish for "or", between the last allocation of one part and the
    // label of the other: CIE Spanish Jun 2024 Q3.)
    const either = (line, i) => line === "O" && /\bmarks?\]\**$/.test(lines[i - 1] ?? "") && /^\**\([b-h]\)/.test(lines[i + 1] ?? "");
    return between(lines.filter((line, i) => !either(line, i)), /^\$?\\?(?:mathbf\{)?\**(?![IVX]\b)[B-Z]\**\}?\$?$/, /(?<![\\a-z])[a-z]{3}/, /(?<![\\a-z])[a-z]{3}/);
  }],
  ["loose-scale", "the values of a scale are loose in the text", ({ lines }) => {
    const value = (line) => (/^\$?[-−]?\d+(?:\.\d+)?\$?$/.test(line ?? "") ? Number(line.replace(/\$/g, "").replace("−", "-")) : NaN);
    return lines.find((_, i) => {
      const [a, b, c] = [value(lines[i]), value(lines[i + 1]), value(lines[i + 2])];
      return (a > b && b > c) || (a < b && b < c);
    });
  }],
  ["gap-in-sentence", "a sentence has a wide gap where something is printed", ({ text }) => {
    const lines = text.replace(/```[\s\S]*?```/g, "").split("\n");
    const words = (line) => line.match(/\p{L}{2,}/gu)?.length ?? 0;
    return lines.find((line) => !/^\||!\[|│/.test(line) && /[\p{Ll},]{2}\**(?:[\u2003 ]{2,}|\t)\**\p{Ll}/u.test(line) && words(line) >= (line.split(/[\u2003 ]{2,}|\t/).length === 2 ? 6 : 9));
  }],
  ["star-as-bullet", "a star the paper prints begins a list", ({ text }) => /^\* +\S.*/m.exec(text.replace(/```[\s\S]*?```/g, ""))?.[0]],
  ["answers-without-boxes", "answers to tick are shown without their boxes", ({ lines }) => {
    const answer = (line) => !/^[A-H][ .)]/.test(line ?? "") && /^[^|!(\[•☐-]/.test(line ?? "") && !/[?:_]$|\bmarks?\]|\\square|☐/.test(line) && line.split(" ").length <= 8;
    const at = lines.findIndex((line, i) => /\btick\b.{0,12}\b(?:one|two|three)\b.{0,16}\bbox(?:es)?\b/i.test(line) && [1, 2, 3].every((k) => answer(lines[i + k])));
    return at >= 0 ? lines[at + 1] : null;
  }],
  ["tight-after-marks", "what follows a question's marks stands right under them", ({ text }) => /^.*\*\*\[\d+ marks?\]\*\*(?:\\\*)?[^\S\n]*\n(?!- \[MCQ:|.*\bmarks?\**\])\S.*/m.exec(text.replace(/```[\s\S]*?```/g, ""))?.[0]],
  ["credits", "the credits of the paper's sources are on the card", ({ lines }) => lines.find((line) => /^\W*(?:(?:picture|image|text|photo) credits?|acknowledge?ments?|sources used|credits)\W*$/i.test(line) || /\b(?:reproduced|reprinted|adapted) (?:by|with)(?: the)?(?: kind)? permission\b/i.test(line))],
  ["other-label", "a part is named by a label the card does not have", ({ text }) => (/^\W*\([a-h]\)/m.test(text) ? /\b(?:questions?|parts?) 0? ?\d{1,2} ?\. ?\d\b/i.exec(text)?.[0] : null)],
  ["broken-address", "a web address is broken by a space", ({ text }) => /\b(?:https?:\/\/|www\.)\S*[/.-] +[a-z0-9][\w-]*[./]\S*/.exec(text)?.[0]],
  ["caption-between", "a caption stands between two pictures, as the name of the second", ({ text }) => {
    const [first, second] = [...text.matchAll(/!\[[^\]]*\]\([^)]*\)/g)];
    if (!second) return null;
    const caption = /^\s*\**((?:Figure|Fig\.|Source|Photograph|Image|Resource) ?\d*[A-Z]?)\**\s*$/;
    const middle = caption.exec(text.slice(first.index + first[0].length, second.index));
    const own = text.slice(0, first.index).trimEnd().split("\n").pop();
    return middle && !/^\W*(?:Figure|Fig\.|Source|Photograph|Image|Resource) ?\d*[A-Z]?\b/.test(own) ? middle[1] : null;
  }],
  ["open-formula", "a formula has a hole beside its sign", ({ text }) => formulas(text).find((f) => /^\s*[+=]\s*\\q?quad|[+=]\s*\\q?quad\s*\\(?:right|left)arrow/.test(f))],
  ["loose-scripts", "a formula's raised or lowered numbers are loose in the text", ({ lines }) => lines.find((line, i) => /^\$?\d(?: +\d)+\$?$/.test(line) && [lines[i - 1], lines[i + 1]].some((near) => /\\mathrm\{[A-Z]/.test(near ?? "")))],
  ["split-by-picture", "a picture stands in the middle of a sentence", ({ lines }) => between(lines, /^!\[[^\]]*\]\([^)]*\)$/, /[a-z,]$/, /^[a-z]{2,}(?: [a-z]|[.?])/)],
  ["drawing-not-shown", "the drawing it speaks of is not shown", ({ text }) => {
    if (/\b(?:answer book(?:let)?|insert)\b/i.test(text)) return null;
    // (Each kind of drawing it speaks of is one more to show: a pie chart does not stand in for a graph.)
    const spoken = new Map([...text.matchAll(SPOKEN_DRAWING)].map((m) => [m[1].toLowerCase(), m[0]]));
    const shown = (text.match(/!\[/g) ?? []).length + (text.match(/^\|(?:\s*:?-+:?\s*\|)+$/gm) ?? []).length;
    return spoken.size > shown ? [...spoken.values()][shown] : null;
  }],
  ["broken-line", "a line breaks in the middle of a sentence", ({ text, lines }) => (text.includes("│") ? null : between(lines, /^[a-z]{2,} [a-z].*/, /^(?!- |\$).*[A-Za-z].{60,}[a-z,]$/, /^/))],
];

/// How a card is set, against the faults that card papers have shown before:
/// what no question prints fails, what is only unlikely is a warning.
export function cardFormatFindings(content) {
  const text = String(content ?? "");
  const noCode = text.replace(/```[\s\S]*?```|`[^`\n]*`/g, " ").replace(/^\|.*$/gm, "");
  const card = { text, plain: noCode.replace(MATH_SPAN, "M"), lines: noCode.split("\n").map((line) => line.trim()).filter(Boolean) };
  const found = (checks, severity) =>
    checks.flatMap(([code, what, check]) => {
      const hit = check(card);
      return hit ? [{ severity, code, detail: `${what}: "${String(hit).trim().replace(/\s+/g, " ").slice(0, 100)}"` }] : [];
    });
  return [...found(CARD_FORMAT, "fail"), ...found(CARD_FORMAT_LIKELY, "warn")];
}

// Text with the parts the app may leave off or set differently taken out: gaps,
// answer labels, mark tags, option markup, pictures, maths delimiters, spaces.
const bareWords = (text) =>
  text
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/^\s*- \[MCQ:([A-Z])\]/gm, "$1")
    .replace(/^(?:\*\*)?Your answer:?(?:\*\*)?$/gm, "")
    .replace(/\*{0,2}\[\d+\s*marks?\]\*{0,2}/g, "")
    // (A gap in a formula is shown as "\text{............}".)
    .replace(/\\text\{(?:[.…_]\s*){4,}\}|\\[lc]?dots|\\_|(?:[.…_]\s*){2,}/g, "")
    .replace(/[−–]/g, "-")
    .replace(/[\s$]|\\\\|\\[ ,]/g, "");

const GAP_RUN = /(?:[._…]\s*){6,}/;

/// What the app's display code does to a card's stored text that it should not
/// do: words of the question in the wrong option or gone, a gap to fill in
/// hidden, a part label dropped, LaTeX left outside maths.
export function displayFindings(content, shown = displayMarkdown(String(content ?? ""))) {
  const findings = [];
  const add = (code, detail) => findings.push({ severity: "fail", code, detail });
  const text = String(content ?? "");
  const lines = shown.split("\n");

  for (let i = 0; i < lines.length; i += 1) {
    const option = /^\s*- \[MCQ:([A-Z])\]\s*(.*)$/.exec(lines[i]);
    if (!option) continue;
    let body = option[2];
    for (let j = i + 1; j < lines.length && lines[j].trim() && !/^\s*- /.test(lines[j]); j += 1) body += `\n${lines[j]}`;
    const next = String.fromCharCode(option[1].charCodeAt(0) + 1);
    if (/Your answer/.test(body)) add("option-box", `"Your answer" inside option ${option[1]}`);
    else if (/\[\d+\s*marks?\]/.test(body)) add("option-box", `a mark tag inside option ${option[1]}`);
    else if (new RegExp(`\\n${next}[ .)]+\\S`).test(body) && !new RegExp(`^\\s*- \\[MCQ:${next}\\]`, "m").test(shown)) add("option-box", `option ${next} inside option ${option[1]}`);
  }

  // ("(a)", or "**07.1**" as AQA prints it.)
  const labels = (s) => (s.match(/^(?:\**\((?:[a-z]|[ivx]+)\)|\*\*\d+\.\d+\*\*)/gm) ?? []).length;
  if (labels(shown) < labels(text)) add("part-label-dropped", `${labels(text) - labels(shown)} part label(s) of the card are not shown`);

  // A gap with words on both sides, or before its full stop, is part of the question
  for (const line of text.split("\n")) {
    if (/!\[|`/.test(line) || !/[A-Za-z]{2,}\W*(?:[._…]\s*){6,}\W*(?:[A-Za-z]{2,}|\.$)/.test(line)) continue;
    // (Dots that close a line after a finished sentence are its answer's room:
    // "Tienen varios tamaños. ..........", as `showAnswerGaps` has it)
    if (/[\p{L}\p{N})\]’”]\.\s+[.…_\s]+$/u.test(line)) continue;
    const words = bareWords(line);
    // (Blanks for amounts, "...... cm, ...... cm" or "...... hours ...... minutes", are answer space)
    if (!/[A-Za-z]{4,}/.test(words.replace(/(?:hour|minute|second|degree|gram|kilogram|litre)s?/g, ""))) continue;
    if (!lines.some((l) => bareWords(l).includes(words) && (GAP_RUN.test(l) || /\\ldots/.test(l)))) {
      add("gap-hidden", `a gap to fill in is not shown: "${line.trim().slice(0, 60)}"`);
      break;
    }
  }

  const loose = /\\(?:text|frac|mathrm|mathbf|times|begin|sqrt|circ|rightarrow)\b/.exec(shown.replace(/```[\s\S]*?```|`[^`\n]*`/g, " ").replace(/\$\$[\s\S]*?\$\$|(?<!\\)\$[^$]+?(?<!\\)\$/g, " "));
  if (loose && !/\\(?:text|frac|mathrm|mathbf|times|begin|sqrt|circ|rightarrow)\b/.test(text.replace(MATH_SPAN, " "))) add("latex-shown", `LaTeX outside maths on the card: ${loose[0]}`);

  // Rows of a table keep what they say
  const have = new Set(lines.map(bareWords));
  const row = text.split("\n").find((l) => /^\|.*\|$/.test(l.trim()) && !have.has(bareWords(l)));
  if (row !== undefined) add("table-row-changed", `a table row is not shown as stored: "${row.slice(0, 60)}"`);
  return findings;
}

export function checkPaper({ cards, sourcePdf, cardsDir, cert }) {
  const findings = [];
  const add = (severity, code, detail, question = null) =>
    findings.push({ severity, code, detail, question });
  const stats = {};

  if (!Array.isArray(cards) || cards.length === 0) {
    // Say why when the source looks like page images with only a watermark
    // for a text layer: the importer treats any text as a digital paper.
    const srcPages = sourcePdf ? pdfPages(sourcePdf) : null;
    let why = "";
    if (srcPages && srcPages.length) {
      const perPage = srcPages.reduce((a, p) => a + p.replace(/\s+/g, "").length, 0) / srcPages.length;
      stats.charsPerPage = Math.round(perPage);
      if (perPage < 150) why = ` (source has only ~${stats.charsPerPage} text characters per page: likely scanned with a watermark text layer)`;
    }
    add("fail", "no-cards", `the import produced no cards${why}`);
    return { findings, stats };
  }
  stats.cards = cards.length;

  // 1. Question IDs: unique, and (as a warning) contiguous.
  const ids = cards.map((c) => Number(c.question_number));
  const dupes = ids.filter((id, i) => ids.indexOf(id) !== i);
  if (dupes.length) add("fail", "duplicate-id", `question numbers repeated: ${[...new Set(dupes)].join(", ")}`);
  const uniq = [...new Set(ids)].sort((a, b) => a - b);
  const max = uniq[uniq.length - 1];
  const gaps = [];
  for (let n = 1; n <= max; n += 1) if (!uniq.includes(n)) gaps.push(n);
  stats.ids = uniq.length;
  stats.maxId = max;
  if (gaps.length) add("warn", "id-gap", `no card for question(s) ${gaps.slice(0, 12).join(", ")}${gaps.length > 12 ? "..." : ""}`);

  // 2. Per-card content checks.
  let flagged = 0;
  for (const c of cards) {
    const q = c.question_number;
    const content = String(c.content ?? "");
    if (c.needs_review) flagged += 1;
    if (content.trim().length < 20) add("fail", "empty-card", `content is ${content.trim().length} characters`, q);
    if (content.includes("�")) add("fail", "unidentified-glyph", "contains U+FFFD", q);
    for (const f of [...cardTextFindings(content), ...cardFormatFindings(content), ...displayFindings(content)]) add(f.severity, f.code, f.detail, q);
    if (/[-]/u.test(content)) add("fail", "private-use-glyph", "contains an unmapped private-use glyph", q);
    if (!Number.isFinite(c.marks) || c.marks <= 0) add("warn", "no-marks", `marks=${JSON.stringify(c.marks)}`, q);
    const tagged = [...content.matchAll(MARK_TAG)].map((m) => Number(m[1]));
    if (tagged.length && Number.isFinite(c.marks)) {
      const sum = taggedMarks(content);
      if (sum > c.marks) add("fail", "marks-tag-overcount", `card marks=${c.marks} but tags sum to ${sum}`, q);
      else if (sum < c.marks) add("warn", "marks-tag-undercount", `card marks=${c.marks} but tags sum to ${sum}; a part's mark tag may be missing`, q);
    }
    // Figures: every referenced file must exist and not be a sliver.
    for (const m of content.matchAll(/!\[[^\]]*\]\(([^)]+)\)/g)) {
      const ref = m[1];
      const file = path.isAbsolute(ref) || existsSync(ref) ? ref : path.join(cardsDir, ref);
      if (!existsSync(file)) {
        add("fail", "figure-missing", `image file not found: ${ref}`, q);
        continue;
      }
      const size = pngSize(file);
      if (size && (size.w < 8 || size.h < 8)) add("fail", "figure-blank", `figure is ${size.w}x${size.h}px`, q);
      else if (!size && statSync(file).size < 300) add("fail", "figure-blank", "figure file is almost empty", q);
    }
    if (/\bFigure\s+\d+\b/i.test(content) && !/!\[/.test(content)) {
      add("warn", "figure-mentioned-no-image", "text mentions a figure but the card has no image", q);
    }
    if (c.needs_review) add("flag", "needs-review", "pipeline flagged this card for review", q);
  }
  stats.flaggedCards = flagged;

  if (cert) {
    if ((cert.quarantined ?? 0) > 0) add("flag", "quarantined", `${cert.quarantined} card(s) quarantined`);
    if ((cert.placeholderFallbackCards ?? 0) > 0) add("flag", "placeholder", `${cert.placeholderFallbackCards} placeholder card(s)`);
  }

  // 3. Printed paper total vs sum of card marks.
  const marksSum = cards.reduce((a, c) => a + (Number.isFinite(c.marks) ? c.marks : 0), 0);
  stats.marksSum = marksSum;
  // A choose-one paper prints the total of the questions a candidate
  // answers: count one alternative of each choice the import recorded, when
  // the paper's own text prints a choice instruction. Alternatives must carry
  // the same marks; marks lost from one of them fail the paper.
  let compared = marksSum;
  const pages = sourcePdf ? pdfPages(sourcePdf) : null;
  const choiceGroups = cert?.choiceGroups ?? [];
  if (choiceGroups.length && !(pages && CHOICE_INSTRUCTION.test(pages.join(" ")))) {
    add("warn", "choice-not-printed", `the import recorded alternatives ${JSON.stringify(choiceGroups)}, but the paper's text prints no choice instruction`);
  } else if (choiceGroups.length) {
    const byQuestion = new Map(cards.map((c) => [Number(c.question_number), Number.isFinite(c.marks) ? c.marks : 0]));
    for (const group of choiceGroups) {
      const sums = group.map((alt) => alt.reduce((a, q) => a + (byQuestion.get(q) ?? 0), 0));
      compared -= sums.reduce((a, b) => a + b, 0) - Math.max(...sums);
      if (new Set(sums).size > 1) add("fail", "choice-alternatives-differ", `alternatives ${JSON.stringify(group)} carry ${sums.join(" / ")} marks`);
    }
    stats.marksAnswered = compared;
  }
  if (!pages) {
    add("warn", "no-source-text", "could not read the source PDF text; source checks skipped");
  } else {
    stats.pages = pages.length;
    const totals = printedTotals(pages);
    stats.printedTotals = totals.candidates;
    if (totals.candidates.length === 0) {
      stats.marksTotal = "UNKNOWN";
    } else if (totals.candidates.includes(compared)) {
      stats.marksTotal = "MATCH";
    } else {
      stats.marksTotal = "MISMATCH";
      // Cards above the printed total can be a choose-one-question paper
      // whose choice was not recognised; cards below it mean marks or whole
      // questions were lost.
      const direction = compared > Math.max(...totals.candidates) ? "over" : "under";
      stats.marksTotalDirection = direction;
      const answered = compared === marksSum ? "" : ` (${compared} with one alternative of each choice)`;
      add("fail", `marks-total-${direction}`, `cards sum to ${marksSum}${answered}; the paper prints ${totals.candidates.join(" / ")}`);
    }
    // Papers that print "(Total for Question N is M marks)" give an exact
    // per-question oracle for the card's mark value.
    const perQuestion = new Map();
    for (const m of pages.join(" ").matchAll(/Total\s+for\s+Question\s+(\d+)\s+is\s+(\d+)\s+marks?/gi)) {
      perQuestion.set(Number(m[1]), Number(m[2]));
    }
    stats.printedQuestionTotals = perQuestion.size;
    for (const c of cards) {
      const printed = perQuestion.get(Number(c.question_number));
      if (printed !== undefined && printed !== c.marks) {
        add("fail", "question-marks-mismatch", `card marks=${c.marks}; the paper prints ${printed}`, c.question_number);
      }
    }
    const coverage = textCoverage(pages, cards);
    stats.textCoverage = coverage === null ? null : Number(coverage.toFixed(3));
    if (coverage !== null && coverage < 0.6) add("warn", "low-text-coverage", `only ${(coverage * 100).toFixed(0)}% of the source's distinctive words appear in the cards`);
  }

  return { findings, stats };
}

export function classify(findings, runFailures = []) {
  if (runFailures.length || findings.some((f) => f.severity === "fail")) return "FAIL";
  if (findings.some((f) => f.severity === "flag")) return "FLAGGED";
  if (findings.some((f) => f.severity === "warn")) return "REVIEW";
  return "PASS";
}
