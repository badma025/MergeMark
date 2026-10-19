# Fixing unseen-paper imports: clusters 1 to 5, round 2 and round 3

Follow-up to [TRIAGE_AUDIT_UNUSED_001.md](TRIAGE_AUDIT_UNUSED_001.md). Every run here was local: zero network attempts, zero tokens, $0. Rounds 1 and 2 (and the Windows beta that followed) are committed on branch `import-fixes-rounds-1-2`; round 3 is not committed.

## How it was measured

- **Calibration** after each cluster: the 22 original papers stayed 22/22 fresh, 243/244 strict (historical) and 69/69 (test papers), zero attempts, in every run. The extra rows are papers moved from `papers/unused/` to `papers/used/` as fixtures (cohort `triage_fixtures`, registered in `scripts/lib/zero-cost-accounting.mjs` and `scripts/fixtures/source-expected-ids.json`).
- **Triage** of what is left in `papers/unused/`, compared with run unused-001 **on the same papers** (fixtures excluded from both sides).
- **Blinded visual audit** after each cluster: a fresh seeded sample (`build-audit-pack.mjs --seed 7`, 48 cards, same strata) judged by four agents that saw only the card, its pages and its figure crops, against a written rubric (`docs/audit-rubric.md`).

Caveats that matter for reading the numbers:
- Triage PASS needs every card of a paper to be clean, so a paper moves to PASS only when its last problem goes. Most fixes lift papers from FAIL to FLAGGED first.
- Cluster 2 made the checks *see* more errors: symbols that used to pass as wrong letters are now `�` and flagged. That lowers PASS and raises "unidentified glyph" while the cards get more honest. Every such change I checked was a wrong character before (examples below).
- The audit sample is redrawn each time and is stratified toward failures, so its overall MAJOR share moves with the sample. The one fair series is the "cards from papers the checks passed" row (14 cards). Auditors also disagreed on whether a correct marks field without a visible "[N marks]" tag is MAJOR; that alone is 3-7 MAJOR cards per audit.
- The page picker in `build-audit-pack.mjs` sometimes attaches the wrong page (7-11 low-confidence verdicts per audit).

## Results on the 152 papers in every run

| run | PASS | REVIEW | FLAGGED | FAIL | totals match | marks under | 0-mark cards | glyph papers | glyph findings | cards | flagged cards |
|---|---|---|---|---|---|---|---|---|---|---|---|
| unused-001 (before) | 15 | 2 | 53 | 82 | 95 | 37 | 45 | 39 | 106 | 2125 | 593 |
| after cluster 1 | 15 | 3 | 67 | 67 | 114 | 18 | 12 | 39 | 106 | 2125 | 534 |
| after cluster 2 | 13 | 3 | 55 | 81 | 112 | 20 | 12 | 56 | 125 | 2124 | 561 |
| after cluster 3 | 16 | 3 | 52 | 81 | 113 | 19 | 12 | 55 | 152 | 2125 | 564 |
| after cluster 4 | 16 | 3 | 53 | 80 | 112 | 19 | 12 | 54 | 137 | 2132 | 551 |
| after cluster 5 | 16 | 3 | 53 | 80 | 112 | 19 | 12 | 54 | 137 | 2132 | 551 |
| after cluster 5b (no AI requests) | 16 | 3 | 53 | 80 | 112 | 19 | 12 | 54 | 137 | 2132 | 551 |
| cluster 5b, on the 147 papers left in round 2 | 16 | 3 | 53 | 75 | 108 | 18 | 12 | 53 | 135 | 2057 | 540 |
| after cluster 6 (147 papers) | 16 | 3 | 54 | 74 | 108 | 18 | 12 | 53 | 135 | 2057 | 540 |
| cluster 6, on the 137 papers left after cluster 7 | 16 | 3 | 50 | 68 | 102 | 15 | 11 | 50 | 129 | 1936 | 482 |
| after cluster 7 (137 papers) | 18 | 3 | 48 | 68 | 102 | 15 | 11 | 50 | 129 | 1936 | 374 |
| cluster 7, on the 131 papers left after cluster 8 | 18 | 3 | 48 | 62 | 102 | 10 | 10 | 48 | 126 | 1819 | 357 |
| after cluster 8 (131 papers) | 24 | 5 | 41 | 61 | 106 | 6 | 10 | 48 | 126 | 1815 | 292 |
| cluster 8, on the 126 papers left after cluster 9 (run unused-seam: c8b's cards) | 23 | 5 | 42 | 56 | 101 | 6 | 10 | 44 | 113 | 1771 | 278 |
| after cluster 9 (126 papers) | 26 | 6 | 43 | 51 | 106 | 3 | 10 | 44 | 113 | 1771 | 268 |
| after cluster 10 (126 papers) | 31 | 7 | 44 | 44 | 106 | 3 | 10 | 37 | 87 | 1771 | 243 |
| after cluster 11 (126 papers; no card changed) | 31 | 7 | 44 | 44 | 106 | 3 | 10 | 37 | 87 | 1771 | 243 |
| round 2's start (cluster 5b) on the same 126 papers | 16 | 3 | 48 | 59 | 97 | 10 | 10 | 44 | 113 | 1775 | 434 |

**Round 2 in sum**, on the 126 papers still unused after it (cluster 5b → cluster 11):
- PASS 16 → 31 and FAIL 59 → 44;
- printed total matched on 97 → 106 papers; papers with marks under it 10 → 3;
- papers with an unidentified glyph 44 → 37;
- flagged cards 434 → 243, strict cards 1341 → 1528.

The audits are the check that strict cards are right. After cluster 10, a targeted audit found 6 wrong among the 40 cards that cluster made strict ("What is left").

Round 2 moves fixtures out of `papers/unused/`, so from cluster 6 on the rows are on the papers still there (147 after cluster 6, 137 after cluster 7, 131 after cluster 8, 126 after cluster 9), with the previous run recomputed on the same papers.

Visual audit (48 cards each):

| run | passed-paper cards MAJOR (of 14) | all MAJOR (of 48) | MAJOR wrong-symbol cards unflagged |
|---|---|---|---|
| unused-001 | 2 | 21 | several (e.g. OCR-MEI "<" as "1", passed every check) |
| cluster 1 | 1 | 18 | |
| cluster 2 | 1 | 19 | 1 of 7 |
| cluster 3 | 1 | 22 | |
| cluster 4 | 1 | 18 | |
| cluster 5 | n/a | 8 of 9 scanned-paper cards (all flagged; marks right on all 9) | 0 |
| cluster 5b | 1 | 17 (no card changed since c5: auditor variation; round 2 baseline) | |
| cluster 6 | 1 | 19 (the 16 cards shared with the c5b sample got identical verdicts; the one changed MAJOR card improved) | |
| cluster 7 | 1 | 19 (one MAJOR card changed: an answer line removed; its MAJOR issues are elsewhere) | |
| cluster 8 | 2 (both AQA Chemistry GCSE Jun 2024, passing for the first time; fixed with cluster 9) | 17 of 46 | |
| cluster 9 | 1 (Edexcel A Economics Jun 2024 Q1, a chart cropped without its axis labels; unchanged since c8b) | 17 of 46 (sample shares 3 cards with c8b's) | |
| cluster 10 | 0 | 13 of 46; of the 40 cards it made strict, 6 MAJOR, none for a symbol it reads | |

## Cluster 1: OCR, CIE and WJEC mark conventions

**Root cause.** OCR and CIE print a part's allocation at the end of its dotted answer line ("(a) ………… [1]", "………… cm [1]", "\$ ………… [2]"). `is_answer_line_text` treated the whole line as answer space, so the allocation went to furniture with the dots and the card got 0 or short marks. WJEC: bracket "tallness" was measured against the page-wide median glyph size, which the 8pt "Examiner only" column pulled down, so a 12pt "[3]" beside a formula became `\left[3\right]` and "only" attached as a superscript.

**Fix.** `answer_space_mark` (layout.rs) recognises answer space that closes with an allocation: optional part label, dots, and only units and prompt tokens (a variable, "=", "or", "cm", "m/s", "days", "AB ="); a number or any other word, or a radical or fraction, makes the line question text. The allocation stays a body line as printed. Brackets are judged against their own line's type; "Examiner only" is margin furniture. Follow-ups: old Edexcel "(7)(Total 7 marks)" is the question footer (only on the question's last line, so a merged question's total stays visible); a single-part question's footer allocation is shown on the card as its tag.

**Tests.** `allocations_printed_at_the_end_of_answer_lines_stay_with_the_question` (OCR J560 Jun 24, OCR A Physics Jun 17, CIE 0580 Nov 22, WJEC Unit 1 Jun 25), `answer_space_gives_its_allocation_only_beside_units_and_prompts`, `a_question_total_printed_after_its_last_allocation_is_the_footer` (Edexcel FP2 Jun 05), `single_part_question_with_footer_only_allocation_is_strict` (tag).

**Numbers.** Papers whose card marks fall short of the printed total: 37 → 18. Cards with 0 marks: 45 → 12. Printed total matched: 95 → 114 papers. FAIL 82 → 67 (to FLAGGED). PASS unchanged (15). Audit MAJOR 21 → 18; marks-family MAJOR cards 11 → 7.

## Cluster 2: symbol fonts and text layers

**Root causes** (each from the fonts' own data):
- **MathMagic** (OCR, CIE): fonts without a ToUnicode map draw symbols at ASCII codes (`MMBinary` "'" is ÷, "#" ×; `MMExtra` "1" is <; `MMRelation` "G" is ⩽; `MMVariableA` letters are parentheses in steps of size; `MMVariable` "J K L" are bracket pieces; `MMGreek` "r" is π).
- **Advent 3B2** (AQA): ToUnicode maps name the slot, not the symbol ("¼" is =, "þ" +, ":" the decimal point); control-range glyphs "C0/C2/C20/C21" are − × ≤ ≥; its Σ hangs from its origin, so it was laid out on a line of its own.
- **Times New Roman CID subsets** (Edexcel): for glyphs neither ToUnicode nor the subset's (absent) `cmap` names, PDFium reports the **glyph id** as the character: glyph 237 (minus) arrives as "í", digits as control codes.
- **Euclid Extra**: ⇌ and the standard-state sign ⦵ (arriving as "d"); **Euclid Symbol** CIDs; **Wingdings** 0xFC is the tick ✓; the sun sign ☉ is drawn as a ring and a dot with no character; CIE `NewMathSymb` names its glyphs (`thetaslant`, `degrees`) under control codes.
- The sanitizer deleted "box" before a full stop ("Tick (✓) one ." , "from the .").

**Fix.** Per-font identity tables, each entry established from the rendered glyph in a fixture paper (`mathmagic`, `advent`, `mathtype_private`, Wingdings tick); unlisted codes of these symbol fonts are `�` (flagged), never a guessed letter. Glyph-id resolution for CID fonts through Times New Roman's glyph order (generated from the four Windows faces, ids agreeing in all four), accepted only when the PDF's stated width is that glyph's advance, the font's named glyphs agree with the order, and no other font of the family on the page could give the value (otherwise the glyph's measured advance decides, else `�`). Hanging big operators take their line's baseline from the maths axis. A ring-and-dot after a letter is ☉. "box" after a determiner is prose.

**Tests.** `symbol_fonts_read_as_the_symbols_they_draw` (OCR J560 Jun 24, OCR MEI Jun 25, CIE 0580 Nov 22, AQA 7357/1 Jun 19, Edexcel chemistry Jun 22, Edexcel physics 2018, AQA Biology GCSE Jun 22), `to_unicode_maps_parse_chars_ranges_and_packed_strings`, `glyph_ids_resolve_only_on_the_source_evidence`, `symbol_font_codes_not_established_stay_unknown`, `box_as_the_noun_of_a_sentence_is_question_text`.

**Numbers.** PASS 15 → 13 and glyph papers 39 → 56 after this cluster alone: papers that had been passing with wrong symbols now fail honestly (M2 Jan 2009 "0 - t - 6" for 0 ≤ t ≤ 6; OCR MEI Nov 21 "y H 2x²" for y ⩾ 2x²; OCR Biology "6Rd²" for 6Σd²). On the fixtures the fixed papers read correctly (OCR MEI Q6 "0° < x < 360°", AQA Q8 "P(n) = Σ…", "3.25 × 10⁻¹¹", "L☉", "⇌", "E⦵"). In the audit, wrong-symbol MAJOR cards went from mostly unflagged to 6 of 7 flagged. The MathMagic identities found on the CIE fixture then carried to holdout OCR-MEI papers: three of them reached PASS after cluster 3's run.

## Cluster 3: merged questions and page furniture

**Root causes.** AQA Nov 17 Q26 opens with maths ("26  a² − b² ≡ …"), which the "number followed by lowercase prose is a quantity" guard rejected, so Q25 carried Q26. `END_MARKER_RE` knew "total for paper is N marks" but not "TOTAL FOR PAPER = 90 MARKS", and "end of question(s)" but not "END OF QUESTION PAPER", so the last question took the extra-answer pages, the copyright block and the OCR logo page. WJEC's blank-page notice sits mid-page under a page number. OCR's "© OCR 2024" footer touches the last dotted line, so it failed the "isolated" test. Upright axis titles are rotated text, which the figure crop never grew into.

**Fix.** Maths-led headings (number, then a maths span) open questions; both end-of-paper wordings end the map; the blank-page notice is navigation on the page that carries "BLANK PAGE"; answer space is not a neighbour for the footer test; rotated text other than the margin strips grows a figure crop like other labels.

**Tests.** `questions_end_at_the_paper_end_and_maths_led_headings_open_questions` (Edexcel physics 2018, Edexcel chemistry Jun 22, OCR J560 Jun 24, AQA 8300 Nov 17, OCR Economics Jun 24, WJEC Unit 1 Jun 25), `an_axis_title_printed_upright_along_the_axis_is_in_the_figure_crop`.

**Numbers.** PASS 13 → 16 (OCR MEI Jun 19, Jun 23, MEI Further Nov 20; the cluster-2 MathMagic additions made in this run carried to them). AQA Nov 17 fixture now maps 30 of 30 questions.

## Cluster 4: the OCR Economics collapse

**Root cause.** Not missing question numbers: OCR prints "2*", "3*" (quality of extended response assessed) and `HEAD_RE` did not accept the star, so questions 2-5 folded into Q1 (Q1 itself is "1" with parts (a)-(e)).

**Fix.** The star is part of a heading (also after a part label, "1 (a)*"); the card keeps it as "\*"; the "OR" between alternative questions is navigation only when the next line opens a question; "Question No. ……" is answer space; "Section B starts on the next page" is navigation.

**Tests.** `headings_marked_for_extended_response_open_questions` (OCR H460/01 Jun 24), `extended_response_heading_is_stripped_whole`.

**Numbers.** Fixture: 1 card → 5, all strict, IDs match. Holdout OCR Economics Nov 20: 1 card → 5 (30 + 2×25 + 2×25; triage reports "marks over" because a candidate answers one of each pair). Cards 2125 → 2132, ID gaps 19 → 17. PASS unchanged (16). Papers with no question numbers at all remain unhandled (none in the corpus).

## Cluster 5: scanned papers and local OCR

**Root cause.** Any extracted text makes a paper "digital" (the cost policy: zero cloud requests), so a paper whose only text is a watermark ("PMT") went through the layout path with nothing to read: 0 cards and no explanation. edexcel '19 is not a picture scan at all: its text is drawn as outlines and picture strips. A paper with no text at all went to the vision models; offline that is 19 refused requests.

**Fix** (your choice of engine): `src/ocr.rs` uses Windows' own OCR (`Windows.Media.Ocr`, via the `windows` crate that was already in Cargo.lock: a direct dependency edge, no new package, built `--offline`). A page is read when it has print but no text except a watermark, and only when such pages are half the paper or more (a digital paper's picture page is never OCR'd). OCR lines get the same furniture and answer-line rules; every question on an OCR page fails strict with `ocr_transcription` and is kept for review, on the layout and the text-layer paths (provenance by the exact OCR text). Pages the engine cannot read are reported. macOS (Vision) and Linux (tesseract) have no backend yet: there a scan is detected and reported, never guessed.

**Behaviour change to note.** On Windows a fully scanned paper is now imported locally (flagged for review) instead of being sent to the vision models with the user's key. README updated.

**Tests.** `scanned_pages_are_read_by_local_ocr_and_never_clean` (Edexcel M3 Jun 04), `only_a_mostly_text_free_paper_is_read_as_a_scan`.

**Numbers.** Fixtures: Edexcel M3 Jun 04 (scanned) 0 cards / 19 refused requests → 7 cards, marks 75 of 75, all flagged, 0 requests; Delphis S1 paper (scanned) 0 → 7 cards, marks match the page; edexcel '19 (outlined) 0 → 17 of 18 questions (Q13's heading not read). None strict. Triage of the three: FAIL (no cards) → FLAGGED. Blinded audit of 9 of their cards: 8 MAJOR (OCR loses powers, fractions, Greek letters), 1 MINOR, all flagged, marks correct on all 9. No scanned papers remain in `papers/unused/`, so the holdout only shows that nothing else changed: every count identical to cluster 4.

## Cluster 5b: no AI requests of any kind

**Root cause.** The local import was one branch of a pipeline built around AI models. A paper took it only when its text layer made it "digital". Anything else fell through to text-first, crop-first, vision and repair requests: a scan with no local OCR, a picture, or a mark scheme the local reader declined. Those requests went to a provider resolved from the user's saved key, or the built-in free tier. I measured this with a local listener standing in for the network, set as the proxy for every HTTP(S) request the process makes, with a key saved:
- the scanned fixture Edexcel M3 Jun 04, with OCR switched off: requests left the machine;
- the mark scheme 07 (C3/C4 legacy): 25 connections;
- fetch models, generate topics, the worksheet generator, and the OpenRouter usage and generation-cost lookups: 5 connections;
- every question import with a key saved also called OpenRouter's usage API afterwards, whatever the paper.

Found in passing:
- **Mark-scheme hang.** The mark-scheme import locked the database twice (a shadowed guard), so any scheme the reader accepted hung the import.
- **Invented history.** Local imports wrote invented token counts and costs to the import history (an estimate of 1400 tokens a page).
- **Misleading report.** The report could say "0 questions extracted" for a paper nobody read.

**Fix.**
- **No HTTP client.** `reqwest` is gone from MergeMark's dependencies, along with `llm.rs`, `billing.rs`, `cost.rs` and `json_salvage.rs`. (The lockfile still lists `reqwest` because Tauri names it for other targets; nothing builds it here.) The window's content-security policy no longer allows OpenAI, Anthropic, Google or a local Ollama port. A test fails if either comes back.
- **Every import is local, and the pipeline has no model client.**
  - **Question papers:** the layout map and the local transcriber only, for every document. The structure pass, the hybrid map, the per-page fallback, and the text-first, crop-first, vision and repair stages are deleted, not just refused.
  - **Unread pages:** pages no local reader could read are listed in the report (`pagesNotTranscribed`) and quarantined.
  - **Nothing read:** an import that read no questions fails with the reason. For example: "This paper was not transcribed: pages … are scanned, and this computer has no local OCR engine…". Pictures and "no question headings" get their own messages.
  - **Mark schemes:** the local reader only. A refusal fails the import, with the reader's reason.
- **AI-only features** (your choice: disabled, UI kept). Each of these answers "MergeMark works offline: it sends nothing to AI services, so this feature is turned off." and reads no stored key:
  - `fetch_models`, `generate_topics_for_module`, `generate_worksheet_from_pdf`;
  - `get_usage_status`, `set_byok_key`;
  - `get_openrouter_usage`, `get_generation_cost`.
- **The screens:**
  - **Settings:** the key, base-URL and model fields are shown but disabled, and nothing typed there is stored or sent.
  - **Import screen:** it no longer reads or sends a key or model, and a failed import no longer also shows "finished with review items".
  - **Import history:** local imports are recorded at 0 tokens and $0.
- **Extraction cache:** it no longer depends on the model. The cache version is now 4, so entries cached from model runs are dropped.
- **`e2e_import`:**
  - It is offline-only. `--offline` is still accepted.
  - A new `--mark-scheme` mode runs the local mark-scheme reader.
  - `--dump-layout` now also writes `glyphs.txt`, every glyph with its position and font.
  - The certification keeps the request fields the calibration checks; they are now zero by construction, with `"modelClient": "none"`, which the calibration requires.
- **README:** BYOK and the free parses are removed, and "How importing works", the feature list and the tech-stack line are rewritten.
- **Size:** 12,315 lines of Rust are gone (`pipeline.rs` 12,602 → 4,272).

Left as they were:
- A key saved by an earlier version stays in the old `usage_config` table of an existing database. Nothing reads it.
- The command names `parse_pdf_vision` and `parse_mark_scheme_vision` are unchanged.
- The local seam still runs carved questions through scaffolding written for model output. This is offered as a separate task, "Simplify the Tier-0 build seam".

**Tests.**
- `a_scan_with_no_local_ocr_is_not_transcribed_and_sends_nothing` (Edexcel M3 Jun 04, with OCR switched off for the test).
- `a_mark_scheme_the_local_reader_refuses_sends_nothing` (the 07 C3/C4 mark scheme, now a fixture in `papers/used/`).
- `ai_only_features_answer_that_mergemark_works_offline`.
- `mergemark_has_no_way_to_reach_an_ai_service` (Cargo.toml and the CSP).
- `a_mark_scheme_the_local_reader_accepts_maps_onto_its_questions`. I checked it times out with the old double lock.
- `pictures_with_no_text_are_reported_not_transcribed`.
- `mark_scheme_tier0_refusal_is_reported_without_partial_answers`.
- Frontend: script tests for the new `modelClient` gate.

The first three went red on the old code. The tests of the deleted cloud stages were deleted with them, 98 in all, mostly pipeline mock-model tests. Tests of local behaviour that used a mock client keep their assertions without it.

**Numbers.**
- **cargo test:** 340 passed, 0 failed (434 tests before, 344 now).
- **Calibration c5b:** 38/38 OK. Historical 243/244 strict, test papers 69/69.
- **Triage unused-c5b:** PASS 16, REVIEW 3, FLAGGED 53, FAIL 80.
- **Cards:** identical to c5 on all 38 calibration papers and all 152 triage papers, apart from diagram file names.
- **Requests:** now impossible.
- **Blinded audit c5b** (fresh, same seeded 48 cards): 17 MAJOR (c4: 18); cards from passing papers, 1 MAJOR of 14 (c4: 1). No card changed, so the difference is auditor variation. This audit is round 2's baseline.
- **After the review fixes:** they change no card on any of the 190 papers, none of which has an unread page. Only messages, comments and names changed.

## Cluster 5c: local mark-scheme coverage

Seven mark schemes exist locally: the `0*_ms.pdf` set, now six in `papers/unused/` and one (07) in `papers/used/`. Run through the local reader (`e2e_import --mark-scheme`): **0 of 7 accepted.** Before 5b, each of them fell back to 9–78 image requests.

| scheme | pages | refused at | reason |
|---|---|---|---|
| 01 Edexcel 9MA0 P1 (Jun 22) | 33 | page 1 | the cover page ("Mark Scheme (Results)…") is not taken as preamble: `unrecognized table or continuation` |
| 02 Edexcel Further CP1 | 21 | page 6 | `unmapped glyph 38`: a character with no Unicode |
| 03 AQA Physics P1 | 23 | page 14 | `unmapped glyph 119` |
| 04 CIE 9709 P1 | 19 | page 2 | `rotated layout unsupported` (a landscape page) |
| 05 AQA CS 7517/1 (Jun 22) | 52 | page 2 | general marking guidance prose, not taken as preamble |
| 06 community PMT pack | 25 | page 1 | not a board scheme: worked answers laid out as a worksheet |
| 07 CIE 9709/11 (Jun 14) | 7 | page 1 | the cover page ("MARK SCHEME for the May/June 2014 series…") is not taken as preamble |

With the AI fallback gone, a mark scheme can be imported today only if it uses an AQA or Pearson table layout and every page is a recognised table or a recognised preamble. The refusals fall into four kinds:
- cover and guidance pages the preamble rule misses (4 schemes);
- unmapped glyphs (2);
- rotated pages (1);
- a non-board layout (1).

Fixing them is follow-on work under the same rules: fixtures and holdouts, never guess. The census output is in `output/fix-log/ms-census-c5b/`.

## Cluster 6: strict cards that don't render

**Root causes.**

- **Limits split in two.** Each from the glyph data (`e2e_import --dump-layout`, `glyphs.txt`):
  - *Edexcel Further Jun 2025 Q1*, `\int_{1.5}^{2.}^{5}`. An integral's limits are found in a window beside the sign; for this sign the window ends at x = 279.7. The upper limit "2.5" is three glyphs, and its "5" starts at x0 = 279.8, just outside. So "2." became the limit and "5" a second superscript.
  - *AQA Further Jun 2025 Q8(c)*, `\sum_{r=}^{2c}_c`. A different cause: the window does reach the "c" of the lower limit "r = c", but a limit must be script-size, at most 0.85 of the page's text size (11 pt, so 9.35 pt). This paper sets its italic maths letters at 12 pt beside 11 pt Arial (12 of the 15 Times-Italic letters on the page), and the limit's "c" is 9.6 pt, 0.8 of its own font's size. So "c" was not taken and became a second subscript. (My first draft gave this the integral's cause; the fixture showed otherwise.)
- **Minus outside the maths** (physics '18 Q17 and Q22, "A – $6.76 \times 10^{14}$ J").
  - The minus is drawn in Cambria Math; the text layer calls it an en dash.
  - The rule "a standalone dash between maths is a minus sign" needs maths *before* the dash. In an option, the dash follows the option letter, which is prose. So the minus stayed text, outside the `$…$`.
  - The app's preprocessor then made it worse. `healFracturedMath` means to move such a minus inside the maths, but its replacement `'$1-$2$'` printed the dash *and* a hyphen, dropped the space before it and misplaced the closing `$`. "- [MCQ:A] – $6.76…$ J" became "- [MCQ:A]--6.76…$ J$", and the render check saw the option marker as leaked.
- **The Biology table** (Edexcel A Biology Jun 2021 Q5). The table is valid Markdown, and the app renders it. The render check rendered only the text before the card's first option and the option lines, so a table printed between two option groups was never rendered.
  - The same card has a real display defect in the app. `fuseSplitMcqLines` assumes the options end the card, so it folded parts (iv) and (c) into option D.
- **No gate saw it.** The Tier-0 gates checked `$` pairing but not what KaTeX can typeset, so all of these were strict.

**Fix.**
- **Limits.**
  - A limit found in the window is extended along its own baseline through script-size items no more than a script space apart (`extend_limit`).
  - Script size is measured against the larger of the page's text size and the size the item's own font is set at in the text: the median size of that font's letters and digits on the page (`font_text_sizes`). A font set no larger than the text is judged as before.
- **Minus signs.** A lone dash drawn in a maths font, before maths, is a minus. A minus opening a math run is joined to what follows (`$-6.76…$`).
- **New gate.** `math_structure_errors` (validate.rs) finds three faults:
  - a second superscript or subscript on one base;
  - unbalanced braces;
  - a backslash that starts no command, or ends the maths.

  It reads math spans the way the app's renderer does: a dollar after an odd run of backslashes is a literal in prose ("\$5"), but nothing is escaped inside maths. So CIE Nov 2016 Q5's answer prompt "Bills $= \$ ……" is the maths "= \", which KaTeX rejects. It is a Tier-0 gate (`math_structure`) and part of `card_structure_errors`.
- **App preprocessor.**
  - `healFracturedMath` now moves only a minus that touches an opening `$`. A spaced dash stays as printed.
  - `fuseSplitMcqLines` ends an option list at a part label after a blank line, and keeps the rest of the card below the list.
- **Render check** (`verify-corpus-render.mjs`): it now renders everything that is not an option line. It checks more text than before, not less: the KaTeX, leaked-marker and table checks are unchanged.

**Tests.** Each went red on the old code. The fixtures are Edexcel Further Jun 2025, AQA Further Jun 2025, physics '18, Edexcel A Biology Jun 2021 and CIE Nov 2016 (v1), all now in `papers/used/`. The holdouts are Edexcel Oct 2021, AQA Jun 2021 and WJEC Unit 1 Jun 2023, still in `papers/unused/`.
- `a_limit_printed_as_several_glyphs_stays_one_limit` (Edexcel Further Q1).
- `a_limit_letter_in_a_font_set_larger_than_the_text_stays_in_the_limit` (AQA Further Q8).
- `a_minus_drawn_in_a_maths_font_after_an_option_letter_is_maths` (physics '18 Q17, Q22).
- `math_the_renderer_cannot_typeset_is_a_structure_error`. It uses the two fixtures' split limits, plus synthetic strings for the other faults and for valid LaTeX that must pass (`pmatrix`, `{}^{14}_{6}`, `\$5`, a `\\` row break before `$$`). The valid forms come from KaTeX's grammar, not from a paper.
- `a_dollar_inside_maths_closes_it_as_the_renderer_reads_it` (CIE Nov 2016 Q5). The renderer's reading was checked with `output/fix-log/mathspans.mjs`.
- Frontend:
  - "the parts printed after an option list stay outside its last option" (Edexcel A Biology Q5);
  - "a minus touching an opening dollar moves inside the maths", including physics '18 Q17's option line.

**How the gate was checked.** I ran it over every card of a run: 2,670 cards, calibration plus triage, all of whose content is unchanged by the gate. This is a measurement, not a tuning set. It flags 4 cards, all of which KaTeX rejects: the AQA Further Q8 sum, and three holdout cards (Edexcel Oct 2021 Q12, WJEC Jun 2023 Q6, and the CIE Q5 that then became a fixture). It flags no calibration card. Before reading spans as the renderer does, it flagged 2 of these 4.

**Numbers.**
- **cargo test:** 345 passed, 0 failed.
- **Calibration c6b:** 43/43 OK. Historical 243/244 strict, test papers 69/69, zero attempts. Cards are identical to c6 on all 41 earlier rows. The five fixtures:
  - Edexcel Further Jun 2025, physics '18, Edexcel A Biology Jun 2021 and AQA Further Jun 2025 render cleanly (AQA Further Q8 is now `\sum_{r=c}^{2c}`, strict).
  - CIE Nov 2016 Q5 is flagged and still fails to render. Its "Bills = $ ……" lines are dotted answer prompts, cluster 7's subject.
- **Triage unused-c6b**, on the 147 papers still in `papers/unused/` (compared with c5b on the same papers):
  - render-error findings 8 → 4 (papers 5 → 3), and none of the 4 is on a strict card;
  - FAIL 75 → 74 (Edexcel Chemistry Jun 2020, whose table now passes the render check, to FLAGGED); nothing else moved.
- **Holdouts:**
  - AQA Jun 2021 Q15 is fixed: `\int_{6.3}^{6.4}`, three times.
  - Three cards still fail to render, all flagged, each with a different defect: Edexcel Oct 2021 Q12 (`($$\text{u}$$^{-1}$)`), WJEC Unit 1 Jun 2023 Q6 (`A^{\$}BC`) and AQA Physics Jun 2022 Q5 (a fraction of text outside the maths).
  - One holdout card changed between c6 and c6b: AQA Jun 2023 Q8, `\int_0` → `\int_{0}`, which renders the same. The card is strict, but its upper limit π/2 sits on a line of its own: a defect no gate catches, left as a holdout.
- **Blinded audit c6** (drawn from run c6; no holdout card in it changed in c6b): 19 MAJOR of 48 (c5b: 17). Cards from passing papers: 1 MAJOR of 14 (c5b: 1). The two samples share 16 cards, all with identical verdicts. Of the MAJOR cards, only Edexcel M2 Jan 2009 Q4 changed, and it improved: `\frac{- 432}` → `\frac{-432}`. Its MAJOR is the `�` glyphs (cluster 10). So the difference is the sample, not the change.

## Cluster 7: answer space left in cards

**Root cause.** A dotted answer line under a label ("Total resistance = ………", "Light intensity = ……… lux", "Explanation ………", "……… kilometres per hour") was question text to the layout. `is_answer_line_text` accepts at most 6 visible characters beside the dots, and `answer_space_mark` only lines that end in a printed allocation. The drawn-rule form of the same prompt ("temperature = ____ K") was already answer space (`is_answer_prompt`, `FurnitureKind::AnswerPrompt`). So the dotted lines stayed in the card, and the `leftover_answer_line` gate flagged it.

**Fix.** `dotted_answer_prompt` (layout.rs) treats "label (= or :) dots [unit]" as answer space (`AnswerPrompt`), and an allocation printed at its end ("Energy = ……… J [2]") stays a body line through the existing rescue (`answer_space_tag`).
- **The label:**
  - either up to eight words ending in "=" or ":" (outside the maths, as `is_answer_prompt` reads "=");
  - or up to four words, each with a letter, that read as a name, not a sentence.
- **Question text, never answer space:**
  - a command ("Name the gas ………", "Calculate 15% of 80 = ………"; "Name of compound" is still a label);
  - a sentence that runs on into the blank: the cloze "The nucleus contains protons and ………", "Energy is transferred ………", or the last line of a wrapped description, "for communication ………";
  - printed data ("1 3 6 10 ………");
  - maths other than units beside the blank ("√x = ………", as cluster 1 decided);
  - a blank inside a script (a nuclide to complete, "${}^{……}_{……}\mathrm{K}$").
- **Units:** one closed vocabulary, `ANSWER_UNITS`, now shared with `answer_space_mark`. It is the cluster 1 list plus the units the fixtures print: lux, Bq, eV, kWh, rad, dB, words such as "kilometres per hour", and "/mol".
- **Currency:** a currency sign before the blank is its unit ("Bills = $ ………", CIE Nov 2016 Q5).

**Tests.** On the fixtures Edexcel Physics AS Jun 2022 P1, OCR A Chemistry Jun 2024 and OCR A Physics GCSE Nov 2020 (now in `papers/used/`), with lines from the calibration fixtures (CIE Nov 2016, Edexcel Chemistry Jun 2022, OCR A Physics Jun 2017):
- `a_dotted_answer_line_under_a_short_label_is_answer_space`: 13 prompts that go and 15 lines of question text that stay;
- `dotted_answer_lines_leave_the_card_and_cloze_blanks_stay`.

Each went red on the old code.

**Review.**
- The full test suite first caught that the rule would drop OCR J560 Jun 2024 Q13's printed sequence "1 3 6 10 ……… [1]" (cluster 1's test). Labels now need letters.
- The code review then found:
  - a second unit list that had already drifted from `answer_space_mark`'s;
  - no maths, command or nuclide guard on labelled lines;
  - a run-on check that looked only at the last word.

  All are fixed, with test cases. On the holdouts, run c7 had dropped one line of question text: Edexcel Physics GCSE Jun 2024's "produced in an aerial and can be used / for communication ………". The corrected rule keeps it: a label never opens with a function word.

**Numbers.**
- **cargo test:** 347 passed, 0 failed.
- **Calibration c7b:** 53/53 OK. Historical 243/244 strict, test papers 69/69, zero attempts. Run c7 changed cards on fixtures only, and every line it removed was a labelled dotted prompt ("energy = ……… J", "Colour in region E ………", "Answer ……… %"). No marks changed. Strict cards rose on OCR A Physics Jun 2017 (19 → 22), Edexcel '18 (15 → 18), Edexcel Chemistry Jun 2022 (5 → 7) and CIE Nov 2016 (7 → 8). The review corrections changed no calibration card.
- **Triage unused-c7b**, on the 137 papers still in `papers/unused/` (compared with c6b on the same papers):
  - flagged cards 482 → 374;
  - cards flagged `leftover_answer_line` 176 → 51;
  - PASS 16 → 18 (Edexcel A Biology Jun 2018 and Edexcel Physics Jun 2020, from FLAGGED);
  - `no_terminal_ending` 79 → 83: four cards whose prompt was removed now show the ending problem underneath (cluster 8).
- **Holdouts:**
  - Edexcel Physics AS Jun 2017 P2: answer-line cards 5 → 0.
  - Edexcel Physics AS Jun 2025 P2: 4 → 1.
- **The correction cycle (c7 → c7b) on the holdouts.** It changed five cards:
  - it restored the question text "for communication ………";
  - it kept four genuine prompts, so those cards stay flagged with nothing lost: `KE_{\max} = ………`, "Number of α particles = ………" and its β line, and a 62-character label.
  - It also undid run c7's one gain on OCR A Physics Nov 2021 Q2: the "σ = ……… Pa [2]" and "ε = ……… [2]" allocations, back to the c6b state (10 of 14 marks). Symbols that name a quantity are handled in cluster 9.
- **Blinded audit c7b:** 19 MAJOR of 48 (c6: 19); cards from passing papers 1 MAJOR of 14 (c6: 1). Only one MAJOR card changed in cluster 7: Edexcel IGCSE Jan 2014 Q10 lost a "……… minutes" answer line, and its MAJOR issues are a wrong symbol and a figure crop. One MAJOR, OCR A Physics Jun 2019 Q16 (an empty card), is cluster 9's first finding.

## Cluster 8: question ends

Each cause below was found from a fixture's layout dump and from what the gate actually saw (a temporary `[DEBUG-c8]` print of the body at the `no_terminal_ending` gate, since removed).

**Root causes and fixes.**
- **WJEC bodies ending in "." still failed** (WJEC Further Unit 2 Jun 2024 Q1, Q3–Q6).
  - *Page numbers.* At the gate those bodies ended in a page number ("…part (c).\n[2]\n5\n6"); a later step strips it, so the cards looked ended. WJEC prints each page's own number centred 72 pt from the top, just below the running-header zone (0.068 of the page). It is now page furniture when it is the page's own number, centred, isolated and above the body.
  - *Decimal points.* The same dump showed WJEC's decimal point printed as a full stop raised 3 pt ("2·5"). It started a line of its own and the number read "2 5" ("mean 2 5", "0 3"): a changed number, found in passing. A full stop between two digits on one baseline, raised by under half its size, now takes their baseline (`seat_raised_decimal_points`).
- **Unpunctuated commands** (Edexcel GCSE "Write down two factors of 12", "Work out the lowest common multiple (LCM) of 24 and 56"). The question's printed total "(Total for Question 21 is 2 marks)" follows them, but the card's tag is added only after the gates run. A layout body that closes on its own printed total, with nothing kept after it, is now ended (`QuestionBody::ends_at_footer`, used by both ending checks). That is source evidence, like `ends_with_reference`.
  - Commands under 30 characters ("Write down two factors of 12") now fail `too_short` instead. That threshold is left as it is.
- **Furniture in the body:**
  - *Section totals and candidates' instructions:* "TOTAL FOR SECTION A = 20 MARKS" (also "TOTAL FOR STATISTICS IS 50 MARKS"), "Turn over for the next section", "Your answer", "Start your answer here", "Save your work for Question 1 as a word processed document named Answers.", "Extra space is available on the next page if needed", "QUESTION 20 IS THE / LAST QUESTION IN SECTION A", the board's "© OCR 2018" and "© WJEC CBAC Ltd. (…)" lines, and an extract's "Source: News reports, 2019". These are now navigation furniture, matched on the line with its maths unwrapped, since section totals are typeset in bold maths.
  - *AQA's "Typesetter code"* is a bottom-zone footer.
  - *A bare "END"* (Edexcel S1 Nov 2003) ends the paper only when it is the paper's last text and not a line of code, because pseudocode ends blocks with "END".
  - *A question's own "Q7" label* at its foot (Edexcel C4 Jan 2011) leaves the body.
- **AQA tick boxes** ("Tick (✓) one box." over "Burette / Pipette / Syringe / Tube"). Each option has an empty square box drawn to its right, as four strokes about 28 pt across. A column of 2–5 such lines straight after the instruction is the question's list of options. A body that closes on that list is ended (`QuestionBody::ends_on_tick_options`), and the options stay exactly as printed. A row of choices across the page ("25%  50%  75%  100%") is not such a column, and neither is a list with an unboxed line in it.
- **Labels over answer space** (AQA Chemistry Jun 2017: "Mechanism" over an empty space to draw in, "Justification" over ruled lines). The convention that drops a label beside its rule (`labelled_space`) now also covers a one- or two-word label above ruled lines or empty space. A command ("Explain why…") or a tick-box option never counts as one.
- **Found in passing, merged questions:** Edexcel Physics AS Jun 2022 P1 printed Q14 as "*14"; the star marks an extended-response question.
  - The heading was not read, so Q14 ran into Q13. Q13's own parts still matched its total, so the merged card was **strict**, with 11 marks.
  - Fix: a star before the number is part of the heading, and it no longer moves the heading column.
  - New gate `another_questions_total`: a body that holds another question's printed total ("(Total for Question 14 = 6 marks)" in Q13) is never strict.

**Tests.** Each went red on the old code. The fixtures, now in `papers/used/`, are Edexcel Maths GCSE Jun 2022, Edexcel A Economics Jun 2018, AQA Chemistry Jun 2017, AQA Chemistry GCSE Jun 2022, WJEC Further Jun 2024, Edexcel S1 Nov 2003 and Edexcel C4 Jan 2011, plus the AQA Biology GCSE Jun 2022 and Edexcel Physics Jun 2022 fixtures. The holdouts are Edexcel Maths GCSE Jun 2018 and AQA Chemistry Jun 2020.
- `a_page_number_printed_below_the_header_zone_is_page_furniture`
- `a_decimal_point_printed_raised_stays_in_its_number`
- `a_body_closed_by_its_printed_total_ends_there`
- `a_command_closed_by_its_printed_total_is_ended`
- `printed_instructions_and_section_totals_are_page_furniture`: the handoff's lines, plus five lookalikes that stay question text.
- `section_totals_and_typesetter_codes_leave_the_question`
- `a_closing_end_and_a_question_label_leave_the_question`
- `options_beside_tick_boxes_fix_the_end_of_their_question`
- `a_tick_list_with_an_unboxed_line_after_it_stays_as_printed`
- `an_answer_label_needs_answer_space_under_it_and_no_list_around_it`
- `a_label_over_answer_space_is_part_of_that_space`
- `a_heading_starred_for_extended_response_opens_its_question`
- `a_body_holding_another_questions_total_is_never_strict`

**The correction cycle (c8 → c8b).** The code review found:
- Run c8 rewrote tick-box options as `[MCQ:A]`–`[MCQ:D]`. The MCQ structure gate then refused every list that was not exactly four options of a single-part question, so those cards were flagged. The options now stay as printed and only fix the body's end.
- A label over answer space could be one word of a column of options or of a table, so the rule now needs ruled lines or empty space under the label, and nothing around it.
- The command verbs were kept in two lists, and the navigation patterns were matched twice: each is now one list.

**Numbers.**
- **cargo test:** c8 358 passed; c8b 360 passed, 0 failed.
- **Calibration c8b:** 59/59 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens. Triage-fixture strict cards 424 (c8) → 434 (c8b). c7b's two ID mismatches (edexcel '19 outlined, Edexcel Physics Jun 2022 P1, whose Q14 was merged into Q13) are gone. The one row still not matched, old Edexcel GCSE Jun 2016 P1F (Q9 and Q24 missing), is cluster 9's fixture, registered before this run.
- **Triage unused-c8b**, on the 131 papers in both runs (compared with c7b):
  - `no_terminal_ending` cards 79 → 20; flagged cards 357 → 292;
  - PASS 18 → 24 (AQA Chemistry GCSE Jun 2024, Eduqas Computer Science Jun 2023, Edexcel A-level Jun 2018 and Jun 2022 Stats, WJEC Further Unit 2 Jun 2019, Edexcel GCSE Jun 2020);
  - printed total matched 102 → 106; papers with marks under the printed total 10 → 6;
  - FLAGGED → FAIL on two papers, neither a lost card:
    - *WJEC Physics Unit 5 Jun 2024* prints no question numbers: it is one practical task, parts (a)–(e). c7b had read its page numbers 2–6 as question numbers and split the task into five cards, two of them strict. Since c8 they are page numbers, so the paper has no question headings and is reported as giving no cards. Papers without question numbers are not handled (see "What is left").
    - *AQA Biology GCSE Jun 2019*: its run hit the harness's time limit (`spawnSync cargo ETIMEDOUT` after 40 minutes, while another session was compiling). Its 9 cards and their flags are the same as c7b's.
- **Blinded audit c8b:** 17 MAJOR of 46 (c7b: 19 of 48). Cards from passing papers: 2 MAJOR of 14 (c7b: 1). Both are from AQA Chemistry GCSE Jun 2024, which passes for the first time:
  - Q1 and Q4 lost the tick-box options printed as bare numbers ("2 / 6 / 14 / 20", "1 / 2 / 3 / 4"): the sanitizer deleted every line holding only a number as page-number debris.
  - Q1 printed C₆H₁₄ as "C₆H14", C₁₂H₂₆ as "C₁2H₂6" and CₙH₂ₙ₋₂ as "CₙH₂n−2": only the first character of a Word subscript was read as one.
  
  Neither defect is new in cluster 8; both are fixed with cluster 9, where the paper is a fixture.

## Cluster 9: marks

Each under-total pattern was diagnosed on its fixture by comparing, question by question, the allocations the PDF prints with those in the layout body. The fixtures are now in `papers/used/`: Edexcel Physics AS Jun 2017 P2, old Edexcel GCSE Jun 2016 1F, edexcel '17, OCR A Physics Jun 2019, OCR A Chemistry Jun 2022 and AQA Economics Jun 2021, plus cluster 8's Edexcel GCSE Jun 2022 and Edexcel A Economics Jun 2018 and cluster 6's CIE Nov 2016. AQA Chemistry GCSE Jun 2024 is the fixture for the two defects cluster 8's audit found.

**Root causes and fixes.**
- **Edexcel Physics 74/80 and edexcel '17 84/90.** A starred extended-response question ran into the one before it, already fixed by cluster 8's "*14" rule: both papers now match their printed totals, pinned by a test on each.
- **Old Edexcel GCSE 92/100.** The star of "*9" and "*24" is set in the text weight before a bold number, so the heading did not read as bold and the map skipped it: two questions lost. A line opening with "*" and a digit now has the number's weight.
- **OCR A Physics 89/100.** Page 9 carries only the notice "Question 16 begins on page 10". It was read as Q16's heading, so the real "16 (a) …" on page 10 looked like a part of the running question, and **all of Q16 (11 marks) was lost**. The audit sampled that card as an empty placeholder. The notice is now navigation furniture.
- **OCR A Chemistry 98/100.** Page 23 opens "Additional answer space if required." above Q20(b). The map skips a page starting with that notice as a spare page, so Q20(b)(i)–(ii) [1]+[1] were lost. A page whose lines after the notice open a part ("(b) …") goes on with its question; OCR's real spare pages at the end have no part labels and are still dropped. The notice line itself leaves the body.
- **Edexcel GCSE 78/80.** Q16's "(Total for Question 16 is 2 marks)" is printed just under a centimetre grid, and lines beside graph paper are taken as its scales and titles. An allocation, a part label or a question's total printed beside a grid is now question text.
- **CIE GCSE 102/104.** Q1(b)(ii)'s answer line "……… ⩽ x < ……… [2]" lost its allocation: the rescue rejected any LaTeX command, and `\leqslant` is one. Cluster 1's prompt vocabulary already lists the relation symbols, so their LaTeX spellings now count the same.
- **A Greek letter naming a quantity** ("σ = ……… Pa [2]", OCR A Physics Jun 2019 Q16(c)). It is a label, and the rescue now reads a Greek letter, plain or subscripted, as a word. It is read back through the same table the engine writes Greek letters with, so every letter the engine writes reads.
- **marks-tag-overcount, Edexcel A Economics Q6 (60 marks, tags 160).** The paper prints Q6(a)–(g) twice: as a list after its extracts, then each part above its answer space, word for word. From where the first part's line recurs, when the reprint adds no part of its own, a body keeps no line twice (figures excepted). The answer form's "Chosen question number:" box is furniture.
  - Q6 also offers "EITHER (f) OR (g)". Tags inside such a choice count once (the largest alternative), both in the card's own mark check (`sum_inline_marks`) and in the triage's tag check. The choice ends at the next part of the alternatives' own kind.
- **marks-total-over, choose-one papers** (AQA Economics: "In Section A, answer EITHER Context 1 OR Context 2. In Section B, answer ONE essay."). The question map now records the alternatives (`choice_groups`) when the paper prints a choice instruction. A bold "EITHER" opens a choice, each bold "OR" its next alternative, and a section heading closes it. The import report and certification carry them (`choiceGroups`). The triage compares the printed total with one alternative of each choice, but only when the paper's own text prints a choice instruction; alternatives carrying different marks fail the paper. AQA Economics' 200 card marks are 80 answered, its printed total. No card's marks change. Where no instruction is printed, nothing is recorded. The last alternative runs to the next section heading or the paper's end, so a compulsory question after it with no heading between would join it; the triage would then fail the paper for unequal alternatives.

**Found by cluster 8's audit** (AQA Chemistry GCSE Jun 2024, now a fixture):
- **Tick-box options printed as numbers were deleted** (Q1 "Tick (✓) one box." over "2 / 6 / 14 / 20", Q4 over "1 / 2 / 3 / 4"). The cards were strict and their layout bodies held the options. The sanitizer, which runs on every card before it is saved, then dropped every line holding only a one- or two-digit number as "page-number debris". Page numbers never reach a card now: the layout engine drops them by position, the text-layer carve by its furniture rules, and the extraction cache stores cards already sanitized. So the rule is removed, not narrowed.
- **Word subscripts of several characters** ("C₆H₁₄" read as "C₆H14", "C₁₂H₂₆" as "C₁2H₂6", "CₙH₂ₙ₋₂" as "CₙH₂n−2"). Word sets them at 7 pt against 11 pt, only 0.6 pt below the line. Such a character counted as a subscript only if its ink started within 0.12 em of a full-size letter, and the rule looked for a letter, never for the subscript before it. A "1" inks well inside its advance, so "₁₄" after H failed at the "1", and every later character failed for want of a letter. Now:
  - the gap may be measured on the ink or on the advance;
  - a reduced character set tight after a subscript character, at the same size and depth, continues that subscript.

**Tests.** Each went red on the old code:
- `a_notice_where_a_question_begins_opens_no_question` (OCR A Physics Jun 2019)
- `a_star_set_in_text_weight_leaves_its_heading_bold` (Edexcel GCSE Jun 2016)
- `a_page_opening_with_extra_answer_space_can_continue_its_question` (OCR A Chemistry Jun 2022)
- `a_total_printed_under_graph_paper_is_the_questions` (Edexcel GCSE Jun 2022)
- `an_inequality_answer_line_keeps_its_allocation` (CIE Nov 2016)
- `a_question_printed_twice_is_kept_once` (Edexcel A Economics Jun 2018)
- `a_choose_one_paper_records_its_alternatives` (AQA Economics Jun 2021)
- `parts_printed_as_alternatives_count_once`
- `tick_box_options_printed_as_numbers_survive_the_import` (AQA Chemistry GCSE Jun 2024, through the whole import, as the card is saved)
- `word_subscripts_of_several_characters_stay_one_subscript` (the same paper)

Added with the review's corrections (the first three went red on the uncorrected code; the last two pin the fixes on their fixtures):
- `parts_printed_as_alternatives_count_once`: a part after the alternatives, and sub-parts inside one;
- `a_part_line_printed_again_drops_lines_only_from_a_reprint`;
- `every_greek_letter_the_engine_writes_names_a_quantity_on_an_answer_line`;
- `starred_questions_keep_the_papers_printed_total` (Edexcel Physics AS Jun 2017 P2: 17 questions, 80 marks; edexcel '17: 20 questions, 90 marks);
- `a_question_with_alternative_parts_keeps_its_printed_total` (Edexcel A Economics Jun 2018 Q6 through the whole import: 60 marks, tags 60);
- triage script tests for a part after the alternatives, unequal alternatives (a FAIL), and alternatives the paper does not print.

**Review corrections.** The code review found:
- a choice ran to the card's end, so a part printed after it was counted inside the last alternative;
- the reprint rule dropped any later line equal to an earlier one, even where the second printing was not a reprint;
- subscripted Greek names ("\lambda_1") and six Greek letters the engine writes were not read back;
- two answer-line test cases (`KE_{\max}`, `\lambda`) came from holdout cards, and are removed with the `\max` / `\min` reading they motivated;
- the triage trusted the import's choice record without the paper's own text, and compared unequal alternatives with the first;
- the extraction cache key (`EXTRACTION_CACHE_VERSION`) was never raised in round 2, so re-importing a cached paper returned its old cards. It is now 5.

Each is corrected. Smaller changes: one part-label pattern, one notice for extra answer space, a `ChoiceGroup` type, and a test helper.

**Found in verification** (run c9, comparing every calibration card with c8b). Run c9 was stopped before its triage finished and run again as c9c with these two fixes.
- **Page numbers in OCR A cards.** Four OCR A cards gained a number after their last allocation, three of them strict: Chemistry Jun 2022 Q21 "25" and Q4 "4", Chemistry Jun 2024 Q3 "10", Physics Jun 2019 Q18 "18". These are page numbers. OCR A sets each page's number centred in the header zone, 9 pt above the first line, and that line's exponent ("cm³") rises to 0.8 em of it. The header rule wants 0.9 em clear, so these numbers had stayed in the body; the sanitizer's bare-number rule had been hiding them. So "page numbers never reach a card" was not yet true. The page's own number (cluster 8's rule) now needs only half a line clear of the text. An exponent or a limit set to a line still touches it. Tests:
  - `a_page_number_set_close_above_the_first_line_is_page_furniture` (red, then green);
  - `a_page_number_needs_half_a_line_clear_of_the_text`: 9 pt clear it is the page's number, touching the line it is text.
  - The rule still needs the number to be the page's own, centred, in the top eighth and with nothing above it. A table value equal to its page's number, alone and centred at the head of that page, would now be taken for it.
- **Leader dots read as a subscript** (Edexcel A Biology Jun 2021 Q7 and Q8, `\text{Answer}_{……}`). The answer line's dots are 6 pt full stops on the baseline, set tight after the word, so the first dot was already a subscript in c8b. The continuation rule then carried the subscript through every dot. A subscript now never opens with a full stop, and a run of stops (or an ellipsis) never continues one. A lone stop inside a subscript stays its decimal point. Tests (each red, then green):
  - `leader_dots_set_small_after_a_word_are_no_subscript`;
  - `a_decimal_point_inside_a_word_subscript_stays_in_it`: "t₀.₅" as `\mathrm{t}_{0.5}`, where the first form of this fix gave `\mathrm{t}_0.5`.
- **Every other number line a calibration card gained is printed on the paper.** For example: the pH values 1 and 7 that AQA Chemistry GCSE Jun 2022 Q3(d) asks to be matched to colours; a table of item counts and the fraction 12/25 split by OCR in the scanned Delphis S1 paper; chart and axis labels; and a column vector's entries. All of these had been deleted. Axis scales of drawn grids now show as text lines (old Edexcel GCSE Q22, flagged), as chart labels already did.
- the symbol cases in `answer_space_gives_its_allocation_only_beside_units_and_prompts` and `a_dotted_answer_line_under_a_short_label_is_answer_space`
- script tests in `scripts/tests/triage-invariants.test.mjs`: like-with-like totals on the AQA fixture, uneven alternatives, and EITHER/OR tags.

**Numbers.** Run c9c holds this cluster with every correction above, on top of the seam session's refactor. That refactor changes no card: 855 calibration cards and 1771 triage cards are identical to c8b (run `unused-seam`).
- **cargo test:** 366 passed, 0 failed.
- **Calibration c9c:** 64/64 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens, and every row matches its expected IDs (old Edexcel GCSE Jun 2016 1F gains Q9 and Q24).
  - On the 37 fixture rows in both runs, strict cards 434 → 443: OCR A Physics Jun 2019 20 → 22, old Edexcel GCSE 17 → 21, Edexcel GCSE Jun 2022, OCR A Chemistry Jun 2022 and Edexcel A Biology Jun 2021 one each.
  - 23 calibration cards changed, each checked against its page: the fixes above, plus number lines that had been deleted.
  - The five rows added for clusters 9 and 10 all match their IDs; AQA Chemistry GCSE Jun 2024 has 10 of 10 strict.
- **Triage unused-c9c**, on the 126 papers still in `papers/unused/` (compared with `unused-seam`, whose cards are c8b's):
  - PASS 23 → 26: Edexcel A Economics Jun 2021 and Jun 2024 (Q6 printed twice and its EITHER/OR), Edexcel A Biology Jun 2024, OCR A Physics Jun 2025;
  - printed total matched 101 → 106;
  - papers with marks under the total 6 → 3; tags over the card's marks 5 → 3; marks over the total 6 → 4 (AQA Economics Jun 2024 and OCR Economics Nov 2020 now compare one alternative);
  - OCR A Physics Nov 2021 reaches 70 of 70 (its "σ = …" and "ε = …" lines keep their allocations);
  - flagged cards 278 → 268; `no_terminal_ending` 23 → 18, `leftover_answer_line` 49 → 46, `marks_checksum_mismatch` 5 → 2.
  - 47 cards changed. One paper went the other way: **physics '20 PASS → FLAGGED.** Its Q10 options print "c²ᵣₘₛ". The superscript 2 is laid out on a line of its own, which the sanitizer used to delete. The card was strict with "c_r ms" and no square, and it now shows the stray "2" and is flagged. The subscript itself now reads "c_{rms}". mp1_t Q10 shows the same defect, a displaced superscript ("x²" read as "x" with a lone "2"), and is still strict. These are holdouts and were not debugged.
  - Number lines the cards gained, on the holdouts: almost all are printed content (axis scales, chart values, table entries, atom labels, an extract's line numbers). Two flagged cards gained what may be a page number: OCR B Physics Jun 2024 Q2's last line "6", and a "3" by WJEC Physics Jun 2017's paper code. Not debugged: holdouts.
- **Blinded audit c9c:** 17 MAJOR of 46 (c8b: 17 of 46). Cards from passing papers: 1 MAJOR of 14 (c8b: 2, both fixed here). The statuses changed, so the seeded sample shares only 3 cards with c8b's.
  - The passing-paper MAJOR, Edexcel A Economics Jun 2024 Q1 (a chart cropped without its axis labels), is the same card as in c8b. The paper passes now because its Q6 is counted right.
  - Two sampled cards changed in this cluster, both flagged, and their MAJOR issues predate it. Edexcel Physics GCSE Jun 2024 Q7 has missing figures and gained its graph's axis numbers. WJEC Physics Jun 2017 Q2 is a raw page dump and gained a "3" by the paper code.
  - The other MAJORs are unidentified glyphs (cluster 10), a scanned solutions pack, missing figures and one merged question.

## Cluster 10: symbol fonts

**Census** (`e2e_import --dump-layout` on the 48 holdout papers with `�`, counted by font family; used only to pick fixtures). The families covering the most papers:

| family | papers | glyphs |
|---|---|---|
| Euclid Math Two | 9 | 47 |
| MathMagic MMRelation | 9 | 26 |
| VectorOutline (symbols drawn as curves) | 8 | 31 |
| Monotype SymbolMT | 6 | 10 |
| Times New Roman PS | 6 | 64 |
| MathMagic MMGreekItalic | 5 | 63 |

**Codes established**, each from the font program itself on a fixture: glyph names, the glyph's rendered outline (`glyphshots.py`), or the installed font's own cmap, with the advance the PDF declares.
- **Euclid Math Two as a TrueType subset** (Edexcel C4 Jan 2006; Identity-H, no names, no cmap; PDFium reports the glyph id). Glyph 45 renders "⩽" ("0 ⩽ t ⩽ 2π") and glyph 46 "⩾" ("t ⩾ 0"), both with the 778 advance in the glyph program. They are accepted only at that width, as for Times New Roman (`original_entry`).
- **Euclid Math Two as CFF** (Edexcel FP2 Jun 2014). The subset names the glyph at code 2 `lessthanorequalangled` (its built-in code 0x84, which round 1 had as the private code 0xF084, ⩽). The name now reads as ⩽ wherever it occurs. Its "greater than" twin was not seen on a fixture and stays `�`.
- **Monotype SymbolMT as a TrueType subset** (FP2 Jun 2014). The installed `symbol.ttf` (5.01, 192 glyphs) orders its glyphs by the Symbol encoding in its own cmap: ids 3–97 are codes 0x20–0x7E and ids 98–191 codes 0xA1–0xFE. Glyphs 122, 123 and 151 are 0xB9 "≠", 0xBA "≡" and 0xD6 "√", which the renders show ("z ≠ i", "sin 5θ ≡ 16 sin⁵θ", "a√2 + b"; the last is the card the cluster 7 audit marked MAJOR for "a�2 + b"). They are accepted only at the Symbol advance.
  - *That embedded subsets keep this order:* the fixtures embed 34 SymbolMT TrueType programs. 33 keep all 192 glyphs, and 161 of the 163 glyphs they draw have exactly the installed font's outline at the same id. The other two are glyph 0 (`.notdef`, never read) and a 2-glyph subset that renumbered its glyphs (naikermaths M16), whose glyph 1 lies outside the ids read this way.
  - *Limitation:* a renumbered subset with more glyphs would not keep the order, and the advance check cannot tell symbols of equal width apart (≠ ≡ ≈ ± × ÷ ≤ ≥ √ are all 549). No fixture has one.
  - The glyph-name route for Symbol (CFF fonts naming glyphs "gNNN") now uses the same order. It had also tried the code one below (a hedge with no evidence), which is gone.
- **Times New Roman converted to CFF** (Edexcel S1 Jun 2012) names its glyphs by the original TrueType ids ("g153", "g32"). These now resolve through round 1's Times New Roman glyph order, with the width check: g153 is "∑" (713), g32 "=" (564), g24 "5". Only Times New Roman is read this way, the one family a fixture showed.
- **MathMagic** (OCR Further Nov 2021), from the rendered glyphs:
  - MMRelation "H" is ⩾ and "/" is ≡;
  - MMGreekItalic "a b c i m r" are α β γ θ λ π (its own order, not the Symbol font's).
- **Not established:**
  - *VectorOutline* glyphs are symbols converted to curves, with no font program to read. Telling them apart would mean matching shapes, which this cluster does not do, so they stay `�` and flagged.
  - *Smaller families* (Advent variants, MathExtn, NewMathExtn, CIDFont, …) each cover one or two papers, and no fixture has been taken for them.

**Tests.**
- `symbol_fonts_read_as_the_symbols_they_draw`, round 1's test per family, now also runs on the fixtures OCR Further Nov 2021, Edexcel C4 Jan 2006, FP2 Jun 2014 and S1 Jun 2012 (now in `papers/used/`). Every glyph of each paper is identified, and each symbol reads as printed in its question. It went red on the old code.
- Round 1's negative tests now cover the new tables: an MMRelation and an MMGreekItalic code not established, Euclid Math Two's glyph 47 and a wrong advance, SymbolMT at a wrong advance and outside ids 3–191, a glyph name for a family no fixture showed named that way, and Euclid Math Two's "greaterthanorequalangled". All stay `�`.

The holdouts are Edexcel IGCSE Jan 2014 and Jun 2018, C4 Jun 2014, M2 Jan 2009, old Edexcel GCSE Mar 2013, Further Jun 2019, OCR Further Jun 2023 and Jun 2025, and OCR GCSE Nov 2021.

**Review corrections.** The code review found that:
- SymbolMT's arithmetic also read ids 0–2 (glyph 1 as "≅");
- the glyph-name route ran for every family with a known glyph order, though only Times New Roman's names were seen;
- the two Symbol routes used different arithmetic;
- the tests sat in a separate function that checked the paper's text as a whole.

Each is corrected, starting from a failing test.

**Found in verification** (run c10, reading each calibration card it changed against its page). Run c10 was followed by c10b with this fix.
- **Edexcel S1 Jun 2012 Q2 turned strict with numbers missing.** The page prints "Sxx = 5606.25 … Syy = 4244"; the card read "S_xx = 5606. 5 … S_yy =".
  - The paper's Times New Roman subset numbers its glyphs in order of use, so "2" and "4" are codes 9 and 10. The text layer reports them as a tab and a line feed.
  - The layout engine dropped every line feed and turned every tab into a space, so the 4s vanished and the 2 became a space.
  - In c9c the card's other unidentified glyphs had kept it flagged. Once cluster 10 identified those, nothing showed the loss.
  - A tab, line feed or carriage return with a glyph's height is now kept as a glyph with its code. The font's own glyph names then give "2" and "4" with their widths, as for its other codes.
  - Whitespace has no height: in the fixtures a tab's box is about 1% of the font size, and a full stop's about 10%. So the line is drawn at 3% of the size. The first form of this fix used 30%, which would still have dropped a stop, a hyphen or an equals sign at these codes.
  - Test: `glyphs_set_at_the_tab_and_line_feed_codes_are_read`, red then green.
  - Census of whitespace codes that draw ink (used only to pick fixtures):
    - fixtures: S1 Jun 2012 (5 glyphs at the tab and line-feed codes) and the legacy C3/C4 mark scheme (1);
    - edexcel '18 and January 2025 QP report 10 more at the text layer as spaces, none of which the layout engine shows as a space;
    - holdouts: six papers have some.

**Numbers** (run c10b, with every correction above).
- **cargo test:** 367 passed, 0 failed.
- **Calibration c10b:** 64/64 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens, and every row matches its expected IDs.
  - Strict cards on the fixture rows 473 → 488.
  - The four fixtures: OCR Further Nov 2021 5 → 11 of 11, C4 Jan 2006 6 → 8 of 8, FP2 Jun 2014 5 → 8 of 8, S1 Jun 2012 4 → 6 of 7.
  - Each of the 15 changed cards replaces `�` with the printed symbol, plus S1 Jun 2012's digits.
- **Triage unused-c10b**, on the 126 papers (compared with c9c):
  - PASS 26 → 31: M2 Jan 2009, OCR Further Jun 2025, OCR MEI Further Jun 2024, OCR MEI Nov 2021 and Edexcel IGCSE Jan 2014;
  - FAIL 51 → 44;
  - papers with an unidentified glyph 44 → 37, glyph findings 113 → 87;
  - cards flagged for an unidentified glyph 139 → 106, flagged cards 268 → 243.
  - 30 cards changed. Each replaced `�` with a symbol that reads as the question requires: ⩽ and ⩾ in ranges, ≡ in congruences, θ, π, α and β, ∠ABC, ∩ and ∪, and modulus bars.
- **Blinded audit c10b (seeded sample):** 13 MAJOR of 46 (c9c: 17). Cards from passing papers: 0 MAJOR of 14 (c9c: 1). No MAJOR concerns a symbol this cluster reads. The wrong-symbol MAJORs are glyphs still unidentified, all flagged.
- **Targeted audit:** every card this cluster changed that is strict afterwards, against its pages: 25 holdout cards and 15 fixture cards. Every symbol the cluster reads was correct, but six of these cards are MAJOR for other reasons. Their unidentified glyphs had kept them flagged; once those were read, nothing else stopped them.
  - *Fractions from MathMagic papers garbled* (holdouts, 3 cards): OCR Further Jun 2023 Q7 "cos θ = 4/5" as `=_5^{4}`; OCR Further Jun 2025 Q7 "(1/2)π" with the letters of "with" inside it; OCR MEI Further Jun 2022 Q7 "1/z" split over three lines.
  - *The OCR logo and "Copyright Information" heading* from the back page, embedded as a figure of the paper's last question (holdouts, 2 cards: OCR MEI Further Jun 2019 Q5 and Jun 2022 Q8).
  - *A coordinate grid cropped to the shape*, without its axes (fixture, old Edexcel GCSE Jun 2016 Q22).
  - 1 MAJOR in 15 fixture cards and 5 in 25 holdout cards. These are fraction reconstruction and figure detection, outside this cluster. They were not debugged, since five are holdouts and no gate is added on holdout evidence, and they are listed in "What is left".

## Cluster 11: local OCR on macOS and Linux

`ocr.rs` now has three backends behind the same `available()` and `recognize()`:
- **Windows:** unchanged (`Windows.Media.Ocr`).
- **macOS:** Apple's Vision framework, `VNRecognizeTextRequest` at the accurate level. It is called through `objc2` 0.6.4 and `objc2-foundation` 0.3.2 and links the `Vision` framework.
  - Both crates, and `objc2-core-foundation` behind `NSRect`, were already in `Cargo.lock` through Tauri. MergeMark now lists the first two as macOS-only dependencies. `objc2-foundation`'s default features (every Foundation class) are off; MergeMark asks only for std, NSArray, NSData, NSDictionary, NSEnumerator, NSGeometry, NSObject, NSRange, NSString and objc2-core-foundation. No crate was added; the lock file only lists the two under MergeMark.
  - English is requested as en-GB and en-US, filtered through the languages Vision itself reports, since Vision lists only en-US and an unsupported language would fail the request.
  - Each page runs in its own autorelease pool.
  - Each line is a Vision observation, and each word's box is the one Vision gives for that word's range, converted from Vision's normalised, bottom-left coordinates.
- **Tesseract** wherever the system has no engine (Linux): `tesseract <png> stdout --psm 1 tsv` on a temporary copy of the page, a new file the import creates (never one already there) and removes. Words (TSV level 5) are grouped by block, paragraph and line. A machine without `tesseract` on the PATH has no engine, so a scan is reported as not transcribed.

Unchanged: `pdf_render.rs` and `pipeline.rs` still call `ocr::available()`, OCR text is always flagged and never strict, and a scan with no engine is never sent anywhere.

**Tests and checks.**
- `tesseract_tsv_words_group_into_their_lines`: TSV parsing.
- `tesseract_reads_a_scanned_page_when_installed`: the scanned fixture Edexcel M3 Jun 2004 must read "flywheel". It runs only when `tesseract` is installed. Tesseract is not installed on this machine yet (the WSL install needs your password), so the test skipped in every run: **the Tesseract path is untested at run time.**
- The Vision backend compiles for `aarch64-apple-darwin` (target added with your approval), checked in a standalone crate with the same locked `objc2` crates and features. The whole app cannot be checked for macOS here: the build script of `objc2-exception-helper` (a Tauri dependency) compiles Objective-C and needs Apple's toolchain. A compile check does not check Objective-C message types, which objc2 checks at run time, so the macOS backend is compile-checked but untested at run time.
- The code review's corrections:
  - the feature list (the earlier comment claimed default features were five classes; they are all of Foundation);
  - the language filter and the autorelease pool;
  - the temporary file;
  - the live test, which now fails if the page cannot be rendered instead of passing silently.
- `README.md` describes the three engines.

**Numbers** (run c11, the final state of round 2).
- **cargo test:** 369 passed, 0 failed (the two OCR tests added; the live one skipped, see above).
- **Calibration c11:** 64/64 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens, every row matching its IDs. No card differs from c10b, which is expected: Windows keeps its engine.
- **Triage unused-c11:** every card identical to c10b on the 126 papers.
- **The late fixes' review.** The three fixes found in verification (OCR A page numbers, leader dots, glyphs at the tab and line-feed codes) were reviewed after the clusters' reviews. That review's corrections are described in clusters 9 and 10, together with the audit pack's page reading. Run c11b holds them:
  - cargo test 371 passed, 0 failed;
  - calibration 64/64 OK, historical 243/244, test papers 69/69, zero attempts;
  - no card differs from c11, in calibration or in triage. The corrections concern cases the corpus does not print, which their tests cover.

## Round 3: strict cards that were wrong

Round 3 takes the strict cards the targeted audit after cluster 10 found wrong (cluster 10, "Targeted audit"): garbled fractions (cluster 12), the back-page logo as a figure (cluster 13), and a grid cropped without its axes (cluster 14). The round started from the beta commit (`c142a7d`, branch `import-fixes-rounds-1-2`); triage runs compare with unused-c11b on the papers both runs hold.

## Cluster 12: fractions under a line of text

**Root cause.** `build_fractions` collects a numerator from a band 1.15 × the fraction's size above its bar, and a denominator from a band below it. When a fraction sits in a line of body text, the neighbouring line reaches into that band.
- OCR Further Jun 2023 Q7 prints "cos θ = 4/5" in 8.2 pt digits with "portion" on the line just above. The 12 pt letters "t" and "i" of "portion" tipped the fraction's size estimate (the median of everything within 14 pt of the bar) from 8.2 to 12, the band grew to 13.8 pt, and "ti" joined the numerator. `inside_word` then rejected the whole fraction, and the digits were left to the script pass: `\cos \theta =_5^{4}`. Q8's "sin θ = 3/5", on the same page with nothing above it, was read correctly.
- CIE P2 Jun 2017 Q7 sets dy/dx at body size with "constants" on the next line, 13.1 pt under the bar. The old estimate kept "constants" out of the denominator by 0.45 pt.

**Fix.** After a part is collected, it is split into baseline rows. A row that runs on into letters outside the part (a letter or digit of its size touches it on its baseline) is a word of the neighbouring line and is dropped, with every glyph level with it (that line's superscripts and subscripts). What remains is collected exactly as before, and the size estimate is unchanged.
- Where the old code rejected a fraction because its numerator touched a word, the word's row is now removed first, and the fraction is built from what is left.
- Two earlier forms were reverted, each after a regression found in triage: sizing the fraction from the parts nearest the bar (CIE P2 Jun 2017 Q7 took "a n t" of "constants", run c12), and keeping only glyphs that overlap the part nearest the bar (`a^{-1/3}`, `a_n` and `n_g` lost their scripts, run c12b). CIE P2 Jun 2017 became the second fixture for the first of these.
- `EXTRACTION_CACHE_VERSION` 5 → 6.

**Code review.** It found that the row test repeated `inside_word`'s, that rows were checked against letters outside the row rather than the whole part, and that a dropped line left its superscripts in the part (a "3x²" line above a 4/5 gave `\frac{42}{5}`). The row test and `inside_word` now share `same_line` and `touches_word`, neighbours are looked for outside the whole part, and a dropped line takes its raised and lowered glyphs with it.

**Tests.**
- `a_small_fraction_under_a_line_of_text_is_still_a_fraction`: OCR Further Jun 2023 Q7 reads `\cos \theta = \frac{4}{5}` with "portion" intact, Q8 is unchanged, and CIE P2 Jun 2017 Q7 reads `\frac{\mathrm{d}y}{\mathrm{d}x}` with "constants to be found." intact. Red on the old code.
- `a_dropped_line_takes_its_raised_glyphs_with_it`: the review's case, on a synthetic page with OCR Further Jun 2023's geometry. Red (`\frac{42}{5}`), then green.

**Fixtures:** OCR Further Jun 2023 (Q1–Q8) and CIE P2 Jun 2017 (Q1–Q8). Holdouts: OCR Further Jun 2025, OCR MEI Further Jun 2022. Cluster 13's fixture (OCR MEI Further Jun 2019) was moved during this cluster, so runs c12b and c12d triage 123 papers.

**Numbers** (run c12d):
- **cargo test:** 375 passed, 0 failed.
- **Calibration c12d:** 67/67 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens. One card changed: Edexcel C4 Jan 2006 Q2's limit `\bar{4}\pi` now reads `\frac{\pi}{4}`. The fixtures: OCR Further Jun 2023 7 of 8 strict, CIE P2 Jun 2017 5 of 8.
- **Triage unused-c12d** (123 papers, compared with c11b): no paper changes status (PASS 31, FAIL 42, FLAGGED 43, REVIEW 7), and flagged cards stay at 238. Eight cards changed:
  - five fractions now read as printed: OCR Further Jun 2025 Q7 "½π" and Q2 "⅓Ah" (with "relative" whole again), OCR MEI Further Jun 2022 Q7 "1/z", CIE S1 Jun 2019 Q2 "is ¼", CIE Nov 2023 Q2 "¼π" (flagged for its modulus bars);
  - Eduqas CS Jun 2023 Q7 no longer reads an underlined key as a fraction over the next line, but loses the underline that marks it as the primary key;
  - WJEC Physics Jun 2022 U3 Q2 has "the product of the pressure" whole again, but its "⅓Nm c̄²" now reads `\frac{1}{3}Nm^{\bar{2}}c` (before: `\frac{of}{c^{2}}`);
  - Edexcel M2 Jan 2009 Q2 builds 11/25 but hangs it on "is" as an exponent (before: `\text{is}_{25}^{11}`).
- **Targeted audit** of every changed strict card, against its pages (10 cards): CLEAN for both fixtures' Q7 and OCR Further Jun 2025 Q2 and Q7. MAJOR for WJEC Physics Jun 2022 Q2 (the bar of c̄² on the 2), Eduqas CS Jun 2023 Q7 (the lost key underline, low confidence) and C4 Jan 2006 Q2 (its table is flattened, unchanged by this cluster). MINOR for M2 Jan 2009 Q2, CIE S1 Jun 2019 Q2 (the word "box" is missing, as in c11b) and OCR MEI Further Jun 2022 Q7 (lost bold). The three MAJOR cards were MAJOR before the change too.
- **Blinded audit c12d (seeded sample of 46):** 16 MAJOR. Cards from passing papers: 1 MAJOR of 14 (Edexcel-A Economics Jun 2021 Q8 carries the answer booklet's "Indicate which question you are answering…" after its total). The sample holds one card this cluster changed (CIE Nov 2023 Q2, flagged); no MAJOR comes from a change of this cluster.

## Cluster 14: a drawing on graph paper

**Root cause.** Old Edexcel GCSE Jun 2016 F Q22 draws shape P on a coordinate grid (x −8 to 8, y −9 to 9), once for each part. The figure was cropped to P alone, so "Reflect shape P in the line x = −1" could not be answered, and the axis numbers fell into the card as lines of text.
- `figure_regions` seeds a region from a drawing with oblique strokes (P), then grows it with axis-aligned strokes that reach into it. It skips any path wider or taller than 0.6 of the page, a guard against the page's border box.
- On this paper the whole grid is one compound path: 453 × 510 pt, 33 sub-paths (its frame and its lines). The guard skipped it, and the arrow-tipped axes, 57 pt and more from P, never touched the region.

**Fix.** `is_graph_paper` recognises one stroked, unfilled path drawn only in axis-aligned segments, with at least four lines each way, each set on a lattice of square cells (every gap a whole multiple of the smallest, the two pitches within 20%). Lines may be missing from the lattice where they are drawn on their own: on this paper the axes are separate paths, so the grid path skips x = 0 and y = 0.
- A region whose centre lies on such a sheet takes the sheet's whole extent. The existing growth then adds the arrow-tipped axes, and the glyphs inside (axis numbers, x, y, O) become figure furniture, out of the card text.
- **Code review:** a larger sheet grown with its axes could reach the filter that drops a region of 0.55 of the page or more (meant for a page crossed through as not for answers), and lose its figure silently. A region holding a graph-paper sheet is now exempt from it. The lattice reuses `levels()`.

**Tests.**
- `a_shape_drawn_on_graph_paper_is_cropped_with_the_grid_and_its_axes`: on pages 28 and 29 a figure holds the whole grid, and Q22's body keeps "(a) Reflect shape P in the line x = −1" with no axis number left in it. Red on the old code (the figure was 57 pt wide).
- `a_shape_on_graph_paper_most_of_a_page_keeps_its_figure`: the review's case, a synthetic 480 × 660 pt sheet. Red (no figure), then green.

**Fixture:** old Edexcel GCSE Jun 2016 F (already a fixture). Holdout: old Edexcel GCSE Mar 2013 P1 H.

**Numbers** (run c14, compared with c12d):
- **cargo test:** 377 passed, 0 failed.
- **Calibration c14:** 67/67 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens. One card changed: Jun 2016 Q22, both grids whole and the 44 lines of axis numbers gone from its text.
- **Triage unused-c14** (123 papers): no paper changes status, flagged cards unchanged. Four cards changed: Mar 2013 Q21 and Q22 (the holdout's grid now cropped with its axes, its numbers out of the text), Edexcel IGCSE Jun 2018 Q3 (its grid, never cropped before, is now the card's figure) and CIE GCSE Jun 2007 Q7 (its grid now takes in the line's label l and the margin word "Examiner's", which shared a stray text line).
- **Targeted audit** of the five changed cards: no MAJOR. CLEAN for Mar 2013 Q21 and Q22 and IGCSE Jun 2018 Q3; MINOR for CIE Jun 2007 Q7 (the margin's "For Examiner's Use" as two stray words, as before) and Jun 2016 Q22 ("P 90°" set as one maths span).
- **Blinded audit c14:** the same seeded sample as c12d, as the paper set is the same. 17 MAJOR (c12d: 16); cards from passing papers 1 MAJOR of 14. The six verdicts that differ from c12d are all on cards this cluster did not change (auditor variance); the sample holds none of its changed cards.

## Cluster 13: the end of the last question

**Root cause.** OCR MEI Further Jun 2019 prints its last question, Q5, on page 8, then "END OF QUESTION PAPER", then the OCR logo over its copyright notice. The figure detector found the logo, and it was embedded as Q5's figure.
- `build_layout_map` closes a question's figure window on its last page (`end_y`, used by `question_figure_window`) only at the next question's heading on that page. The last question has no next heading, so its window ran to the foot of its last page.
- The question's text already stopped at the end marker (`stop_at`); only its figures did not.

**Fix.** A question with no next heading ends where the questions end: at the paper's end marker ("END OF QUESTION PAPER", "TOTAL FOR PAPER = … MARKS", …) or where an answer booklet's numbering restarts, when that line is on its last page.
- **Code review:** no defect. The comment now cites the paper and both ways the questions end. Reading `end_y_frac` through the pipeline, the reviewer found that no layout question's text is sliced by it.

**Test.** `the_back_page_logo_is_no_figure_of_the_last_question` imports the fixture: Q5 ends at its "[8 marks]" with no figure, and Q2 keeps its network (Fig. 2.1). Red on the old code.

**Fixture:** OCR MEI Further Jun 2019 (Q1–Q5). Holdout: OCR MEI Further Jun 2022.

**Numbers** (run c13, compared with c14):
- **cargo test:** 378 passed, 0 failed.
- **Calibration c13:** 67/67 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens. One card changed: the fixture's Q5 no longer holds the logo (4 of the fixture's 5 cards strict).
- **Triage unused-c13** (123 papers): no paper changes status. Five cards changed:
  - four lost the back page's logo: OCR MEI Further Jun 2022 Q8 (the holdout), OCR GCSE Nov 2021 Q20, OCR Further Jun 2019 Q9 and OCR GCSE Jun 2018 Q21, which keeps its own semicircle diagram;
  - AQA GCSE Jun 2022 Q29 turned strict. It had been flagged because "required figure could not be attached": the material under "END OF QUESTIONS" lay in its window. Flagged cards 238 → 237.
- **Targeted audit** of the six changed cards: CLEAN for five, including AQA Jun 2022 Q29 (all four options, no figure of its own). OCR Further Jun 2019 Q9 is MAJOR for its piecewise function's brace (an unidentified glyph; the card is flagged), not for this cluster.
- **Blinded audit c13:** 16 MAJOR of 46, 14 of them flagged; cards from passing papers 1 MAJOR of 14 (the same Economics card). Q29's change of stratum redrew 11 of the 46 cards; none of this cluster's changed cards is in the sample.

## Round 3 overall

On the 123 papers in both runs (c11b → c13):
- **17 cards changed, 0 regressions found** in the targeted audits of every changed strict card. Of the six wrong strict cards the cluster 10 audit listed:
  - the three still in the holdouts read correctly: OCR Further Jun 2025 Q7 and OCR MEI Further Jun 2022 Q8 are CLEAN, and OCR MEI Further Jun 2022 Q7 is MINOR for lost bold only;
  - the two that became fixtures, OCR Further Jun 2023 Q7 and OCR MEI Further Jun 2019 Q5, are CLEAN;
  - the fixture old Edexcel GCSE Jun 2016 Q22 is MINOR ("P 90°" set as one maths span).
- **Triage status:** unchanged (PASS 31, FAIL 42, FLAGGED 43, REVIEW 7). These papers fail or are flagged for other reasons (101 cards with an unidentified glyph, 47 with a leftover answer line).
- **Calibration:** 22 originals unchanged in every run (243/244, 69/69, zero attempts). Fixtures: 3 added (OCR Further Jun 2023, CIE P2 Jun 2017, OCR MEI Further Jun 2019), 45 in all.
- **cargo test:** 371 → 378 (7 tests added: 2 in the beta, 5 in round 3).

## 1.0, W1 round 1: the six wrong strict cards

The six strict cards round 3's audits found wrong ("What is left", below), fixed under the 1.0 plan (`docs/RELEASE_1_0_PLAN.md`, W1). Five of the six papers became fixtures; the sixth (Edexcel C4 Jan 2006) already was. Run w1r1 compares with c13. The spec, with each cause, is `output/fix-log/spec-w1r1.md`.

**Causes and fixes** (all in `layout.rs` unless stated):
- **Edexcel M2 Jan 2009 Q2**, "is 11/25" read `\text{is}^{\frac{11}{25}}`; the same in WJEC Physics Jun 2022 U3 Q2, "is ³⁄₂kT". A stacked fraction in smaller type, set on a line of text, gets its baseline estimated from its bar (bar + 0.27 × the parts' size), 1.8 pt above the line: past `parse_box`'s superscript threshold. A fraction whose box spans the line's baseline, with its bar at the line's maths axis, is now a base. An exponent fraction stands clear above the baseline (OCR MEI Jun 2025 Q9 `x^{\frac{5}{2}}`, legacy C3/C4 Q12 `x^{\frac{1}{2}}`, both guarded by the test).
- **WJEC Physics Jun 2022 U3 Q2**, "⅓Nm c̄²" read `\frac{1}{3}Nm^{\bar{2}}c`. The bar covers c and its square; set high to clear the square, only the 2 touches it, and the group took only items whose centre lies in the touching band. The group under a bar is now every item whose box overlaps that band: `\overline{c^{2}}`.
- **Eduqas CS Jun 2023 Q7**, the underline marking destinationCode as the primary key was lost. The underline pass refuses a rule with anything within 0.35 em below it, and the next line's ascenders come 2.9 pt under the rule. The set below the rule now drops rows that are a line of text running on past it: cluster 12's `without_text_lines`, now shared by fractions and underlines.
- **Edexcel-A Economics Jun 2021 Q8** (a PASS paper), the answer booklet's "Indicate which question you are answering…" and "Write your answer here:" followed its total. The body now ends at the question's own printed total when that is the last question total among its lines. If another question's total follows (a heading the map missed), nothing is cut, so the merged-question gate still sees it.
- **CIE S1 Jun 2019 Q2**, "from Rosa's box." lost "box" (`sanitize.rs`). `INLINE_BOX_RE` deletes "box" before a full stop unless a determiner precedes it; a possessive ('s, ’s, s', s’) now counts as one. Contractions ("it’s box.") and quoted words ("‘isotopes’ box.") do not.
- **Edexcel C4 Jan 2006 Q2** (fixture), the x/y table with blank cells to complete was flattened into lines. The table is drawn as one stroked rectangle per cell, and borders came only from thin rules, so the grid was never found. Rectangle sub-paths that tile a grid (at least two cells and three column edges, every cell covered once) are now a table whose cells are the rectangles. Such a grid is used only when it reads as a table; otherwise its items are put back untouched.
- `EXTRACTION_CACHE_VERSION` 6 → 7 (`db.rs`).

**Code review.** Changes made after the review:
- The body is cut only at the question's own total, never at a later question's (the synthetic test below).
- Contractions and quoted words are no possessives.
- Rectangles become borders only inside a tiled grid that reads as a table; `border_segments` is as it was.
- The underline pass and `build_fractions` share `without_text_lines`.
- The import tests' five copies of the import call are one helper, `import_offline`.

**Tests**, each red on the old code:
- `a_small_fraction_on_a_line_of_text_is_no_exponent` (M2 Q1, Q2 and Q7, WJEC Q2; the two exponent guards above);
- `a_bar_over_a_letter_and_its_square_covers_both`;
- `a_key_underlined_above_a_close_line_of_text_stays_underlined`;
- `a_question_ends_at_its_own_printed_total`, and the review's synthetic case `a_body_merged_past_its_own_total_keeps_the_merged_text`;
- `a_table_drawn_as_cell_rectangles_keeps_its_blank_cells`;
- `box_after_a_possessive_is_question_text` and, through the import, `a_box_after_a_possessive_survives_the_import`.

**Fixtures:** Edexcel M2 Jan 2009, WJEC Physics Jun 2022 U3, Eduqas CS Jun 2023 C2, Edexcel-A Economics Jun 2021 P2 and CIE S1 Jun 2019 moved to `papers/used/` (73 in all), registered in `zero-cost-accounting.mjs` and `source-expected-ids.json`, and sealed into the encrypted fixture set. 118 question papers are left in `papers/unused/`.

**Numbers** (run w1r1):
- **cargo test:** 385 passed, 0 failed, 4 ignored (with `MERGEMARK_REQUIRE_FIXTURES=1`: no test skipped a paper), plus 41 script tests.
- **Calibration w1r1:** 72/72 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens. The 45 earlier fixtures hold 504 of 609 strict as in c13. The five new ones hold 37 of 41.
- **Calibration cards changed:** 19.
  - Fifteen edexcel '19 (outlined) cards, all flagged, lost page furniture after their totals (the paper code "P 58360 A 0428", stray margin letters).
  - The C4 Jan 2006 Q2 table is now a table.
  - Edexcel Further Jun 2025 Q3 lost a line after its total (Q4's stem, see below).
  - physics '24 Q31 and AQA Physics Q2: the antineutrino now reads `\overline{\mathrm{v}_e}` for `\bar{\mathrm{v}}_e`. Measured on the pages, both bars span the v and its subscript e (physics '24: bar 336.6–346.9 pt, v 336.7–342.5, e 343.3–345.9), so the new reading follows the drawn extent.
- **Triage unused-w1r1** (118 papers in both runs, compared with c13): PASS 28 → 27, FLAGGED 42 → 43, FAIL 41 and REVIEW 7 unchanged. Flagged cards 233 → 234. Eight cards changed:
  - OCR-B Physics Nov 2021 Q8 now reads "approximately ¼λ" (before: `\text{approximately}^{\frac{1}{4}}\lambda`);
  - furniture after a total is gone from Edexcel IGCSE Jan 2014 Q5 and Q16 ("Do NOT write in this space") and from Edexcel Jun 2018 Q5 (the next section's header and instructions);
  - Edexcel-A Economics Jun 2024 Q8 lost the answer booklet's furniture. Its card is now complete but short (308 characters for 25 marks), and `too_short_for_marks` flags it: this is the PASS → FLAGGED paper. The gate is unchanged;
  - edexcel '21 Q2 and Edexcel Physics AS Jun 2025 Q6 lost the shared stem printed after their totals ("Questions 3 and 4 refer to the following information…"), see below;
  - CIE Nov 2023 Q8 (flagged): a radical's vinculum, drawn as a rule over xₙ, now covers the subscript. The radical and its brackets are unidentified NewMathExtn glyphs (W3).
- **Targeted audit** of every changed card against its pages: no regression. Three defects that the old wrong placement hid are now visible (the memory rule "resolved defects hide others"). All three are on strict cards wrong since c13, unseen because the text sat in the previous card:
  - **Shared stems.** "Questions 3 and 4 refer to the following information. A horizontal force F is applied to a horizontal spring…", and its spring diagram, belong to Q3 and Q4 (edexcel '21). Q3 and Q4 lack them, and Q2 still carries the diagram after its total. The same holds for Edexcel Physics AS Jun 2025 Q7 and Q8. The text was wrongly in Q2 (Q6) before. It is now in no card.
  - **Edexcel Further Jun 2025 Q4's stem** "y = √(15 + e²ˣ)" is set 2.9 pt above the baseline of the "4." label. It sorts before the heading, so it fell into Q3. It is now cut with Q3's furniture, and Q4 still lacks it.
  - The same line reads `y \sqrt[=]{…}`: the "=" left of the radical is taken as its index.
- **Blinded audit w1r1:** pack built (`output/triage/run-unused-w1r1/audit-pack/`), judged in a separate session.

## 1.0, W1 round 2 and the first W3 batch

Round 2 takes the defects w1r1's targeted audit uncovered; the first W3 batch takes cards that did not render, missed headings and numbers read as marks. Run w1r2 compares with w1r1. Specs: `output/fix-log/spec-w1r2.md` and `spec-w1r2b.md`; review findings with their resolution: `review-w1r2-findings.md` and `review-w1r2b-findings.md`.

**Causes and fixes** (`layout.rs` unless stated):
- **Shared stems** (edexcel '21 Q3 and Q4, OCR B Physics AS Jun 2018 Q19 and Q20; holdout Edexcel Physics AS Jun 2025 Q7 and Q8). A stem printed for two questions ("Questions 3 and 4 refer to the following information.", "The following information is for use in questions 19 and 20.") went to the question before, and since w1r1 cut at that question's total, to no card. The lead-in now ends the question before (its text and its figure window), opens the first question it names, and opens the other too. That question's figure window takes in the stem's area (`AheadWindow`), and its recorded source pages take in the stem's page.
- **A first line beside a bare number** (Edexcel Further Jun 2025 Q4, "y = √(15 + e²ˣ)", set 2.9 pt above the label's baseline): it sorted before "4." and went to Q3. A bare label now takes the lines on its row that sort before it.
- **An operator read as a radical's index** (the same line, `y \sqrt[=]{…}`): the radicand's size was its largest item's, the stretched brackets'. It is now the radicand's text size.
- **WJEC part labels on the heading line** ("0 1 a) Using the binomial theorem …", WJEC Maths Unit 1 Jun 2023: Q1, Q4, Q9, Q13 and Q14 unmapped, marks 114 of 120): "a)" was read as prose after a quantity. The heading pattern now takes a part label closed by a bracket.
- **A question opening with a figure** (Edexcel GCSE Jun 2018 Q8, "8 3 kg of meat costs £54", merged into Q7). A pair of figures followed by a sentence (three words or more) is the number and the question's first figure. A pair before a short label ("1 5 cm") is still a quantity.
- **A bracketed number read as marks** (`deterministic.rs`). The case: AQA GCSE Maths Jun 2024 Q4, a strict card, where "Work out P(5)" became "Work out P **[5 marks]**" (marks 9 of 4). The same defect: "Find fg(2)", "Find f(10)", "Po(18)", and calibration's AQA Jun 2019 Q8 "Find P(3) and P(10)" (strict, 14 marks of 4). A bracket set against the letter before it is text. After punctuation it is still an allocation: naiker M16 Q1's "… at this time.(2)".
- **Raised decimal points** (WJEC Maths Unit 1 Jun 2023 Q14, newly mapped, "1 25 units"). A point's neighbouring digits were looked for on any line, and a digit of another line at the same x was taken. They are now the digits of its own row.
- **Cards that did not render** (`sanitize.rs`, `layout.rs`):
  - Edexcel Oct 2021 Q12, `\frac{2($$\text{u}$$^{-1}$)^{3}}{u}`: the unit-exponent repair took "u -1" inside maths for a unit. It now leaves maths alone. An escaped `\$` opens no maths there, nor in the repair of orphan units.
  - AQA Physics Jun 2022 Q5, a fraction of two phrases unwrapped as prose: words inside `\text{…}` no longer count as prose.
  - WJEC Maths Unit 1 Jun 2023 Q6, `\cos A^{\$}BC`. MathTechnical P01 is a pi font whose glyph names give the slot, not the symbol. From the glyph outlines in the font programs: "$" is a caret (the hat of "AB̂C"), "X" is ⩽ and "~" is <. That gives WJEC Further Unit 2 Jun 2019 Q4's "0 ⩽ x < 1" and WJEC Maths Unit 1 Jun 2019 Q5's "1 ⩽ n ⩽ 4", both strict and wrong before. Its other codes stay unknown.
- **MT Extra's code 0x1F** read as ℂ: a subset gives that code to the first glyph it uses. It is ℝ in Edexcel Jun 2024 (Q5 and Q8 showed ℂ) and ℂ in FP2 Jun 2024. The glyph's name now says which.
- **Reference material printed ahead of its question** ("This table is included so that you can answer …"). A figure in it fell to no card. The referenced question's window now takes in the material, and the figure is placed among its lines. No corpus paper prints one: the test is synthetic.
- Withdrawn: reading a glyph-id glyph's advance from the pen position, for Times New Roman's "f" on Edexcel GCSE Jun 2018. Kerning shortens the pen advance, and the change lost the W of "Work". The f is also genuinely ambiguous (two subsets on the page, its code the other's "I" at the same advance), so it stays unknown.
- `EXTRACTION_CACHE_VERSION` 7 → 8 (`db.rs`).

**Code review**, two passes; every finding was taken:
- Pass 1: the question stopped by a run now ends at the run (its figure window too); "N and M" names two questions, not a range; only the attested stem wordings are matched; a prepend helper; the window's own containment test.
- Pass 2: the allocation rule above (the first, space-only version broke naiker Q1); the decimal-point row; MathTechnical's ⩽ and <, with no space entry; the spaced-pair rule above; the ahead window for reference material; `LayoutQuestion::first_page()` replacing two copies; one heading pattern for "(a)" and "a)"; `shared_stem` returning `[u32; 2]`.

**Tests**, each red without its fix:
- Shared stems: `a_shared_stem_opens_every_question_it_names`, `a_shared_stem_serves_the_questions_it_names`, `a_shared_stem_beside_the_question_before_it_is_none_of_its`, `a_lead_in_keeps_its_questions_reference_material_in_place`, `a_question_takes_the_figure_of_its_stem_on_an_earlier_page`, and through the import `a_shared_stem_and_its_drawing_reach_each_question_it_names`.
- First lines and headings: `a_line_beside_a_bare_label_opens_its_question`, `an_operator_before_a_radical_is_no_index`, `a_heading_with_a_part_label_closed_by_a_bracket_opens_its_question`, `a_question_opening_with_a_quantity_is_still_a_question`, `a_pair_of_figures_opens_a_question_only_before_a_sentence`.
- Allocations: `a_bracket_against_a_letter_is_no_allocation`, and through the import `a_bracketed_number_against_its_word_is_no_allocation` (AQA GCSE Jun 2024 Q4, AQA Jun 2019 Q8) and `an_allocation_against_the_full_stop_before_it_is_still_one` (naiker M16 Q1).
- Symbols and decimals: `a_pi_fonts_caret_is_the_hat_over_its_letter`, `a_pi_fonts_relations_are_those_its_outlines_draw`, `a_double_struck_letter_is_the_one_its_glyph_name_says`, and `a_decimal_point_printed_raised_stays_in_its_number` (now with WJEC 2023 Q14).
- Maths reaching the card: `maths_the_layout_reads_reaches_the_card_whole` (Edexcel Oct 2021 Q12, AQA Physics Jun 2022 Q5) and `an_escaped_dollar_opens_no_maths`.
- Windows and pages: `reference_material_for_a_later_question_takes_its_figure_along`, `a_lead_in_takes_its_figure_from_the_question_before`, `a_card_records_the_pages_its_body_was_read_from`.
- Review pass 2's tests were also checked by undoing each fix in a copy: all nine failed.

**Fixtures:** nine holdouts fixed against moved to `papers/used/` (82 in all), registered and sealed (84 papers in the encrypted set): edexcel '21, OCR B Physics AS Jun 2018 P1, Edexcel Oct 2021, AQA Physics Jun 2022, WJEC Maths Unit 1 Jun 2023, Edexcel GCSE Jun 2018, AQA GCSE Maths Jun 2024, Edexcel Jun 2024 and WJEC Further Unit 2 Jun 2019. fp2 '24 joins the sealed set (fix h's test reads it). The mark-scheme cut leaves 07_legacy_c3_or_c4_ms unread, and its sealed copy is removed. 109 question papers are left in the holdout.

**Numbers** (run w1r2):
- **cargo test:** 415 passed, 0 failed, 4 ignored (with `MERGEMARK_REQUIRE_FIXTURES=1`), plus 43 script tests.
- **Calibration w1r2:** 81/81 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens. The 50 earlier fixtures hold 541 of 650 strict as in w1r1; the nine new ones bring the fixtures to 697 of 835.
- **Calibration cards changed:** five, each as intended:
  - AQA Jun 2019 Q8 "Find P(3) and P(10)", 4 marks;
  - Edexcel Further Jun 2025 Q4 gains its first line;
  - two flagged `\text` fractions repaired (AQA Chemistry GCSE Jun 2022 Q8, OCR A Physics Jun 2017 Q16);
  - WJEC Further Jun 2024 Q2's ⩽, still flagged (its F(x) brackets are unknown).
- **Triage unused-w1r2** (109 papers in both runs): PASS 26 → 27 (WJEC Maths Unit 1 Jun 2019, REVIEW → PASS), REVIEW 6 → 5, FLAGGED 42 and FAIL 35 unchanged. Printed totals matched 94 → 95. Marks tags over a card's marks 2 → 1 papers, totals over 3 → 2, id gaps 6 → 5. Eleven cards changed, all from the fixes above, and no line that is only a number was gained.
- **Targeted audit:** every card that changed or turned strict was checked against its pages. No regression. It found four defects on strict cards that round 2 neither caused nor fixed. All are wrong since before w1r1, and they go to round 3:
  - OCR B Physics AS Jun 2018 Q19 and Q20 (fixtures): the drawing of blocks X and Y is no figure (labelled boxes, arrows, a track). Its arrows decide the momentum answer.
  - Edexcel Jun 2024 Q5 (fixture): "f(x) =" is read twice, `\text{ff}\left((xx\right)) ==`. The text layer holds two copies 4.3 pt apart, and the page shows one.
  - WJEC Maths Unit 1 Jun 2019 Q7 (holdout): part b)'s fraction sorts after its own allocation.
  - The 27 AES-encrypted papers (AQA's): the font catalog cannot read them (lopdf decrypts RC4 only), so their control-range glyphs go unnamed. An unnamed thin one becomes a rule: AQA Jun 2021 Q10's "π − 2" reads `\pi\quad 2` on a strict card.
- **Blinded audit w1r2:** 45 cards judged in a separate session: 19 CLEAN, 13 MINOR, 13 MAJOR (`run-unused-w1r2/audit-pack/merged.json`). 11 of the MAJORs are on cards the app flags for review: unidentified glyphs (each `�`; AQA Further Jun 2019 Q7's matrix and Q13's α, β and γ read since round 3's Advent symbols), 06_community_pmt_pack Q9, WJEC Physics Unit 5 Jun 2017 Q2, CIE Nov 2003 P2 Q1, and m3_centre_of_mass, whose worksheet prints its answers. Two were on strict cards: mp1_a Q1, which took in Questions 2 and 3 (fixed by round 3's white-text rule), and mp1_t Q10 (open, under What is left).

## 1.0, W1 round 3 and the second W3 batch

Round 3 takes the four defects w1r2's targeted audit found, and what the round 3 investigations found among the holdout's remaining hard findings: symbol fonts, marks over or under the printed totals, the paper with no question numbers. Run w1r3c compares with w1r2. Spec: `output/fix-log/spec-w1r3.md`. Review findings with their resolution: `review-w1r3-findings.md`. Tools, scans and the fix scripts: `output/fix-log/round3/`.

**Causes and fixes** (`layout.rs` unless stated):
- **AES-encrypted papers** (`pdf_decrypt.rs`, new). The corpus's 26 encrypted papers (AQA's) are all AES-128 (V 4, R 4, the AESV2 crypt filter for streams and strings), with an empty user password. lopdf decrypts RC4 only and drops an object stream it cannot parse, so the font catalog read no fonts and control-range codes went unnamed. An unnamed thin bar (Advent's minus) became a rule, and the minus left strict cards: AQA Jun 2021 Q10 "π − 2", AQA Further Jun 2021 Q1 "Var(4X − 2)". The module hand-writes:
  - the file key (Algorithm 2), checked against /U (Algorithms 5 and 6);
  - the object keys (Algorithm 1 with "sAlT");
  - AES-128-CBC and RC4, tested against FIPS 197, SP 800-38A and RC4's published vectors.

  Decryption runs through lopdf's load filter; a drop guard clears the key. Any other encryption is read as before; no corpus paper has one.
- **Advent 3B2 and MT Extra symbols** (AQA Further Jun 2019, AQA Jun 2021, IGCSE Jun 2022). Each identity entry comes from the glyph's outline in the embedded font program: bracket pieces, √ and its overbar, { } | ( < :, α β ε γ μ, ≈ and °. MT Extra's U+F061 is ↦.
- **A superscript at the text's size** (AQA Further Jun 2019 Q9, "re^{iθ}", its i at 12 pt raised 3.9 pt). At most three characters, raised a quarter to half an em and tight after a letter of a row of their own size, are a superscript.
- **An integral's fraction limit** (AQA Further Jun 2019 Q8(c), ∫₀^{π/3} with π at text size): a stacked fraction at an integral's corner is a limit whatever its parts' size.
- **A fraction under a radical's bar** (AQA Jun 2021 Q7(c)): the inner-bar slack is 0.1 em, not 0.5 pt. A bar set in glyph pieces ends 0.64 pt short.
- **Glyphs clipped out of sight** (Edexcel Jun 2024 Q1, Q3, Q5, "ff((xx)) =="). MathType repeats "f(x) =" as text, clipped out. A glyph wholly outside its text object's clip path is dropped, after control codes are named. Over the corpus, 358 glyphs on 17 papers are dropped so, all out of sight:
  - Edexcel back-page furniture, and spaces;
  - an unshown right brace (WJEC Further Jun 2024 U2);
  - a table row clipped off (OCR MEI Further Nov 2020);
  - a doubled page number (WJEC Jun 2023 U1).
- **White text on white paper** (mp1_t's ratings "(***+)", which merged Q2 into Q1). A run of white glyphs is dropped when less than 70% of the quarter em round it is darker than paper. Over the 1,045 white runs of the 48 papers with white text, that ring scores:
  - 0.98–0.99 behind fills (the CP1 mark scheme's header row);
  - 0.79–0.89 round the covers' paper codes;
  - at most 0.62 round the hidden codes over m3_centre_of_mass's watermark;
  - 0 on white paper.

  618 glyphs on 25 papers are dropped, all invisible.
- **An expression in its label row's gap** (WJEC Maths Unit 1 Jun 2019 Q7 b), 3.2 pt below "b) … [3]"): a row lying in a gap of another, within 0.45 em of its baseline, is the same line when it fills the gap within 2 em (a symbol or a fraction in its place in a sentence: AQA Physics 2015 Q1's "Tick (✓)", physics '18 Q9's ratio) or the other row is a part's label row (a part label before the gap or an allocation after it).
- **An enlarged sign on a row of its own** (WJEC Maths Unit 1 Jun 2023 Q13 a), a 25 pt integral lowered 7.4 pt). A big operator set without limits is placed like a fraction, after the glyph rows, and is no measure of its row's size.
- **An allocation beside a drawing** (OCR A Chemistry Jun 2017 Q18, 11 marks of 14): a bracketed number alone in the allocation column is never a figure's label.
- **A paper with no question numbers** (WJEC Physics Unit 5 Jun 2024, no cards). When neither the layout map nor the text-layer map finds a question, "Answer all questions." over lettered parts with allocations is one question.
- **Array indices in code** (`deterministic.rs`; AQA CS 05 Q2, 36 marks of 11): nothing inside fenced code is an allocation.
- **A drawing of boxes and arrows** (OCR B Physics AS Jun 2018 Q19 and Q20, blocks X and Y on a track):
  - An arrow's shaft is no table border.
  - Arrows seed figure regions, after the regions seeded by oblique strokes have grown and never inside one. They do not seed in tables (ruled or drawn cell by cell) or radicals.
  - An arrow meeting another at right angles is an axis and seeds nothing; empty axes stay answer space.
  - A small region holding an arrow, or at an arrow's end, joins the drawing within 12 pt.
  - A drawing 120 pt wide and 20 pt tall is a figure only when it holds an arrow (a line of outlined letters is as wide), and an axis stays a border of its answer grid.
- **Local OCR after its threads end** (`ocr.rs`; a crash, found by the verify chain's test run). The windows crate keeps each WinRT class's activation factory for the life of the process. The reading threads joined the multithreaded apartment, and about 30 s after the last of them ended, COM unloaded the engine's DLLs from under the cached factories. The next read crashed the process. The apartment is now kept for the life of the process (`CoIncrementMTAUsage`). In the app, a paper's pages are first read on tokio's blocking threads, which end after 10 s idle (the layout's reads find them cached), so a scanned import after an earlier one could have crashed the app the same way (not reproduced in the app).
- `EXTRACTION_CACHE_VERSION` 8 → 9 (`db.rs`).

**Measured before the chain** (dev copy, page scans of all 198 papers, each change toggled off and on):
- **Enlarged signs:** 7 of the 101 pages that set a big operator change, all for the better against the page renders. As well as WJEC 2023 Q13:
  - C4 Jun 2014's "∫ 8/(2x − 1)³ dx, x > ½" is one line;
  - AQA Jun 2025 Q5's number is on its first line, and Q17's integral is whole;
  - Edexcel Further Jun 2019's "I_n = ∫ cosecⁿx dx" is whole;
  - madas paper 2's "(12)" is on its line.
- **Arrows:** against the same code with arrows off, 54 pages change, 52 of them in their figures; no table is lost or gained (scanned before the chain's corrections below). Labels join their drawings ("Truck B Truck A Engine", "Ceiling/Floor", "18 Ω shunt", "20 N", "2.0 m s⁻¹"), and so do dimension arrows (12.0 cm, 18 cm, 1.4 m, 4.20 mm). Drawings that were no figure become one:
  - OCR B 2018's blocks;
  - OCR A Physics Jun 2017's force diagram;
  - OCR A Physics Jun 2019's cable;
  - OCR GCSE Jun 2024's probability scale, whose arrow is the answer;
  - Edexcel GCSE Biology Jun 2024's Figure 19.

  OCR A Chemistry Jun 2017's NMR spectrum, half outside its region before, is whole. The scans caught three wrong forms, each corrected and tested:
  - seeding arrows first cut edexcel '18 p17's graph short;
  - axes as arrows made blank answer axes figures on six pages;
  - arrows that joined only each other lost phasor C, the number machine, cell X and cyclohexene.

**Code review**, three passes and the final page scans. Every finding was taken or answered (`review-w1r3-findings.md`). Among them:
- the one-task fallback moved after the text-layer map, which a numbered paper whose layout map fails still reaches;
- the /U check;
- the `\quad` heading fix withdrawn (redundant with the white drop);
- the white rule judged by the ring round a run;
- tests for every correction a scan prompted;
- three judgement calls counted over every page of the 198 papers and not taken, because none would change a page: compound labels and "[3 marks]" in the gap rule, glyphs only before a label row's gap, a 60 pt minimum for an axis.

**What the verify chains found.** Run w1r3's card changes showed three wrong forms, each corrected with a test red before (29 pages of the page scan change with them, `chain-fixes-scan.out`):
- the gap rule merged a bar chart's data labels, set at different heights in each other's wide gaps (Edexcel-A Economics Jun 2021 Q5, "3.41 ${}^{3}.^{54}$ 3.38 3.50"). A row joins another's gap only when it fills the gap within 2 em, as a symbol or a fraction fills its place in a sentence, or when the other row is a part's label row;
- the 120-by-20 rule made a line of outlined letters a drawing, and edexcel '19 Q17(b)(ii)'s table of grating spacings left the card. The rule now holds only for a region holding an arrow;
- an answer grid's arrowed axis was no border, and Nov 2024 Q1's axis title "Time (t minutes)" became question text. An axis stays a border.

Run w1r3b's test stage then crashed (the OCR entry above); w1r3c is the run reported below.

**Tests**, each red without its fix (six of the reviews' also checked by undoing their fix in a copy, `mutate_r3.py`):
- Encrypted papers (`pdf_decrypt.rs`): `aes_128_decrypts_the_standard_examples`, `rc4_encrypts_the_published_example`, `malformed_ciphertext_is_never_trusted`, `the_file_key_is_the_empty_passwords_only`, `an_aes_encrypted_papers_fonts_are_read`; in `layout.rs`, `an_encrypted_papers_minus_signs_are_read`.
- Symbols and maths: `advent_fonts_read_as_their_outlines_draw`, `a_maps_to_arrow_is_read_as_one`, `a_superscript_at_the_texts_own_size_is_still_one`, `a_fraction_at_an_integrals_top_is_its_upper_limit`, `a_fraction_under_a_radicals_bar_is_built_first`.
- Text that is not printed: `a_glyph_clipped_out_of_sight_is_not_read`, `white_text_on_a_white_page_is_not_read`, `a_white_code_over_a_watermark_is_not_read`, `white_text_on_a_tint_is_read`.
- Lines: `an_expression_between_its_label_and_its_allocation_is_their_line`, `a_fraction_in_its_sentences_gap_is_in_its_line`, `a_charts_data_labels_are_no_label_row`, `an_enlarged_sign_does_not_part_a_line`, `an_enlarged_sign_takes_no_line_for_its_script`.
- Allocations and questions: `an_allocation_beside_a_drawing_is_no_label` (and the import guard `an_allocation_beside_a_drawing_reaches_the_card`, which passed before), `a_task_with_no_question_number_is_one_question`, through the import `a_paper_with_no_question_number_imports_as_one_task`, and in `deterministic.rs` `an_index_in_code_is_no_allocation` (through the import `an_index_in_a_listing_is_no_allocation`).
- Drawings: `a_drawing_of_boxes_and_arrows_is_a_figure`, `arrows_in_boxes_drawn_cell_by_cell_are_no_figure`, `an_axis_arrow_leaves_its_graph_whole`, `empty_axes_with_arrowheads_are_no_figure`, `an_arrow_beside_a_drawing_is_part_of_it`, `a_drawing_at_an_arrows_end_is_part_of_its_figure`, `a_table_among_outlined_letters_is_no_figure`, `an_answer_grids_arrowed_axes_are_its_borders`.
- Local OCR (`ocr.rs`): `the_engine_reads_again_after_its_threads_have_ended`.

**Fixtures:** the 14 papers fixed against moved to `papers/used/` (96 in all) and sealed (98 papers in the encrypted set). The 12 question papers are registered: Edexcel IGCSE Jun 2022, AQA Further Jun 2019 and Jun 2021, AQA Jun 2021, WJEC Maths Unit 1 Jun 2019, OCR A Chemistry Jun 2017, WJEC Physics Unit 5 Jun 2024, the CS/decision paper (05), mp1_t, m3_centre_of_mass (its expected ids are the two sections' union, 1–18), Edexcel Chemistry Jun 2020 P1 and Jun 2024 P3. The two mark schemes (01_edexcel_maths_p1_ms, 02_edexcel_further_maths_cp1_ms) are sealed, not registered: calibration imports question papers, as with 07_legacy_c3_or_c4_ms. 97 question papers are left in the holdout.

**Numbers** (run w1r3c):
- **cargo test:** 450 passed, 0 failed, 4 ignored (with `MERGEMARK_REQUIRE_FIXTURES=1`), plus 43 script tests; the fixture check holds all 98 sealed papers.
- **Calibration w1r3c:** 93/93 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens. The 59 earlier fixtures hold 698 of 835 strict (697 in w1r2: AQA Biology GCSE Jun 2022 Q10 is newly strict); the 12 new ones bring the fixtures to 822 of 996. m3_centre_of_mass, a worksheet whose two sections number 1–11 and 1–18, gives cards for ids 1–5 and 7–10 only (an ID mismatch since it was registered; not debugged).
- **Calibration cards changed:** 20, each as intended:
  - Edexcel Jun 2024 Q1, Q3 and Q5 lose the clipped copies ("g(x) =", "f(x) =");
  - labels and dimension arrows join their drawings: edexcel '17 Q2's 20 N, OCR A Physics Jun 2017 Q8's forces, OCR A Physics Jun 2019 Q7's ground and Q16's 4.20 mm, OCR B Physics AS Jun 2018 Q16's 2L, Q19 and Q20's blocks, Q22's compass, OCR GCSE Jun 2024 Q5's probability scale;
  - physics '18 Q9's fraction is in its sentence, WJEC Unit 1 Jun 2023 Q13's integral on its line, madas paper 2 Q8's integral before its allocation, where it is printed;
  - AQA's part labels "0 8 1" read "(a)" (AQA Biology GCSE Jun 2022 Q8, and Q10, newly strict);
  - Edexcel GCSE Jun 2022 Q28's crop holds the whole rectangle (it stopped halfway down and took in the sentence above), and "All measurements are in cm." is text;
  - two flagged cards change and stay flagged: OCR GCSE Jun 2024 Q20 reads the answer line's empty brackets "(a) ( )" as printed, and WJEC Further Jun 2024 Q2 loses a right brace the page clips out of sight.
- **Triage unused-w1r3c** (97 papers in both runs): PASS 26 → 27 (mp1_a, REVIEW → PASS: its white ratings no longer merge its questions, so its 2 cards become 13, 100 marks), REVIEW 5 → 5 (AQA Chemistry Jun 2022, FLAGGED → REVIEW), FLAGGED 40 → 39, FAIL 26 → 26. Printed totals matched 88 → 88. Unidentified-glyph findings 38 → 36, flagged cards 166 → 163, id gaps 3 → 2, papers mentioning a figure with no image 6 → 5. 36 cards changed (11 of them mp1_a's new ones), and no line that is only a number was gained. AQA Jun 2023 Q8's upper limit π/2, on a line of its own before (it was under What is left), is its integral's.
- **Against w1r3b:** no card changed in either run (the crash fix, the third review's comments and tests).
- **Targeted audit:** every card that changed or turned strict was checked against its pages, and the crop of every card whose labels moved into a drawing. The newly strict cards read whole (AQA Biology Jun 2024 Q7, AQA Chemistry Jun 2022 Q6, AQA Jun 2023 Q12; in calibration AQA Biology GCSE Jun 2022 Q10). Two cards changed for the worse, each where a round 3 rule meets an older fault, and two fixtures show older faults. All four go to the next round (What is left):
  - Edexcel GCSE Physics Jun 2024 Q4 (holdout, flagged): Figure 9, a velocity–time graph printed on graph paper, is taken for graph paper to draw on, so it has no image and its labels are withheld as answer space. Its label "driver applies brakes" now reaches the text: the arrow that put it in the grid is no border now.
  - OCR A Physics AS Jun 2023 Q24 (holdout, strict): the side view's "2.0 m", now read as the drawing's label, is cut by the crop. The detector's box over both views widens each view's crop to one picture, which stops above "Not to scale" (the value is also in the text and the plan view).
  - OCR B Physics AS Jun 2018 Q16 (fixture, strict, as before round 3): wire X, smaller than a figure and too far from wire Y to join it, has no crop; its labels read as text.
  - Edexcel GCSE Jun 2022 Q28 (fixture, strict): the left dimension arrow lies outside the crop; its label 4x reads as text.
- **Blinded audit w1r3:** 43 cards (`run-unused-w1r3c/audit-pack`), judged by the user: no MAJOR (no per-card verdicts saved).

## 1.0, W1 round 4: the four wrong strict cards

Round 4 takes the four strict cards known to be wrong after round 3, as the user chose on 10 Oct 2026 after judging the w1r2 and w1r3 blinded audits. Run w1r4 compares with w1r3c. Spec: `output/fix-log/spec-w1r4.md`. Review findings with their resolution: `review-w1r4-findings.md`. Tools, scans and the fix scripts: `output/fix-log/round4/`.

**Causes and fixes** (`layout.rs` unless stated):
- **A script left behind when its row's items moved one by one** (mp1_t Q10, "(e²)^{x² − 4x + 5}" read "x − 4x + 5" with the square a line of its own). A script attached to a row followed it only when every item of the row went straight to one row. The exponent's row went to the main line item by item, its other square by way of its bracket's row, so it did not count as moved. A row has moved now when all its items end on one line, resolved once per row; rows set on each other end together. A first form, each script following the item it is set on, split Edexcel-A Economics Jun 2021's chart label "1ˢᵗ Jan 2018" ("st" on the 1, the 1 a prescript of the s) and was withdrawn.
- **A drawing or a dimension line beside a figure** (OCR B Physics AS Jun 2018 Q16's wire X, 26.5 pt tall where a figure needs 30, and 59 pt from wire Y; Edexcel GCSE Jun 2022 Q28's dimension line 4x, 17 pt beside rectangle STUV). A small drawing joined a figure only above or below it. Failing that, one holding an arrow now joins the nearest figure beside it, in its band and within 100 pt, when every glyph in the box the two make is a label hugging one of them. The arrow tells it from a margin's hatching or a word drawn in outlines: a first form without it joined edexcel '19's "DO NOT WRITE IN THIS AREA" strips to its graphs, and graph A the question's text.
- **A detector box over two drawings** (`pipeline.rs`; OCR A Physics AS Jun 2023 Q24, the side view's "2.0 m" cut in half and gone from the text). The figure detector's box spanned the side and plan views and the lines of text between them; each view's crop was widened to it, and the one picture they made was trimmed above "Not to scale", through the label. A box over two of the page's drawings with question text in it lends no extent now; over one drawing the layout split, with nothing but labels between the pieces, it still joins them.
- `EXTRACTION_CACHE_VERSION` 9 → 10 (`db.rs`).

**Measured before the chain** (dev copy): page scans of all 198 papers against round 3's final scan change 11 pages. Besides the three layout targets, eight: drawings hold the arrows and labels beside them (Edexcel Chemistry Jun 2024 P3's "Step 2" and step arrows, OCR A Chemistry Jun 2017's "H₂SO₄" arrow, Edexcel M3 Jan 2013 Figure 3's velocity u, OCR B Physics AS Jun 2018 Q4's bottle arrows, OCR B Physics Jun 2024 P2 Fig. 5.1's sphere P), OCR A Physics Jun 2019's partly found road, and OCR noise on a handwritten solutions sheet. The detector-box rule, counted over every question of the 198 papers, changes Q24 alone.

**Code review**, both axes; every finding taken or answered (`review-w1r4-findings.md`). Among them: the row rule resolved once per row (no caps); the beside rule checking the whole box the join makes, tried after under/over and nearest first; the detector-box rule counting the page's drawings and asking for text between them; a test for the arrow condition.

**Tests**, each red without its fix (the review's corrections also checked by undoing each in a copy, `mutate_r4.py`): `a_script_follows_an_exponent_moved_piece_by_piece`, `a_drawing_beside_a_figure_in_its_band_is_part_of_it`, `a_dimension_line_beside_a_drawing_is_part_of_it`, `a_margins_hatching_is_no_drawing_beside_a_figure`, and in `pipeline.rs` `a_detector_box_over_two_drawings_widens_neither`.

**Fixtures:** OCR A Physics AS Jun 2023 P1 moved to `papers/used/` (97 in all), registered (`ocra_phys_as_jun23`, ids 1–25) and sealed (99 papers in the encrypted set). 96 question papers are left in the holdout.

**Numbers** (run w1r4):
- **cargo test:** 455 passed, 0 failed, 4 ignored (with `MERGEMARK_REQUIRE_FIXTURES=1`), plus 43 script tests; the fixture check holds all 99 sealed papers.
- **Calibration w1r4:** 94/94 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens. The 71 earlier fixtures hold 822 of 996 strict, as in w1r3c; the new one brings them to 845 of 1021 (23 of its 25). m3_centre_of_mass's ID mismatch is as before.
- **Calibration cards changed:** five, each as intended: mp1_t Q10's "(e²)^{x² − 4x + 5}"; OCR B Physics AS Jun 2018 Q16's wire X with its labels, in one picture with wire Y; Edexcel GCSE Jun 2022 Q28's 4x in its picture; OCR B Physics AS Jun 2018 Q4's "top of bottle" and "bottom of bottle" arrows in theirs; Edexcel Chemistry Jun 2024 P3 Q7's "Step 2" in the scheme's first row. The new fixture's Q24 has its two views, the side view's "2.0 m" whole.
- **Triage unused-w1r4** (96 papers in both runs): every count as in w1r3c (PASS 27, REVIEW 5, FLAGGED 39, FAIL 25, flagged cards 161, printed totals matched 87). One card changed: OCR B Physics Jun 2024 P2 Q5's Fig. 5.1 is one picture, sphere P and its arrow beside sphere Q. No line that is only a number was gained.
- **Targeted audit:** every card that changed, and every crop the page scans changed without a change of text (Edexcel M3 Jan 2013 Q6's velocity u, OCR A Chemistry Jun 2017 Q17, OCR A Physics Jun 2019 Q5, Edexcel Chemistry Jun 2024 P3 Q7), checked against its pages. No text or drawing was lost. Two cosmetic effects: Q24's side view takes in the first letter of "Not to scale" at its edge, and Edexcel Chemistry Jun 2024 P3 Q7's second crop of its reaction scheme now starts through the "Step 2" label, which the first crop holds whole (a figure label now, it no longer trims that crop as a line of text did). Older faults the audit found, for the next round (What is left; fixtures, strict): OCR A Chemistry Jun 2017 Q17's benzoic acid cut at the crop's left edge; Edexcel Chemistry Jun 2024 P3 Q7's reaction scheme cut into two overlapping crops, and its mechanism structures cut at their bottom; OCR A Physics Jun 2019 Q5's road found only in part.
- **Blinded audit w1r4:** 43 cards (`run-unused-w1r4/audit-pack`), judged by the user: no MAJOR (no per-card verdicts saved). With w1r3's, the second blinded audit in a row to find no wrong strict card.
- **Convergence:** declared by the user on 10 Oct 2026, after this audit. The import work is done for 1.0; what is left below is for later versions.

## All-subjects measurement (subjects-v1, 17 Oct 2026)

MergeMark's users import every subject, but the corpus was maths and science (about 80 maths, 40 physics, 15 each of chemistry and biology, a few economics and computer science papers; nothing in English, history, geography, languages or the other humanities). Before tagging 1.0 the user asked for a measurement of the rest.

67 question papers, about five a subject, were picked across boards and levels (`scripts/select-papers.mjs --quotas subjects`) from Physics & Maths Tutor (English language and literature, history, geography, psychology, combined science; `build-papers-manifest.mjs --hubs`) and AQA's public file store for subjects PMT does not carry (business, sociology, religious studies, French, Spanish, German, PE, law, philosophy, politics, citizenship, media; `scripts/board-papers-manifest.mjs`). They are in `papers/subjects/`, gitignored, apart from the 96-paper holdout so its runs stay comparable. GCSE history is missing: PMT has none and AQA's names for it were not found. Triage `run-subjects-v1` imported them with 1.0 as it stands (rc.6's code), changing nothing.

| subject | papers | clean cards | what goes wrong |
|---|---|---|---|
| PE | 4 | 100% | |
| citizenship, media | 4 | 93% | |
| psychology | 5 | 89% | |
| business, sociology, law/philosophy/politics | 16 | 85–87% | marks on choice papers |
| combined science | 4 | 82% | |
| languages | 9 | 81% | Spanish "sin" set as the sine function |
| English language | 5 | 50% | the sources are in a separate insert; marks |
| history | 5 | 50% | sources not attached; choice instructions in the cards; a [30 marks] question read as 0 marks |
| religious studies | 5 | 41% | "Either", "or", "Answer one question from this section" in the cards |
| geography | 5 | 31% | arrows in flow statements dropped; figures missing |
| English literature | 5 | 22% | "sin" set as the sine function; extracts follow the marks |
| all | 67 | 75% of 673 cards | the 96-paper holdout: 88% |

Flag reasons: `no_terminal_ending` 68, `too_short_for_marks` 53, `no_marks_signal` 12, `leftover_answer_line` 11. The first two are checks shaped by maths questions: an essay question ("Discuss how Shakespeare presents… **[25 marks]**") is one line however many marks it carries. How many of these flags are false alarms is for a blinded audit to say, not inspection.

Wrong strict cards: the word "sin" is set as `$\sin$` in English literature ("so deep a sin") and Spanish ("sin duda", *without doubt*): 10 cards, 6 strict; one bold Spanish "sin" became `$\mathbf{s}\mathbf{i}\mathbf{n}$`. The user chose to fix this before 1.0 (rc.7) and to take the rest, with a blinded audit of the subjects run, into 1.0.1.

**The fix (verify chain rc7/rc7b, 17–18 Oct 2026).** A function name is maths before its argument ("sin x", "sin 30°", "sin(", "sin θ"); before a word of prose (one with a lower-case letter, since "cos ABC" names an angle), ending a sentence, or ending its line after a prose word or an upright "a", "I", "y" or "o", it is the word (`layout.rs`, beside the other word-class context rules). OCR English Literature Nov 2021 Paper 1 (Q1, Q4) and AQA GCSE Spanish Jun 2023 reading higher (Q5, Q10, the bold "sin techo" included) became fixtures; `sin_in_prose_is_a_word_not_the_sine_function` failed first.
- **cargo test** 462 passed (the new test); node 48; fixture list 101, sealed.
- **Calibration rc7b:** 243/244 strict, 69/69 test papers, the fixture cohort 865 strict of 1048 (the two new papers add 27 questions, 20 strict); zero changed cards on every paper already there; m3_com's ID mismatch as before.
- **Triage unused-rc7b:** one card changed, AQA Biology Jun 2024 Q7: in "18 min, 14 min 30 s", the "min," before a comma is now plain text (minutes; `\min` was never right there). Two papers lost their cards to the laptop sleeping mid-import (the 20-minute timeout fired on waking); re-run alone (`unused-rc7b-redo`), their cards match w1r4 exactly. Counts as w1r4 otherwise.
- **Subjects v2** (the 65 papers left in `papers/subjects`): no word set as a function anywhere; 5 cards changed, every one a "sin" now prose, among them the three English literature and two Spanish A-level cards on papers that are not fixtures. Paper verdicts as in v1 less the two fixtures.

## Round 5: what the audits did not sample (19 Oct 2026)

Compiling every imported card as a question paper (the worksheet work of 18 Oct) found wrong strict cards that no sampled audit had: on 16, every currency `$` was gone ("Marguerite earns \336 per month"), and 7 kept a page's "Turn over" line. A 43-card audit cannot show that a defect is absent, so the user chose to add checks over every card first, then fix what they found. Runs cardtext1 and cardtext2 compare with topics1. Layout dumps and the audit scripts: `output/fix-log/round5/`.

**Checks** (`scripts/lib/triage-invariants.mjs`; `scripts/card-text-check.mjs`, which `verify.sh` runs on the calibration and triage runs):
- `lost-currency` (fail): outside maths, a `\` before a number or alone in brackets.
- `page-furniture` (fail): a line a paper prints on its pages, not in its questions ("N16611A 3 Turn over", "Turn over ►", "TURN OVER FOR QUESTION 22(c)", "Question 19 continued.", a board's copyright line). Photo credits and "figure removed for copyright" are the question's own.
- `latex-error` (warn): each paper's cards compiled as one question paper, every error given to its question.

Before the fixes: calibration 8 strict and 1 flagged card with a lost currency sign, 3 and 1 with furniture; the holdout 8 and 1, 4 and 10.

**Causes and fixes:**
- **Currency** (`sanitize.rs`). The layout writes a prose `$` as `\$`. The sanitizer's own `balance_math_delimiters` (not validate.rs's, which reads escapes) counted every `$` and, on a line with an odd count, dropped the last: the currency sign. An escaped `$` before an amount or a bracket is now held out of the delimiter repairs and put back after them. A first form, an escape-aware balancer, changed physics '21 Q25's repaired "$90\$%" through `wrap_orphan_latex`'s count over the card, and was withdrawn.
- **The structure gate** (`validate.rs`, `card_structure_errors`) then read the words between two currency signs as a sentence set as maths, and maths after one as outside its delimiters: four cards flagged in cardtext1 (CIE GCSE Nov 2016 Q2, CIE IGCSE Nov 2022 Q4, CIE GCSE Jun 2007 Q2, Edexcel IGCSE Jun 2018 Q4). It masks currency signs before pairing dollars now. Its checks are unchanged.
- **Furniture** (`layout.rs`). The pointer of AQA's "Turn over ►" is "U" in an Arrows1 font: ► from the rendered outline, and the font's only glyph in the corpus (four papers). Read as a letter, it was set as a subscript and the line as maths, `Turn $\mathbf{o}\mathbf{v}\mathbf{e}\mathbf{r}_U$`. A pointer is never a script now. The navigation rule takes "Turn over for Question 22(c)", "Turn over for Section B", and the paper's reference and page number before "Turn over" wherever the page sets them; "Question 19 continued" may end in a full stop.
- `EXTRACTION_CACHE_VERSION` 11 → 12 (`db.rs`).
- **The worksheet** (print only, found by cardtext2's LaTeX check). The repair of flattened powers ("x 2" to "x^2") ran inside figure paths: `run-cardtext2` became `run-cardtext^2` and the paper had no figures. A user whose figure path holds such a pair (named "Albert2", say) got the same. A figure is held out of the text's repairs now (`format_markdown_for_latex`).

**Tests**, each red first: `a_currency_sign_keeps_its_dollar` (sanitize), `cie_s1_2019_dollars_reach_the_card`, `aqas_turn_over_pointer_is_furniture` (on AQA Further Jun 2025, a fixture), `navigation_printed_among_the_questions_is_furniture` (layout, four fixtures), `a_currency_sign_is_no_maths_delimiter_to_the_structure_gate` and `a_figures_path_is_not_repaired_as_text` (validate), and three script tests. No paper was promoted: every fix was shown on a fixture.

**Numbers** (run cardtext2):
- **cargo test:** 517 passed, 4 ignored, with `MERGEMARK_REQUIRE_FIXTURES=1` (518 with the figure-path test, after the chain); script tests 59.
- **Calibration:** 96/96 OK. Historical 243/244 strict, test papers 69/69, zero attempts and tokens. The fixture cohort holds 866 strict of 1048 (865 before: AQA Spanish Jun 2023 Q9 lost its "Turn over for Section B" and its flag). m3_com's ID mismatch as before.
- **Calibration cards changed:** 13, each intended. Nine get their currency signs back (CIE GCSE Nov 2016 Q2, Q5; CIE IGCSE Nov 2022 Q1, Q4, Q9; CIE S1 Jun 2019 Q6; Edexcel-A Economics Jun 2021 Q1, Q6; Edexcel IGCSE Jun 2022 Q13), and four lose a furniture line (Edexcel S1 Nov 2003 Q3, OCR A Chemistry Jun 2022 Q22, Edexcel IGCSE Jun 2022 Q19, AQA Spanish Jun 2023 Q9).
- **Triage unused-cardtext2:** 17 cards changed, each intended. Nine get their currency signs back, in six papers. Edexcel M2 Jan 2003 Q3, Q6 and AQA Further Jun 2023 Q1, Q3–Q7 lose their footer; the footer had stopped Q1's four diagram options from being read as its options A–D, and they are now. Verdicts: PASS 27, REVIEW 5, FLAGGED 38, FAIL 26. WJEC Physics Jun 2017 Unit 5 moves from FLAGGED to FAIL on the new furniture check (its flagged Q2 holds "(1420U50-1A) Turn over." and "© WJEC CBAC Ltd.").
- **Card text:** no lost currency sign in either run; furniture on no strict card (6 flagged holdout cards, 3 papers, below); LaTeX errors on one strict card (Eduqas CS Jun 2023 Q9, below) and one flagged.
- **Targeted audit:** all 51 restored currency signs are printed in their source papers. Each furniture line removed is page furniture in the layout dump, and nothing else left those cards. AQA Further Jun 2023 Q1's page prints four diagrams with a tick box each.

## What is left

On the 96 holdout papers after round 5 (run unused-cardtext2). Round 5 added the furniture row; the others are as after 1.0 W1 round 4 (run unused-w1r4). No holdout paper's card marks differ from its printed total now (87 match; 9 print no total the triage reads). The papers this table named before for marks over or under their totals, for render errors and for no cards all became fixtures in rounds 2 and 3, so they are no longer counted here.

| remaining hard finding | papers | cards | cause |
|---|---|---|---|
| unidentified glyph | 24 | 35, all flagged | symbol-font glyphs no fixture established (each is `�`, never a guess): symbols drawn as curves (VectorOutline) and font families of one or two papers each (Advent variants, MathExtn, NewMathExtn, CIDFont) |
| page furniture in the card | 3 | 6, all flagged | AQA-Old Physics Jun 2010 and Jun 2012 "Turn over �" (the pointer's glyph is not established); WJEC Physics Jun 2017 Unit 5 Q2 "(1420U50-1A) Turn over.", "© WJEC CBAC Ltd." |
| marks tags exceed the card's marks | 1 | 1, flagged | 06_community_pmt_pack Q9 (48 vs 7). Holdout, not investigated |
| a question with no card | 2 | | Biology OCR-A Nov 2021 Q14; WJEC Physics Jun 2017 Unit 5 Q1, a practical task with a placeholder card, a quarantined card and 42% of its words in the cards. Not debugged |

Known gaps outside these numbers:
- Found by round 5, for the next round (holdout, strict): Edexcel Jun 2022 Statistics Q5 sets the bold "a" of "Turn over for a spare diagram" as `$\mathbf{a}$`; AQA Further Jun 2023 Q1's "Tick (✓) one box" loses its tick. On the worksheet, Eduqas CS Jun 2023 Q9's cipher text "Epksvmxlq\Xiwxmrk" is read as a command, and its second half is not printed. Cards imported before round 5 keep their text until the paper is imported again (the cache version is bumped, so a re-import reads it afresh).
- Exports only (worksheet and flashcard files): the repair of flattened powers also sets a name's digit as a power in text ("NHE3", a protein, as NHE³).
- Scanned papers are imported but their text needs a person (cluster 5's audit). The macOS (Vision) backend first ran on 10 Oct 2026, on the user's Mac, and passed (`docs/MACOS_TEST.md`). On GitHub's macOS runner, a virtual Mac, Vision's reading of a whole page dropped question numbers standing alone in the margin. The margin is now read again by itself, and the numbers the page's reading lacks are added: only "3." or "(3)" forms, level with a line of the text (1.0 release dry run, `docs/RELEASE_1_0_PLAN.md`). The Linux (Tesseract) backend is untested at run time: Tesseract is not installed on this machine. With no engine, a scan is reported as not transcribed, never sent anywhere.
- Mark schemes are not imported in 1.0 (cut in W4 step 2).
- The CIE M2 rotation arrow and its "5 rad s⁻¹" label lie 25pt beside the drawing and are not joined to its crop (the label's text is still on the card).
- Single-part Edexcel questions now carry their footer allocation as a tag; cards imported before this run do not.
- The audit-pack page picker sometimes attaches the wrong page. One cause, found and fixed in round 2: `pdftotext` splits its whole-file output at form feeds, and some pages carry a form feed in their text, so its index ran ahead of the PDF's pages. The picker now reads each page by itself.
  - The triage's page count (`stats.pages`, characters per page) still comes from that split, which also counts the empty text after the last form feed. It is left as it is so that runs stay comparable.
- A superscript set over a subscript of several letters, or inside an exponent, lands on a line of its own:
  - physics '20 Q10 "c²ᵣₘₛ" (flagged);
  - mp1_t Q10 "x² − 4x + 5" read as "x − 4x + 5" with a lone "2": fixed in 1.0 W1 round 4 (another cause than physics '20's).

  physics '20 is not debugged. Until cluster 9, the sanitizer deleted the lone "2" and the cards looked clean.
- Found by 1.0 W1 round 3's targeted audit: a graph printed on graph paper is taken for graph paper to draw on (Edexcel GCSE Physics Jun 2024 Q4's Figure 9, flagged: no image, its labels withheld, one now in the text). Its three strict cards (OCR A Physics AS Jun 2023 Q24, OCR B Physics AS Jun 2018 Q16's wire X, Edexcel GCSE Jun 2022 Q28's 4x) are fixed in round 4.
- Found by 1.0 W1 round 4's targeted audit, older than it (fixtures, strict; not debugged):
  - OCR A Chemistry Jun 2017 Q17's benzoic acid is cut at its crop's left edge;
  - Edexcel Chemistry Jun 2024 P3 Q7's reaction scheme is cut into two overlapping crops, the second through the word "bromocyclohexane", and its mechanism structures are cut at their bottom;
  - OCR A Physics Jun 2019 Q5's road (sections A to D) is found only in part.

  Cosmetic, from round 4: OCR A Physics AS Jun 2023 Q24's side view takes in the first letter of "Not to scale" at its edge; Q7's second crop starts through the "Step 2" label its first crop holds whole.
- Found by the w1r2 blinded audit, on flagged cards, for the next round:
  - CIE Nov 2003 P2 Q1 (holdout): the modulus bars of |8 − 3x| < 2 are unidentified glyphs, set on a line of their own, so the inequality reads "8 − 3x < 2";
  - m3_centre_of_mass (fixture, all its cards flagged): the worksheet prints each answer in a box ("k = 6", "h = 5r") beside a handwritten worked solution, and the cards carry both, the solutions as crops.
- Found by the end-to-end run of 11 Oct 2026, for 1.0.1 (fixture, strict, cosmetic): Edexcel Further Jun 2025 Q2 sets its given Taylor-series formula inside a large square bracket built from pieces. The pieces are dropped but one, which becomes a line of its own, `$\text{⎡}$`, between "is given by" and the formula. The formula itself reads whole.
- The text-layer carve, used only when a question has no layout body, still drops every line that holds only a number (its page-number rule cannot tell a page number from an option without geometry).
- Two flagged holdout cards end on what may be a page number (OCR B Physics Jun 2024 Q2 "6", WJEC Physics Jun 2017 Q2 "3"); OCR A's is handled (cluster 9).
- Axis scales of drawn graphs and grids appear as lines of numbers in the card text, as their titles already did, except on graph paper drawn as one path (cluster 14).
- The six wrong strict cards the cluster 10 audit found are fixed (round 3), and so are the six that round 3's audits found after them, in 1.0 W1 round 1 (its section above): Edexcel M2 Jan 2009 Q2, WJEC Physics Jun 2022 U3 Q2, Eduqas CS Jun 2023 Q7, Edexcel-A Economics Jun 2021 Q8, CIE S1 Jun 2019 Q2 and Edexcel C4 Jan 2006 Q2. *(This list still called them open until 1.0 W1 round 4.)*
- *(Corrected by the 1.0 plan, W0.)* The tests that read papers from the repository root were repointed at `papers/used/` in round 3; the one real orphan (`doc_map.rs`, `'23 edexcel.pdf`, a paper nowhere in the repo) is deleted. A test whose paper is missing now fails under `MERGEMARK_REQUIRE_FIXTURES=1`, which CI and `scripts/verify.sh` set; the papers the tests read are committed encrypted (`src-tauri/fixtures/corpus/`).
- Monotype Symbol glyph ids are read in the installed font's order, checked by advance. A subset that renumbered its glyphs would not keep that order, and the advance cannot tell apart symbols of equal width. Of the 34 SymbolMT programs in the fixtures, only one did (2 glyphs), and its ids fall outside those read this way.

## Files

Round 1 pipeline: `src-tauri/src/layout.rs`, `deterministic.rs`, `sanitize.rs`, `pdf_render.rs`, `pipeline.rs`, `doc_map.rs` (fixture path), `ocr.rs` (new), `lib.rs`, `bin/e2e_import.rs` (`--dump-layout` developer view), `Cargo.toml` (Windows `windows` features). Fixtures: 16 papers moved from `papers/unused/` to `papers/used/`. README updated for local OCR.

Round 2:
- **Pipeline:**
  - `layout.rs` (clusters 6–10);
  - `deterministic.rs`, `validate.rs`, `sanitize.rs`, `pipeline.rs`;
  - `commands.rs` (offline commands and import tests);
  - `db.rs` (`EXTRACTION_CACHE_VERSION` 5);
  - `ocr.rs` (three backends);
  - `bin/e2e_import.rs` (`choiceGroups` in the certification);
  - `Cargo.toml` and `Cargo.lock` (macOS-only `objc2` and `objc2-foundation`, both already locked), `tauri.conf.json`.
  - The seam session's refactor of `pipeline.rs`, `deterministic.rs` and `validate.rs` is in the same tree (`output/fix-log/seam/`).
- **Scripts:**
  - `scripts/lib/triage-invariants.mjs` (choices, EITHER/OR) and its new test file;
  - `scripts/build-audit-pack.mjs` (fixtures read from `papers/used/`, `--ids` for targeted packs, the page-count check).
- **Fixtures:** 26 more papers moved to `papers/used/` (65 in all, 126 question papers left in `papers/unused/`), registered in `scripts/lib/zero-cost-accounting.mjs` and `scripts/fixtures/source-expected-ids.json`. README updated for the three OCR engines.
- **Run outputs** (gitignored):
  - `output/triage/run-unused-c5b` … `run-unused-c11` and `run-unused-seam`;
  - calibration `output/zero-cost-orchestration/c-calibration/run-c5` … `run-c11`;
  - snapshots `output/fix-log/snap-c5` … `snap-c11` and `snap-seam`;
  - tools in `output/fix-log/`: `compare.mjs`, `trajectory.mjs`, `card-changes.mjs`, `bare-numbers.mjs`, `cal-results.mjs`, `inked-spaces.py`, `blind.mjs` and the glyph tools.

Round 3:
- **Pipeline:** `layout.rs` (`build_fractions` with `same_line` and `touches_word`, cluster 12; `figure_regions` and `is_graph_paper`, cluster 14; `build_layout_map`'s `end_y`, cluster 13), `commands.rs` (the back-page import test), `db.rs` (`EXTRACTION_CACHE_VERSION` 6).
- **Fixtures:** 3 more papers moved to `papers/used/` (68 in all): OCR Further Jun 2023, CIE P2 Jun 2017, OCR MEI Further Jun 2019, registered as above. 123 question papers are left in `papers/unused/`.
- **Run outputs** (gitignored): triage `run-unused-c12`, `c12b`, `c12d`, `c14`, `c13`; calibration `run-c12` … `run-c13`; snapshots `snap-c12`, `snap-c13`, `snap-c14`; review diffs and specs `output/fix-log/review-c12.diff`, `review-c13c14.diff`, `spec-c12.md`, `spec-c13c14.md`; the stopped run c12c in `output/fix-log/aborted/`.
