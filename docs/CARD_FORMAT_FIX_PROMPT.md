# Fix every card fault before 1.0

You are fixing how MergeMark sets imported exam questions as cards. A blind audit on 23 December 2026 judged 60 cards from papers no fix round had seen: about 1 in 3 could mislead a student, and only 5 had no fault at all. Fix every fault it found, MAJOR and MINOR, then test on new papers and keep fixing until the finish line below is met.

The scope is decided: all 23 faults block 1.0. Don't re-plan it or ask to shorten it. This replaces the audit report's "1.0.1" suggestions.

## Read first

1. `AGENTS.md`, and your saved memory for this project (it holds the traps: battery, sleep, line endings, build folders).
2. `output/triage/run-fresh1/AUDIT_REPORT.md`: the 23 faults, every MAJOR card with both readers' notes, and how the audit was run. The card folders are in `audit-pack/` beside it.
3. `docs/RELEASE_1_0_PLAN.md`, "Verification" and "Non-negotiables", and the last sections of `docs/TRIAGE_FIX_REPORT.md`.

Three rules in those documents change for this work:

- **Audits don't stop the work.** Blind judges do the judging (see "Audit"), so carry on without waiting for the user. You still never judge your own fixes.
- **You write the code yourself.** Don't use the Astra/Flash workflow or any other agent runner. Subagents are only for blind judging and code review.
- **Some card text is meant to change**, so "no card changed" is no longer the test. "Nothing got worse" is.

## The 23 faults

Counts are from the 825 cards of `run-fresh1`. The report has the detail.

**Stage 1: app display.** The stored text is mostly right.

1. Options after E are folded into option E, and letters that label rows are read as options (10 cards). `src/lib/preprocess-mcq.ts` only knows A–E.
2. Gaps to fill in are hidden, even inside a sentence (30 cards). `stripAnswerSpaces` in `src/components/repository/QuestionCard.tsx`. Real answer lines should stay hidden.
3. "Your answer" appears inside the last option (99 cards). The import leaves it in and the display joins it.
4. A mark tag appears inside the last option (19 cards).
5. The first "(a)" is dropped when a question has options (11 cards). `preprocess-mcq.ts`.
6. Backticks show around code words (14 cards).
7. Table headers are shown in capitals, so "pH" reads "PH" and "cm³" reads "CM³" (56 cards). `src/components/common/ExamMarkdownRenderer.tsx`, the `th` class.

**Stage 2: import faults that can mislead.**

8. A source printed in the paper is missing from the card that needs it, or is joined to the card before. This includes source booklets bound into the same PDF. A source in a separate insert or recording is not a fault.
9. Reaction arrows (→ and ⇌) are dropped (9 cards in `Chemistry_AL_OCRB_P1_Jun2022`, 8 of them unflagged).
10. A raised decimal point, 2·5, is set as a multiplication dot (6 cards in `Maths_GCSE_Eduqas_C1F_Jun2023`). `layout.rs` already has `seat_raised_decimal_points` for a raised full stop, so find out why this paper gets past it.
11. Word banks and match-up tasks lose their layout.
12. A grid or axes to draw on is missing.
13. The question's own heading is missing (such as the set text), or the next question's heading is added.
14. The card records 0 marks (58 cards, 31 of which show a mark tag in their text).
15. Two tables are merged into one.
16. The card stops early, or falls back to raw page text (8 raw-text cards).
17. An answer the paper fills in as an example is missing.

**Stage 3: import faults that only look wrong.**

18. The table header row is empty (55 cards).
19. The tick symbol is lost: "Tick ( ) one box" (21 cards).
20. Page footers or the copyright notice are on the card (20 and 12 cards).
21. A label or axis is cut off a picture.
22. Bold and italics that carry meaning are lost (nearly every card). `layout.rs` already knows which glyphs are bold and italic, but the card text doesn't carry it. Keep it for emphasis, defined terms and titles, not for house-style headings.
23. Lines break in the middle of a sentence (441 cards). Joining them must not damage verse, dialogue, code, lists, equations or tables.

Do 22 and 23 last, each in its own commit. They touch most cards, and doing them earlier would hide other changes in the comparisons.

## Before the first fix

1. Create the branch `card-format-1.0`. Commit the audit's script changes already in `scripts/`. Leave `docs/MARKET_RESEARCH.md` alone.
2. Write `docs/CARD_FORMAT_1_0_PLAN.md`, the record of this work: all 23 faults with their status, cause, fix and test, the baselines, and each round's results. Copy in what you need from the audit report, because `output/` is not in git. Point to it from "Current work" in `AGENTS.md`. Update it as you go, and re-read it whenever your context has been compacted.

Baselines to compare with:

- Calibration: `output/zero-cost-orchestration/c-calibration/run-cardtext2`
- Triage of `papers/unused`: `output/triage/run-unused-cardtext2`
- The fresh papers: `output/triage/run-fresh1` (825 cards, 546 unflagged)
- Topics: `output/topic-eval/shipped.md`

## Each fix

1. Find every card with the fault, not only the judged one. The scripts in `output/triage/run-fresh1/tools/` (`census.py`, `display.mjs`) search for most of the patterns.
2. Find the cause before changing anything. `e2e_import --dump-layout`, run from `src-tauri/`, shows what the layout saw.
3. For an import fault, promote one or two papers that show it to fixtures, following the existing steps (`papers/used/`, `scripts/add-fixture.mjs`, `scripts/fixtures.mjs record` and `pack`). For a display fault, use the tests in `src/lib/`.
4. Write a test that fails for this reason, then fix the cause. Fix the general case, never one paper by name.
5. Look at the result as the app shows it (`scripts/render-cards.mjs`) beside the printed page.
6. Compare all cards with the baseline (`scripts/card-changes.mjs`). Check every card whose words, numbers, marks or pictures changed, and every card that lost its review flag, against its page. For 22 and 23, compare with bold, italics and line breaks ignored: nothing else may differ. Then check a sample of at least 60 of the changed cards by eye, including verse, code and lists.

Add an automatic check for each fault that a script can detect, in `scripts/lib/triage-invariants.mjs`, so it can't come back unnoticed.

**When something can't be read reliably**, don't guess. Show one clean picture of the whole task or source, and flag the card if anything may still be missing. This is likely for some word banks and match-up tasks. List every such case in the plan.

## Each round

A round is a group of related fixes. Finish it in this order:

1. The code-review skill on the round's changes. Fix what it finds.
2. Bump `EXTRACTION_CACHE_VERSION` in `db.rs` if the import's output changed.
3. `npm run build`, then `bash scripts/verify.sh <stamp>` in the background. It takes 1.5–2 hours. Don't edit Rust in the main tree while it runs: work in a copy of `src-tauri`. "triage exit=1" is normal, because some papers still fail; compare the papers instead.
   - Calibration must stay 22/22 fresh, 243/244 strict, 69/69 test papers and zero network attempts.
   - No paper's verdict may get worse without a reason you have checked on the page.
4. Import `papers/fresh-2026-12` again with a new stamp and compare it with `run-fresh1`:
   `node scripts/triage-papers.mjs --dir papers/fresh-2026-12 --manifest papers/manifest-fresh.json --stamp <stamp> --exe <built importer> --shard i/3 --no-render`, three side by side, then once without `--shard` and `--no-render`.
5. After the last import round, check that topics still hold up: the `topic_eval` example with `--shipped`, using the new runs. Tags it assigns by itself must still be right at least 95% of the time.
6. Commit on the branch, update the plan, and tell the user in a few lines what is fixed, what changed and what is next. Don't wait for a reply.

## Audit

Run one when all 23 faults are closed, and again after each later round of fixes.

1. **Papers:** 60 or more question papers that no round has used, across all 47 subjects and every board. Check `papers/` first, then download up to 80 with the repo's scripts, slowly, from the sources the report lists. Not from WJEC's own site: it asks automated tools to stay away. Check that each file is a question paper.
2. **Cards:** 60, one per paper, drawn with a seed and without looking at flags or findings (`tools/sample.mjs`). Everything in `output/triage/run-fresh1/tools/` has that run's paths, seed or agent IDs written into it, so copy a script and change them before using it.
3. **Pack:** `build-audit-pack.mjs` with `--ids`, then `--add-paper-pages`; `render-cards.mjs`; then `blind.mjs split <pack> 4`. Use `output/triage/run-fresh1/audit-pack/JUDGE.md` word for word, so the audits can be compared.
4. **Judges:** eight `blind-card-judge` agents at once, two per slice, each writing its own file (`verdicts-N.json` and `verdicts-N-b.json`). They run on Opus 5.5 at xhigh. Never use Fable. Give them only the instruction file, their slice and the output file's name, never your opinion or what was fixed. Confirm the model and the files they opened from their logs (`tools/judgecheck.py`).
5. **Results:** `tools/verdicts.py` compares the two readers. If they disagree, count the worse verdict. Compare with the first audit: 20 MAJOR and 5 CLEAN of 60 for each reader, and 8 of 36 unflagged cards MAJOR.
6. Every fault found, old or new, joins the plan's list and gets the same treatment. Then the papers are used up: the next audit needs new ones.

## Finish line

Stop when all of these are true:

- Every fault on the list is fixed with a test, or is in the plan's "can't be read reliably" list and its cards are flagged or show a whole picture.
- The last verify chain is clean, and no card that was right before is wrong now.
- **Two audits in a row, on different new papers,** each have:
  - no MAJOR verdict on an unflagged card, from either reader;
  - no MAJOR verdict on a flagged card, unless its cause is on the "can't be read reliably" list;
  - at least 54 of 60 cards CLEAN from each reader, and no single kind of MINOR fault on more than two cards.
- The share of cards that are unflagged on `papers/fresh-2026-12` is no lower than the 66% it started at.

Fix the MINOR faults the last audits find as well. After the second passing audit, close with a verify chain rather than another audit, unless a fix changed how the import reads papers in general.

Don't claim perfection at the end. Two clean audits show that faults are rare, not that there are none, so report the numbers.

## Never

- Never relax a gate, a threshold, an expected count, a test or `JUDGE.md` to make a number look better, and never flag cards just to take them out of the unflagged count.
- Never guess at content. A symbol's identity comes from the font, its drawn outline or the page.
- Never send paper content anywhere or add a network dependency or an AI request.
- Never push, tag, publish or touch the release drafts. Commit only on the branch.
- Never stop programs you didn't start. A development run of the app may be holding `src-tauri/target`; build in another folder.

## Stop and ask the user only if

- a fix would need a gate or an expected count changed;
- two rounds in a row bring no improvement in the audit or the counts: say what is left and what it would take;
- a download source refuses or limits you, or there aren't enough new papers for an audit;
- a fix would delete or rewrite cards already in a user's library.

When you reach the finish line, give the user: the before and after table (MAJOR, MINOR and CLEAN, by board and for unflagged cards), what changed for each of the 23 faults, the "can't be read reliably" list, 5 CLEAN cards from different papers for them to check, and what is left to do before `v1.0.0`. Remind them that cards already in a library keep their old text until the paper is imported again.
