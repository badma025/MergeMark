#!/usr/bin/env node
// Add subjects Physics & Maths Tutor does not carry (languages, business,
// sociology, religious studies, history and more) from AQA's public file
// store, where each question paper is named by its component code:
// filestore.aqa.org.uk/sample-papers-and-mark-schemes/<year>/june/AQA-<code>-QP-JUN<yy>.PDF
//
//   node scripts/board-papers-manifest.mjs [--out papers/manifest-raw-board.json]
//   node scripts/board-papers-manifest.mjs --list <file.json> [--out ...]
//
// --list reads other boards' public papers instead of AQA's codes: a JSON
// array of { subject, level, board, page } (an OCR or Cambridge past-papers
// page, whose question-paper links are all listed) and { subject, level,
// board, year, url } (one paper). Those entries are not checked here:
// select-papers.mjs --picks <file> --verify checks the ones that are picked.
//
// Every candidate is checked with a HEAD request (rate limited) and kept only
// when it answers 200 with a PDF; nothing is downloaded. Entries have the
// shape build-papers-manifest.mjs writes, so select-papers.mjs reads them.

import { readFileSync, writeFileSync } from "node:fs";

const UA = "Mozilla/5.0 (MergeMark corpus builder; personal testing)";
const DELAY_MS = 400;
const args = process.argv.slice(2);
const out = args.includes("--out") ? args[args.indexOf("--out") + 1] : "papers/manifest-raw-board.json";

// [subject, level, component codes to try]
const SUBJECTS = [
  ["Business", "GCSE", ["81321", "81322"]],
  ["Business", "A-level", ["71321", "71322", "71323"]],
  ["Sociology", "GCSE", ["81921", "81922"]],
  ["Sociology", "A-level", ["71921", "71922", "71923"]],
  ["French", "GCSE", ["8658RH", "8658RF", "8658WH", "8658LH"]],
  ["Spanish", "GCSE", ["8698RH", "8698RF", "8698WH", "8698LH"]],
  ["German", "GCSE", ["8668RH", "8668RF", "8668WH"]],
  ["French", "A-level", ["76521", "76523"]],
  ["Spanish", "A-level", ["76921", "76923"]],
  ["Religious-Studies", "GCSE", ["80621", "806211", "806212", "80622A", "80622B", "8062A"]],
  ["Religious-Studies", "A-level", ["70621", "70622A", "70622B"]],
  ["History", "GCSE", ["81451A", "81451B", "81452A", "81452B", "8145AA", "8145BA"]],
  ["Design-Technology", "GCSE", ["8552", "85521"]],
  ["Food-Preparation", "GCSE", ["8585", "85851"]],
  ["Physical-Education", "GCSE", ["85821", "85822"]],
  ["Physical-Education", "A-level", ["75821", "75822"]],
  ["Citizenship", "GCSE", ["81001", "81002"]],
  ["Drama", "GCSE", ["82611", "8261"]],
  ["Media-Studies", "GCSE", ["85721", "85722"]],
  ["Law", "A-level", ["71621", "71622", "71623"]],
  ["Philosophy", "A-level", ["71721", "71722"]],
  ["Politics", "A-level", ["71521", "71522"]],
];
const YEARS = [2022, 2023, 2024];

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const entries = [];

const listFile = args.includes("--list") ? args[args.indexOf("--list") + 1] : null;
if (listFile) {
  const add = ({ subject, level, board, year, url }) => {
    const file = decodeURIComponent(url.split("/").pop()).replace(/\.pdf$/i, "");
    entries.push({ url, rel: `${subject}/${level}/Past-Papers/${board}/${year ?? "undated"}/${file}.pdf`, subject, level, board, file, year: year ? String(year) : null });
  };
  for (const item of JSON.parse(readFileSync(listFile, "utf8"))) {
    if (item.url) {
      add(item);
      continue;
    }
    await sleep(DELAY_MS);
    const res = await fetch(item.page, { headers: { "user-agent": UA }, redirect: "follow" });
    if (!res.ok) {
      console.error(`[page] ${res.status} ${item.page}`);
      continue;
    }
    let found = 0;
    let year = null;
    // The series headings ("2023 - June series", "June 2024") and the PDF links, in page order
    for (const m of (await res.text()).matchAll(/<h[2-5][^>]*>([\s\S]*?)<\/h[2-5]>|href="([^"]+\.pdf)"/gi)) {
      if (m[1] !== undefined) {
        year = /\b(20\d{2})\b/.exec(m[1].replace(/<[^>]+>/g, " "))?.[1] ?? year;
        continue;
      }
      if (!/question-paper/i.test(m[2]) || /sample|specimen|mark-scheme|insert|modified/i.test(m[2])) continue;
      const url = new URL(m[2], item.page).href;
      if (entries.some((e) => e.url === url)) continue;
      add({ ...item, url, year: /(?:june|november|march)-(20\d{2})/i.exec(m[2])?.[1] ?? year });
      found += 1;
    }
    console.error(`[page] ${item.board} ${item.subject} ${item.level}: ${found} papers`);
  }
  writeFileSync(out, JSON.stringify({ generated: new Date().toISOString(), source: listFile, verified: false, count: entries.length, entries }, null, 2));
  console.log(`wrote ${entries.length} entries to ${out}`);
  process.exit(0);
}
let tried = 0;
for (const [subject, level, codes] of SUBJECTS) {
  let found = 0;
  for (const code of codes) {
    for (const year of YEARS) {
      const yy = String(year).slice(2);
      const file = `AQA-${code}-QP-JUN${yy}`;
      const url = `https://filestore.aqa.org.uk/sample-papers-and-mark-schemes/${year}/june/${file}.PDF`;
      await sleep(DELAY_MS);
      tried += 1;
      try {
        const res = await fetch(url, { method: "HEAD", headers: { "user-agent": UA }, redirect: "manual" });
        const type = res.headers.get("content-type") || "";
        if (res.status === 200 && /pdf/i.test(type)) {
          found += 1;
          entries.push({
            url,
            rel: `${subject}/${level}/Past-Papers/AQA/${file}.pdf`,
            subject,
            level,
            board: "AQA",
            file,
            year: String(year),
            ok: true,
            status: 200,
            contentType: type,
            bytes: Number(res.headers.get("content-length")) || null,
          });
        }
      } catch {
        // unreachable: not a candidate
      }
    }
  }
  console.error(`[aqa] ${subject} ${level}: ${found} papers`);
}

writeFileSync(out, JSON.stringify({ generated: new Date().toISOString(), source: "https://filestore.aqa.org.uk", verified: true, count: entries.length, entries }, null, 2));
console.log(`tried ${tried}, wrote ${entries.length} entries to ${out}`);
