# Card format for 1.0: the plan and its record

> **This is the active work.** The task is [`CARD_FORMAT_FIX_PROMPT.md`](CARD_FORMAT_FIX_PROMPT.md) (its rules, order and finish line are not repeated here). This file records what was found, fixed and measured. Re-read it after every context compaction.
> Branch: `card-format-1.0`. Nothing is pushed.

## Why

The first blind audit on papers no fix round had seen (run `fresh1`, 23 Dec 2026, 77 papers, 825 cards, 60 judged twice) gave each reader 5 CLEAN, 35 MINOR and 20 MAJOR. 8 of the 36 unflagged cards were MAJOR. All 23 faults below block 1.0. The full report is `output/triage/run-fresh1/AUDIT_REPORT.md` (not in git; what matters is copied here).

## Where things stand

*Updated 23 Dec 2026.*

- [x] Stage 1, app display: faults 1–7 and 24–29 (code done; its verify chain runs with the first import round)
- [ ] Stage 2, import faults that can mislead: 8–17
- [ ] Stage 3, import faults that only look wrong: 18–21, then 23 and 22 (last, a commit each)
- [ ] Audit 1 (60+ new papers)
- [ ] Audit 2 (60+ more new papers)

## The faults

Counts are cards of the 825 in `run-fresh1`; "n/c" is not counted. Status: open, fixed (with its test), or listed under "Can't be read reliably".

| # | Fault | Cards | Status | Cause | Fix | Test |
|---|---|---|---|---|---|---|
| 1 | Options after E folded into E; letters that label rows read as options | 10 | fixed | `preprocess-mcq.ts` knew A–E and one list per card | A line parser reads any number of lists, letters A–Z, and refuses row labels and match-ups | `preprocess-mcq.test.mjs` |
| 2 | Gaps to fill in are hidden | 30 | fixed | `stripAnswerSpaces` removed every dotted run | `answer-gaps.ts`: a line of nothing but answer space is left off, any other gap stays at one length | `answer-gaps.test.mjs` |
| 3 | "Your answer" inside the last option | 99 | fixed on screen; the import still stores it | OCR's answer box label follows option D | `answer-gaps.ts` leaves the label off | `answer-gaps.test.mjs` |
| 4 | A mark tag inside the last option | 19 | fixed | Lines after D were joined to it | The option list ends at a mark tag, part label or table | `preprocess-mcq.test.mjs` |
| 5 | The first "(a)" dropped when a question has options | 11 | fixed | The stem's label was trimmed as if it were an option letter | Nothing before the list is touched | `preprocess-mcq.test.mjs` |
| 6 | Backticks around code words | 14 | fixed | The typography plugin prints them | `ExamMarkdownRenderer.tsx` turns them off | by eye (card pictures) |
| 7 | Table headers in capitals ("PH", "CM³") | 56 | fixed | `uppercase` on the `th` class | Class removed | by eye (card pictures) |
| 8 | A printed source missing, or joined to the card before (bound-in source booklets too) | n/c | open | | | |
| 9 | Reaction arrows → ⇌ dropped | 9 | open | | | |
| 10 | Raised decimal point 2·5 set as a multiplication dot | 6 | open | | | |
| 11 | Word banks and match-up tasks lose their layout | n/c | open | | | |
| 12 | A grid or axes to draw on is missing | n/c | open | | | |
| 13 | Own heading missing (set text), or the next question's added | n/c | open | | | |
| 14 | The card records 0 marks | 58 | open | | | |
| 15 | Two tables merged into one | n/c | open | | | |
| 16 | The card stops early, or is raw page text | 8 raw | open | | | |
| 17 | An answer the paper fills in as an example is missing | n/c | open | | | |
| 18 | The table header row is empty | 55 | open | | | |
| 19 | The tick symbol is lost: "Tick ( ) one box" | 21 | open | | | |
| 20 | Page footers or the copyright notice on the card | 20 + 12 | open | | | |
| 21 | A label or axis cut off a picture | n/c | open | | | |
| 22 | Bold and italics that carry meaning are lost | ~all | open | | | |
| 23 | Lines break in the middle of a sentence | 441 | open | | | |

Found while fixing the 23, and treated the same way (cards of the 4,191 in the four baselines):

| # | Fault | Cards | Status | Cause | Fix | Test |
|---|---|---|---|---|---|---|
| 24 | Negative numbers in neighbouring table cells garbled on screen (`^{-2}$$`) | 23+ | fixed | `healFracturedMath` paired a `$` with one in the next cell | It works on paired spans, cell by cell | `preprocess-exam-markdown.test.mjs` |
| 25 | LaTeX shown as text after other maths (`\text{dm}$^{-3}$`) | 87 | fixed | The same repair crossed from one span to the next | As 24 | `preprocess-exam-markdown.test.mjs` |
| 26 | "lines 10–14" shown as a power of ten | n/c | fixed | "10-15" was read as 10⁻¹⁵ anywhere | Only after a multiplication sign | `preprocess-exam-markdown.test.mjs` |
| 27 | A modulus equation, \|z − 3\| = 4\|z + 1\|, shown as a table | 2 | fixed | One line in bars was taken for a table row | A row needs another row beside it | `preprocess-exam-markdown.test.mjs` |
| 28 | A sentence with "=" set as display maths; vectors split out of their sentence | n/c | fixed | Loose rules in `preprocess-math.ts` | Prose is never wrapped; a matrix is displayed only alone on its line | `preprocess-exam-markdown.test.mjs` |
| 29 | Picture options whose letters are printed below them paired with the next picture | 7 | fixed | The letter was assumed to come first | The order is read from the list's first line | `preprocess-mcq.test.mjs` |
| 30 | An option's letter in the middle of, or after, its text | 5+ | open | import | | |
| 31 | A gap drawn as a rule is lost ("by the process of .") | n/c | open | import | | |
| 32 | "Which row of the table": the options lose the table (its header alone, then "A yes yes") | n/c | open | import | | |
| 33 | A hyphen after a Greek letter set as a minus ("β − particle") | n/c | open | import | | |
| 34 | Nuclide notation comes apart (¹³¹I, then 53 on its own line) | n/c | open | import | | |

The checks for 1–5, 24 and 25 are `displayFindings` in `scripts/lib/triage-invariants.mjs`: they compare what the app shows with what the card stores, for every card of a run. `scripts/display-text.mjs` records the shown text of whole runs and compares two recordings. Over the 4,191 baseline cards the checks find two, both explained (an answer line of units, and a full stop inside the maths of a gap).

### The judged MAJOR cards (22, for either reader)

Business_AL_Edexcel_P1_2019-q2, Economics_GCSE_CIE_P2_2022-q1, Sociology_AL_OCR_P1_2023-q2 (8); Chemistry_AL_OCRB_P1_Jun2022-q5 (9); Maths_GCSE_Eduqas_C1F_Jun2023-q16 (10, one reader); French_GCSE_Edexcel_3H_2023-q6 (1); ComputerScience_AL_CIE_P4_Nov2020-q1 (1, 12); ComputerScience_GCSE_CIE_P1_2023-q4 (2, 11, 16); ComputerScience_GCSE_Eduqas_C1_2024-q9 (2, 11); Biology_GCSE_OCRB_P4H_Jun2023-q4 (11); Spanish_GCSE_Edexcel_3H_2019-q6 (11, one reader); Chemistry_GCSE_WJEC_U1F_Jun2022-q7 (12, 20); Economics_GCSE_EdexcelIGCSE_P1_Jan2023-q3 (12, 5, one reader); EnglishLit_AL_CIE_P1_2022-q7, EnglishLit_GCSE_EdexcelIGCSE_P2_2022-q5, EnglishLang_GCSE_CIE_P2_2022-q2 (13); EnglishLang_AL_Eduqas_C1_2022-q3, ReligiousStudies_AL_OCR_P1_2023-q4 (14, the second one reader); Economics_AL_Eduqas_C2_2022-q2, EnglishLang_GCSE_WJEC_U3_2019-q5 (16); ComputerScience_AL_OCR_P1_2022-q2 (15, 6); Physics_GCSE_CIE_P3_Jun2023-q12 (17, 20).

Other places fault 8 was seen: Economics_AL_EdexcelB_P2_2023; the source booklets bound into Politics_AL_Edexcel_P2_2024, Business_GCSE_Edexcel_P2_2023 and History_GCSE_Edexcel_P3_2022; Law_AL_OCR_P1_2023 Q5 and Q6 lost their scenario and Q7 holds the one for Q8 and Q9; Spanish_AL_CIE_8022_P2_2024 Q6 and Q14 hold the texts of the groups after them. Fault 9: Chemistry_AL_OCRB_P1_Jun2022 Q5, 10, 21, 26, 27, 29, 31, 32, 34.

## Can't be read reliably

Cases shown as one whole picture, or flagged, because their text cannot be rebuilt with certainty. None yet.

## Baselines

| | |
|---|---|
| Calibration | `output/zero-cost-orchestration/c-calibration/run-cardtext2`: 96/96 OK, historical 243/244 strict, test papers 69/69, zero attempts; fixture cohort 866 of 1048 strict |
| Triage of `papers/unused` | `output/triage/run-unused-cardtext2`: PASS 27, REVIEW 5, FLAGGED 38, FAIL 26 |
| Fresh papers | `output/triage/run-fresh1`: 825 cards, 546 unflagged (66%); PASS 8, REVIEW 4, FLAGGED 32, FAIL 33 |
| Topics | `output/topic-eval/shipped.md` |
| cargo test | 518 passing |
| First audit | each reader 20 MAJOR, 35 MINOR, 5 CLEAN of 60; unflagged 8 of 36 MAJOR |

## How to work here

- `src-tauri/target` may be held by a development run of the app. Build elsewhere: `CARGO_TARGET_DIR` set to a short folder.
- `e2e_import` is run from `src-tauri/`.
- Compare runs with `node scripts/card-changes.mjs <run A> <run B>`.

## Rounds

None yet.
