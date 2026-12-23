#!/usr/bin/env node
// Pick a balanced triage set from papers/manifest-raw.json.
//
//   node scripts/select-papers.mjs [--in papers/manifest-raw.json] [--out papers/manifest.json] [--verify]
//   node scripts/select-papers.mjs --picks <file.json> --in <raw.json>[,<raw.json>...] --out <manifest.json> --verify
//
// --picks takes exactly the papers listed instead of the quotas: a JSON array
// of { group, dest, match }, where match is the end of one entry's rel or url.
// A pick already downloaded under any papers/download-log*.json is refused.
//
// Deterministic: within each quota the candidates are ordered by year and taken
// at evenly spaced positions, so a re-run selects the same papers. Variants
// (v2-v4), specimens, mock and practice papers are skipped unless nothing else
// is left. With --verify each pick is checked with a HEAD request (PDF, size).

import { readFileSync, readdirSync, writeFileSync } from "node:fs";

const args = process.argv.slice(2);
const arg = (name, dflt) => (args.includes(name) ? args[args.indexOf(name) + 1] : dflt);
const inPath = arg("--in", "papers/manifest-raw.json");
const outPath = arg("--out", "papers/manifest.json");
const verify = args.includes("--verify");

const raw = inPath.split(",").flatMap((f) => JSON.parse(readFileSync(f, "utf8")).entries);

// [group, path prefix (matched on the folder, then "/"), how many]
const QUOTAS = [
  ["same-boards", "Maths/A-level/Papers/Edexcel/", 6],
  ["same-boards", "Maths/A-level/Papers/Edexcel-Further/", 6],
  ["same-boards", "Maths/A-level/Papers/AQA/", 4],
  ["same-boards", "Maths/A-level/Papers/AQA-Further/", 4],
  ["same-boards", "Maths/A-level/Papers/CIE/", 8],
  ["same-boards", "Physics/A-level/Past-Papers/AQA/", 6],
  ["same-boards", "Physics/A-level/Past-Papers/Edexcel/", 6],

  ["new-boards", "Maths/A-level/Papers/OCR-MEI/", 4],
  ["new-boards", "Maths/A-level/Papers/OCR-MEI-Further/", 4],
  ["new-boards", "Maths/A-level/Papers/OCR-Further/", 4],
  ["new-boards", "Maths/A-level/Papers/WJEC/", 3],
  ["new-boards", "Maths/A-level/Papers/WJEC-Further/", 2],
  ["new-boards", "Physics/A-level/Past-Papers/OCR-A/", 5],
  ["new-boards", "Physics/A-level/Past-Papers/OCR-B/", 3],
  ["new-boards", "Physics/A-level/Past-Papers/WJEC-Wales/", 3],
  ["new-boards", "Computer-Science/A-level/Past-Papers/Eduqas/", 2],

  ["other-subjects", "Chemistry/A-level/Past-Papers/AQA/", 4],
  ["other-subjects", "Chemistry/A-level/Past-Papers/Edexcel/", 4],
  ["other-subjects", "Chemistry/A-level/Past-Papers/OCR-A/", 4],
  ["other-subjects", "Biology/A-level/Past-Papers/AQA/", 4],
  ["other-subjects", "Biology/A-level/Past-Papers/Edexcel-A/", 3],
  ["other-subjects", "Biology/A-level/Past-Papers/OCR-A/", 3],
  ["other-subjects", "Economics/A-level/Past-Papers/AQA/", 3],
  ["other-subjects", "Economics/A-level/Past-Papers/Edexcel-A/", 3],
  ["other-subjects", "Economics/A-level/Past-Papers/OCR/", 2],

  ["gcse", "Maths/GCSE/Past-Papers/Edexcel/", 4],
  ["gcse", "Maths/GCSE/Past-Papers/AQA/", 4],
  ["gcse", "Maths/GCSE/Past-Papers/OCR/", 3],
  ["gcse", "Maths/GCSE/Past-Papers/Edexcel-IGCSE-A/", 3],
  ["gcse", "Maths/GCSE/Past-Papers/CIE/", 3],
  ["gcse", "Physics/GCSE/Past-Papers/AQA/", 3],
  ["gcse", "Physics/GCSE/Past-Papers/Edexcel/", 2],
  ["gcse", "Physics/GCSE/Past-Papers/OCR-A/", 2],
  ["gcse", "Chemistry/GCSE/Past-Papers/AQA/", 3],
  ["gcse", "Biology/GCSE/Past-Papers/AQA/", 3],
  ["gcse", "Biology/GCSE/Past-Papers/Edexcel/", 2],

  ["older-awkward", "Maths/A-level/C3/Papers-Edexcel/", 3],
  ["older-awkward", "Maths/A-level/C4/Papers-Edexcel/", 3],
  ["older-awkward", "Maths/A-level/M2/Papers-Edexcel/", 3],
  ["older-awkward", "Maths/A-level/M3/Papers-Edexcel/", 2],
  ["older-awkward", "Maths/A-level/FP2/Papers-Edexcel/", 2],
  ["older-awkward", "Maths/A-level/S1/Papers-Edexcel/", 2],
  ["older-awkward", "Physics/A-level/Past-Papers/AQA-Old/", 3],
  ["older-awkward", "Maths/GCSE/Past-Papers/Edexcel-A-Old/", 2],
];

// The all-subjects measurement (Oct 2026): about five papers a subject beyond
// maths and science, across boards and levels. Each subject is its own group,
// so the triage summary's "By group" table reads per subject.
//   node scripts/select-papers.mjs --quotas subjects --in papers/manifest-raw-allsubjects.json --out papers/manifest-subjects.json --verify
const SUBJECT_QUOTAS = [
  ["english-language", "English-Language/GCSE/Past-Papers/AQA/", 2],
  ["english-language", "English-Language/GCSE/Past-Papers/OCR/", 1],
  ["english-language", "English-Language/A-level/Past-Papers/AQA/", 1],
  ["english-language", "English-Language/A-level/Past-Papers/Edexcel/", 1],
  ["english-literature", "English-Literature/GCSE/Past-Papers/OCR/", 1],
  ["english-literature", "English-Literature/GCSE/Past-Papers/WJEC-England/", 1],
  ["english-literature", "English-Literature/A-level/Past-Papers/AQA-A/", 1],
  ["english-literature", "English-Literature/A-level/Past-Papers/Edexcel/", 1],
  ["english-literature", "English-Literature/A-level/Past-Papers/OCR/", 1],
  ["history", "History/A-level/Past-Papers/AQA/", 2],
  ["history", "History/A-level/Past-Papers/Edexcel/", 2],
  ["history", "History/A-level/Past-Papers/OCR-A/", 1],
  ["geography", "Geography/GCSE/Past-Papers/AQA/", 2],
  ["geography", "Geography/GCSE/Past-Papers/Edexcel-A/", 1],
  ["geography", "Geography/A-level/Past-Papers/AQA/", 1],
  ["geography", "Geography/A-level/Past-Papers/Edexcel/", 1],
  ["psychology", "Psychology/A-level/Past-Papers/AQA/", 2],
  ["psychology", "Psychology/A-level/Past-Papers/OCR/", 1],
  ["psychology", "Psychology/A-level/Past-Papers/Edexcel/", 1],
  ["psychology", "Psychology/GCSE/Past-Papers/AQA/", 1],
  ["combined-science", "Science/GCSE/Past-Papers/AQA/", 2],
  ["combined-science", "Science/GCSE/Past-Papers/Edexcel/", 1],
  ["combined-science", "Science/GCSE/Past-Papers/OCR-A/", 1],
  ["business", "Business/GCSE/", 2],
  ["business", "Business/A-level/", 3],
  ["sociology", "Sociology/GCSE/", 2],
  ["sociology", "Sociology/A-level/", 3],
  ["religious-studies", "Religious-Studies/GCSE/", 3],
  ["religious-studies", "Religious-Studies/A-level/", 2],
  ["languages", "French/GCSE/", 3],
  ["languages", "French/A-level/", 1],
  ["languages", "Spanish/GCSE/", 2],
  ["languages", "Spanish/A-level/", 1],
  ["languages", "German/GCSE/", 2],
  ["pe", "Physical-Education/GCSE/", 2],
  ["pe", "Physical-Education/A-level/", 2],
  ["law-philosophy-politics", "Law/A-level/", 2],
  ["law-philosophy-politics", "Philosophy/A-level/", 2],
  ["law-philosophy-politics", "Politics/A-level/", 2],
  ["citizenship-media", "Citizenship/GCSE/", 2],
  ["citizenship-media", "Media-Studies/GCSE/", 2],
];
if (arg("--quotas", "") === "subjects") QUOTAS.splice(0, QUOTAS.length, ...SUBJECT_QUOTAS);

const skippable = (e) => /\(v[2-9]\)|specimen|mock|practice|sample/i.test(e.file) || /Practice|Mock|Specimen/i.test(e.rel);

function spread(list, n) {
  if (list.length <= n) return list;
  const out = [];
  for (let i = 0; i < n; i += 1) out.push(list[Math.floor(((i + 0.5) * list.length) / n)]);
  return out;
}

const picked = [];
const shortfalls = [];
const seen = new Set();
const picksPath = arg("--picks", null);
if (picksPath) {
  // (This manifest's own log is left out, so a pick can be swapped and the rest kept.)
  const ownLog = outPath.split(/[\\/]/).pop().replace(/^manifest/, "download-log");
  const had = new Map();
  for (const f of readdirSync("papers").filter((n) => /^download-log.*\.json$/.test(n) && n !== ownLog)) {
    for (const l of JSON.parse(readFileSync(`papers/${f}`, "utf8")).log) had.set(l.url ?? l.rel, l.dest ?? l.duplicateOf);
  }
  for (const p of JSON.parse(readFileSync(picksPath, "utf8"))) {
    const hits = [...new Map(raw.filter((e) => e.rel.endsWith(p.match) || e.url.endsWith(p.match)).map((e) => [e.url, e])).values()];
    if (hits.length !== 1) {
      shortfalls.push(`${p.match}: ${hits.length} entries match`);
      continue;
    }
    const e = hits[0];
    if (had.has(e.url) || had.has(e.rel)) shortfalls.push(`${p.match}: already downloaded as ${had.get(e.url) ?? had.get(e.rel)}`);
    else if (picked.some((x) => x.dest === p.dest || x.url === e.url)) shortfalls.push(`${p.match}: picked twice`);
    else picked.push({ ...e, group: p.group, dest: p.dest });
  }
  QUOTAS.length = 0;
}
for (const [group, prefix, count] of QUOTAS) {
  const pool = raw.filter((e) => e.rel.startsWith(prefix));
  let candidates = pool.filter((e) => !skippable(e));
  if (candidates.length < count) candidates = pool;
  candidates = candidates
    .map((e) => ({ ...e, _y: Number(e.year) || 0 }))
    .sort((a, b) => a._y - b._y || a.rel.localeCompare(b.rel));
  const chosen = spread(candidates, count);
  if (chosen.length < count) shortfalls.push(`${prefix}: wanted ${count}, have ${chosen.length}`);
  for (const e of chosen) {
    if (seen.has(e.url)) continue;
    seen.add(e.url);
    const { _y, ...entry } = e;
    const slug = prefix.replace(/\/$/, "").replace(/[\\/]+/g, "_");
    entry.group = group;
    entry.dest = `${slug}__${e.file.replace(/[^A-Za-z0-9._()-]+/g, "_")}.pdf`;
    picked.push(entry);
  }
}

if (verify) {
  for (const e of picked) {
    await new Promise((r) => setTimeout(r, 300));
    try {
      const res = await fetch(encodeURI(e.url), { method: "HEAD", headers: { "user-agent": "Mozilla/5.0 (MergeMark corpus builder; personal testing)" }, redirect: "follow" });
      e.status = res.status;
      e.contentType = res.headers.get("content-type");
      e.bytes = Number(res.headers.get("content-length")) || null;
      e.ok = res.ok && /pdf/i.test(e.contentType || "");
    } catch (error) {
      e.ok = false;
      e.error = String(error.message || error);
    }
  }
}

writeFileSync(outPath, JSON.stringify({ generated: new Date().toISOString(), verified: verify, count: picked.length, entries: picked }, null, 2));

const byGroup = {};
for (const e of picked) byGroup[e.group] = (byGroup[e.group] || 0) + 1;
console.log(`selected ${picked.length}`, byGroup);
if (shortfalls.length) console.log("shortfalls:\n  " + shortfalls.join("\n  "));
if (verify) {
  const ok = picked.filter((e) => e.ok);
  const bad = picked.filter((e) => !e.ok);
  const mb = ok.reduce((s, e) => s + (e.bytes || 0), 0) / 1e6;
  console.log(`verified ok=${ok.length} bad=${bad.length} total=${mb.toFixed(1)} MB (${ok.filter((e) => !e.bytes).length} without a size)`);
  for (const e of bad) console.log(`  BAD ${e.status ?? e.error} ${e.rel}`);
}
