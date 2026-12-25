# Card format for 1.0: the plan and its record

> **This is the active work.** The task is [`CARD_FORMAT_FIX_PROMPT.md`](CARD_FORMAT_FIX_PROMPT.md) (its rules, order and finish line are not repeated here). This file records what was found, fixed and measured. Re-read it after every context compaction.
> Branch: `card-format-1.0`. Nothing is pushed.

## Why

The first blind audit on papers no fix round had seen (run `fresh1`, 23 Dec 2026, 77 papers, 825 cards, 60 judged twice) gave each reader 5 CLEAN, 35 MINOR and 20 MAJOR. 8 of the 36 unflagged cards were MAJOR. All 23 faults below block 1.0. The full report is `output/triage/run-fresh1/AUDIT_REPORT.md` (not in git; what matters is copied here).

## Where things stand

*Updated 25 Dec 2026.*

- [x] Stage 1, app display: faults 1–7 and 24–29 (code done; its verify chain runs with the first import round)
- [x] Stage 2, import faults that can mislead: 8–17 (code done)
- [x] Stage 3, import faults that only look wrong: 18–21, then 23 and 22 (code done)
- [x] Round 1: code review, verify chain, new import of the fresh papers
- [x] Audit 1 (70 new papers): **not passed**, 38 CLEAN of 60 for each reader (see "Audits")
- [x] Round 2: what was found after round 1, what audit 1 found, and what was found on the way (70–123)
- [x] Round 3: what three trial readings of 120 cards found (124–168)
- [x] After round 3: two faults of plays and poems seen in the open app (169, 170), fixed as asked on 25 Dec 2026
- [ ] Audit 2 (72 more new papers, in `papers/audit-3`): **not run**. The work was stopped after round 3, as asked on 25 Dec 2026
- [ ] A second audit in a row that passes, on papers of its own

## The faults

Counts are cards of the 825 in `run-fresh1`; "n/c" is not counted. Status: open, fixed (with its test), or listed under "Can't be read reliably".

| # | Fault | Cards | Status | Cause | Fix | Test |
|---|---|---|---|---|---|---|
| 1 | Options after E folded into E; letters that label rows read as options | 10 | fixed | `preprocess-mcq.ts` knew A–E and one list per card | A line parser reads any number of lists, letters A–Z, and refuses row labels and match-ups | `preprocess-mcq.test.mjs` |
| 2 | Gaps to fill in are hidden | 30 | fixed | `stripAnswerSpaces` removed every dotted run | `answer-gaps.ts`: a line of nothing but answer space is left off, any other gap stays at one length | `answer-gaps.test.mjs` |
| 3 | "Your answer" inside the last option | 99 | fixed | OCR's answer box label follows option D | `answer-gaps.ts` leaves the label off old cards; the import no longer stores it | `answer-gaps.test.mjs`; `card_format_tests`: Chemistry OCR B; `triage-invariants` (answer-label) |
| 4 | A mark tag inside the last option | 19 | fixed | Lines after D were joined to it | The option list ends at a mark tag, part label or table | `preprocess-mcq.test.mjs` |
| 5 | The first "(a)" dropped when a question has options | 11 | fixed | The stem's label was trimmed as if it were an option letter | Nothing before the list is touched | `preprocess-mcq.test.mjs` |
| 6 | Backticks around code words | 14 | fixed | The typography plugin prints them | `ExamMarkdownRenderer.tsx` turns them off | `card-render.test.mjs` |
| 7 | Table headers in capitals ("PH", "CM³") | 56 | fixed | `uppercase` on the `th` class | Class removed | `card-render.test.mjs` |
| 8 | A printed source missing, or joined to the card before (bound-in source booklets too) | n/c | fixed | A question owned every line up to the next number, so a source printed before its number went to the card above; bound-in booklets were read as pages of the last question | `openings.rs`: what stands between two questions is read (title, source, scenario, instruction) and goes to the question it is printed for, or to each one it is shared by; booklet pages go to the questions that name their sources | `layout_format_tests`; `card_format_tests`: Law OCR, History and Politics Edexcel, Economics Edexcel B |
| 9 | Reaction arrows → ⇌ dropped | 9 | fixed | The arrows are drawn as lines (OCR B), or come from symbol fonts whose codes were not known | `add_vector_arrows`, the dingbat table, arrows of Word's symbol font | `card_format_tests`: Chemistry OCR B, WJEC; `layout_format_tests` |
| 10 | Raised decimal point 2·5 set as a multiplication dot | 6 | fixed | A middle dot was always read as multiplication | A raised dot between two digits is a decimal point | `layout_format_tests`; `triage-invariants` (raised-point) |
| 11 | Word banks and match-up tasks lose their layout | n/c | fixed | Boxes in columns were read as loose lines | A match-up is shown as one picture with its headings; a word bank stays a row of terms, wrapped ones whole | `layout_format_tests`; `card_format_tests`: Biology OCR B, CS CIE, CS Eduqas |
| 12 | A grid or axes to draw on is missing | n/c | fixed | A blank grid was always taken for answer space | A question that asks for something to be drawn keeps its grid or axes, with their scales | `card_format_tests`: Economics Edexcel IGCSE, Chemistry WJEC, CS CIE |
| 13 | Own heading missing (set text), or the next question's added | n/c | fixed | As 8 | As 8: headings of set texts, sections and choices go to the question below them, titles that start with "A" too | `layout_format_tests`; `card_format_tests`: English Literature CIE, Eduqas; French Edexcel; `triage-invariants` (ends-in-choice) |
| 14 | The card records 0 marks | 58 | fixed | Marks printed away from the question: for a section, for a whole answer, on the front page, as "[40]*" or "[4+4]" | `plain_allocations`, `share_marks`, `drop_group_totals` | `layout_format_tests`; a test in `deterministic.rs`; `card_format_tests`: English Literature Eduqas, WJEC Language; the no-marks check |
| 15 | Two tables merged into one | n/c | fixed | Two grids close together shared their lines | Each grid keeps its own rows; one-row grids no longer join the next | `layout_format_tests`; `card_format_tests`: CS Eduqas |
| 16 | The card stops early, or is raw page text | 8 raw | fixed | Numbers in the text ("A1", part numbers past nine, a line number) were taken for the next question; pages whose layout failed fell back to raw text | Question numbers are told by their column and type; parts past nine; the fallback is gone from every paper it was seen on | `card_format_tests`: WJEC Language, Economics Eduqas, Business AQA |
| 17 | An answer the paper fills in as an example is missing | n/c | fixed | Anything written on an answer line was left out | `show_example_answers`: a cross in one of several boxes, or a word written over an answer line, is shown in its example | `layout_format_tests` |
| 18 | The table header row is empty | 55 | fixed | The first row was only a header when it was ruled off | `names_columns`: a first row of words over values is the header. A table with its headings down the side keeps none, and the app shows no empty row | `layout_format_tests`; `preprocess-exam-markdown.test.mjs`; `triage-invariants` (heading-row) |
| 19 | The tick symbol is lost: "Tick ( ) one box" | 21 | fixed | The tick comes from a dingbat font, is drawn, or is a root sign in WJEC's tick font | The dingbat table by font and code; a root with nothing under it, or of a tick font, is a tick | `card_format_tests`: CS CIE, Biology OCR B; `layout_format_tests`; `triage-invariants` (lost-tick) |
| 20 | Page footers or the copyright notice on the card | 20 + 12 | fixed | Notices and footers set in the question's own column | Notices are told by what they say and where they stand | `card_format_tests`: Physics CIE, Chemistry WJEC; `triage-invariants` (page-furniture, notice) |
| 21 | A label or axis cut off a picture | n/c | fixed | A picture was cut at its strokes | `figure_crop_rect` takes in axis names, scales, keys, corner letters and pointers' labels, and never cuts a letter | `card_format_tests`; `layout_format_tests` (names under drawings, keys) |
| 22 | Bold and italics that carry meaning are lost | ~all | fixed | The type of each word was thrown away | `emphasis.rs`, the last step of the import: words in bold or italics that differ from their paragraph are marked again. A question's own heading and totals stay plain | `card_format_tests`; tests in `emphasis.rs` |
| 23 | Lines break in the middle of a sentence | 441 | fixed | The paper's line breaks were kept | `flow.rs`: a line runs on when it stands in its paragraph's column and was full. Verse, lists, code and texts with counted lines keep their breaks | `layout_format_tests`; `card_format_tests`; `triage-invariants` (broken-line) |

Found while fixing the 23, and treated the same way (cards of the 4,191 in the four baselines):

| # | Fault | Cards | Status | Cause | Fix | Test |
|---|---|---|---|---|---|---|
| 24 | Negative numbers in neighbouring table cells garbled on screen (`^{-2}$$`) | 23+ | fixed | `healFracturedMath` paired a `$` with one in the next cell | It works on paired spans, cell by cell | `preprocess-exam-markdown.test.mjs` |
| 25 | LaTeX shown as text after other maths (`\text{dm}$^{-3}$`) | 87 | fixed | The same repair crossed from one span to the next | As 24 | `preprocess-exam-markdown.test.mjs` |
| 26 | "lines 10–14" shown as a power of ten | n/c | fixed | "10-15" was read as 10⁻¹⁵ anywhere | Only after a multiplication sign | `preprocess-exam-markdown.test.mjs` |
| 27 | A modulus equation, \|z − 3\| = 4\|z + 1\|, shown as a table | 2 | fixed | One line in bars was taken for a table row | A row needs another row beside it | `preprocess-exam-markdown.test.mjs` |
| 28 | A sentence with "=" set as display maths; vectors split out of their sentence | n/c | fixed | Loose rules in `preprocess-math.ts` | Prose is never wrapped; a matrix is displayed only alone on its line | `preprocess-exam-markdown.test.mjs` |
| 29 | Picture options whose letters are printed below them paired with the next picture | 7 | fixed | The letter was assumed to come first | The order is read from the list's first line | `preprocess-mcq.test.mjs` |
| 30 | An option's letter in the middle of, or after, its text | 5+ | fixed | import: the letter stands on a baseline of its own | A letter level with its option opens it | `card_format_tests`: Economics CIE; `triage-invariants` (missing-option, equal-options) |
| 31 | A gap drawn as a rule is lost ("by the process of .") | n/c | fixed | import: only typed dots were gaps | `ruled_gaps`: a rule or a box drawn inside a sentence is a gap | `card_format_tests`: Maths and Chemistry AQA; `triage-invariants` (empty-gap, nothing-to-complete) |
| 32 | "Which row of the table": the options lose the table (its header alone, then "A yes yes") | n/c | fixed | import: the option list took the rows and left the header | Each option carries its headings ("consumer 1: 2; consumer 2: 5") | `layout_format_tests`; `card_format_tests`: Economics CIE |
| 33 | A hyphen after a Greek letter set as a minus ("β − particle") | n/c | fixed | import: a hyphen beside a Greek letter counted as maths | A hyphen between a letter and a word stays a hyphen | `layout_format_tests`; `triage-invariants` (words-subtracted) |
| 34 | Nuclide notation comes apart (¹³¹I, then 53 on its own line) | n/c | fixed | import: the two numbers are of different sizes and offsets | `numbers_symbol`: raised and lowered numbers before an element belong to it | `layout_format_tests`; `card_format_tests`: Chemistry OCR A; `triage-invariants` (loose-script) |

Found on the way in the import, fixed by the same rules (no counts: most were seen on one to ten papers):

| # | Fault | Fix |
|---|---|---|
| 35 | Roots, vectors, inequality signs and equals signs drawn as strokes are lost | `add_vector_equals`, `add_vector_inequalities`, the vector rules of radicals and overlines |
| 36 | Every code after an inline image goes unread, so fraction bars and letters are lost (older CIE papers) | `without_inline_images` |
| 37 | Greek letters converted to outlines are lost or shown as � (AQA physics) | `outlines.rs` compares the outline with Symbol's own; no match, no letter |
| 38 | Italics whose font name does not say so are read as upright, so variables are words | `recognise_italics`, `share_italics` |
| 39 | Molecules drawn atom by atom come out as rows of letters | `drawn_structures` shows them as pictures |
| 40 | Charts printed sideways are shown sideways, or read as text | `turned_print`, `turned_lines` |
| 41 | A play's or an article's line numbers stand in the middle of its sentences | `take_line_numbers`, `name_paragraphs`: kept in front of their line |
| 42 | Bars over Boolean letters are lost, so two options read alike | `read_boolean_algebra` |
| 43 | A brace, a tall bracket or a root's bar comes apart (⎧, ⎝) | `close_tall_braces`, `rows_before_brace`, `level_brackets`, `bracket_after` |
| 44 | An empty box to fill with a power is lost ("6³ × 6⁴ = 6□") | `add_power_boxes` |
| 45 | The bar of a mean is lost or read as a fraction's | `raise_hyphen_bars`, `build_inner_means`; a dash between two numbers as a fraction's bar: `rule_dash_bars` |
| 46 | Options that are pictures stand after the list, without their letters | Each picture is set in its option, whatever side its letter is on |
| 47 | Names, letters and keys of drawings side by side are loose in the text | `drawing_labels`, `lettered_drawings`, `chart_keys` |
| 48 | Shapes on squared paper are taken for answer space | A grid with a few lettered shapes on it is a picture |
| 49 | Text in a column beside a figure is taken for the figure's labels | `part_columns` |
| 50 | "Question 4" and similar openings of a sentence are stripped | `sanitize_placed_content`: of text placed by its position only the question's own number is taken off |
| 51 | Small or flat drawings are left out by the size rule: a carbon chain, a light detector, small pictures at the head of a table's columns | `stray_drawings`, `picture_grids` |
| 52 | Boxes joined by arrows, a flow chart down a column, a Punnett square, a scale in its frame come out as loose words | `leads_across`, the chain and `pointed` rules of `figure_regions`: each is one picture |
| 53 | Empty boxes to fill in are missing | `asks_to_fill_boxes`: they are shown where the question asks for them |
| 54 | A line of a program that ends in a gap ("RETURN ......") is taken for an answer line | Code that starts with a word is kept |
| 55 | Edexcel's star before a number ("*15") leaves the number on the card | The number goes, and since round 3 the star with it (125) |
| 56 | A bracket that stands past the end of its fraction's bar falls on a line of its own; the left side of a word equation set on two lines comes apart | `build_fractions` takes the bracket in; `join_two_line_sides` |
| 57 | Directions about the answer document ("save this document at regular intervals") stand on the card | `openings.rs` |
| 58 | A sign of a font whose names were taken out is read as another letter ("˲" for a root, on an unflagged card) | `cid_font`: where nothing says what a glyph is, the card shows � and is flagged |
| 59 | A gap printed alone on the next line is lost ("the process is" and no more) | `gap_on_next_line` |
| 60 | An inequality, a formula or a sum to complete is left out as answer space ("…… ≤ l < ……", "C_ H_ O_", boxes with signs between them) | `BOUNDS_RE`, `add_script_blanks`, `completion_tasks` |
| 61 | A table to fill in that prints nothing but its row names is left out | `names_only` |
| 62 | The degree ring, ∆, ⏐, ⟨ ⟩, ½ and the standard-state sign show as an odd sign or not at all | The sign table of `layout.rs`, `raise_ring_degrees` |
| 63 | A dollar sign inside maths breaks the maths on screen | `amounts_as_text` |
| 64 | A table whose borders are drawn as hairline pictures comes out as loose lines | An upright hairline picture counts as a border |
| 65 | A row of boxes to put steps in order is missing | `row_of_boxes` |
| 66 | A table to fill in with its names in the last column, or with one empty row under its headings, is left out | `names_only`, `headings_only` |
| 67 | An interval, a configuration or a pair of coordinates to complete, and gaps typed as underscores, are left out | `to_complete`, `add_script_blanks` |
| 68 | Two powers with an italic letter between them run together ("12x³y²" read "12x³ ²y", on an unflagged card) | Powers are parted by the letter that stands between them |
| 69 | The space between groups of digits in maths is lost on screen ("10000 m²", "0.11010010101₂") | `space_digits`; a gap too thin for a word space ("2 869 673" set 0.12 em apart): `digit_group_spaces` |

Tests: 35, 36, 38–45, 47–49 and 51–69 in `layout_format_tests` or the tests of `layout.rs`; 37 in `outlines.rs`; 46 in `card_format_tests` and `pipeline.rs`; 50 and 55 in `sanitize.rs`.

Found by audit 1 (A), or while fixing what it found, and fixed in round 2:

| # | Audit | Fault | Fix |
|---|---|---|---|
| 70 | A | Questions numbered in two boxes ("2 0") run together into one card, and an extract on the facing page is on the wrong one (English Literature WJEC Unit 2) | `join_boxed_pairs`; `give_facing_pages` |
| 71 | A | The contents list of a paper is read as its questions (History Edexcel IGCSE P1 Jun 2025) | Entries of a list that end in page numbers head no question |
| 72 | A | Barcodes set in a font of their own come out as rows of � | `font_barcodes` |
| 73 | A | The dots between the first and the last words of a quotation, and small drawn signs in a sentence, are shown as � (English Language CIE) | Dots by their outline; a picture sign goes to its picture (`take_picture_signs`) |
| 74 | A | A reaction scheme between a sentence and its caption loses its arrow and what stands over it | `captioned_schemes`: one picture |
| 75 | A | What stands over or under an equation's arrow is on a line of its own | `label_arrows` |
| 76 | A | The key to a transcript is loose lines, and "(3)", a pause of three seconds, is taken for three marks | `table_of_signs`; in a transcript only a bracket alone on its line is an allocation |
| 77 | A | The names over and beside a table (a pay-off matrix, a genetic diagram, "Employee" over the numbers) are loose in the text | `title_tables`, `head_tables`; the app joins the cells they span (`remark-table-spans.ts`) |
| 78 | A | A cell blacked out reads as empty | It is shown filled |
| 79 | A | Boxes to tick beside two answers in a row are missing | `show_choice_boxes` |
| 80 | A | Words in maths have no space round them on screen; one amount of money is in the maths type and the next is not | `remark-words-in-math.ts`; a sum of money or a range is text |
| 81 | A | The instruction a section prints for its one task, with its number of words, is left out (Spanish CIE P3) | `openings.rs`: an instruction for each of the tasks under it is kept |
| 82 | A | The letters a part asks about ("Identify the stages shown by: P … Q … R …") are left out with their answer lines | `asked_letters` |
| 83 | A | A bar chart of solid bars comes out as its loose numbers | `holds_bars` |
| 84 | A | Material a question tells the reader to use first stands at the end of its card | `sources_first` |
| 85 | A | A page number, "21", is the last line of a card | Page numbers are told by their place on every page |
| 86 | | The same paper gave different cards on a second import | Every choice between equals goes by place on the page, not by a table's order in memory |
| 87 | | "Pa$$w0rd1" loses a dollar sign | `CURRENCY_RE` |
| 88 | | What stands beside an answer line (a unit, "Kp", "±", "Workings:") is left alone on the card | `beside_answer_space` |
| 89 | | A mark tag beside a line of a program is taken for the program's | `part_program_tag` |
| 90 | | A number whose digits stand in two boxes is split inside its sentence | `join_boxed_pairs` |
| 91 | | Points to construct from, an isometric grid to draw on, a probability scale, a Punnett square, slits and a screen are missing, or a piece of them is | `labelled_points`, `whole_drawings` |
| 92 | | A molecule whose bonds are one path is read as letters | `drawn_structures` |
| 93 | | Drawings to choose from are cut apart from their letters | `whole_drawings` takes the set |
| 94 | | A key in one line under a chart's scale, the title under names set up the page, the names of the bars on squared paper and the names of an axis's two ends are loose under the chart | `chart_keys`, `axis_labels`, `with_axes` |
| 95 | | A letter that names a picture (A to E on five drawings) is not in it | `points_into` |
| 96 | | The letters under a row of options stand after them | `letters_before_entries` |
| 97 | | A part's number beside the middle of its two lines falls between them | `raise_centred_numbers` |
| 98 | | A fraction set off its line falls out of its sentence, and the sentence ends early | The hole left for it is filled; a fraction, a hanging quotation mark or a speaker's name no longer ends a paragraph (`flow.rs`) |
| 99 | | Two headings or captions side by side are read across | Each is read in its own column (`flow.rs`) |
| 100 | | A total printed for several questions, and what follows it, is on the last one ("[Gesamtpunktzahl: 9]" too) | `drop_group_totals` |
| 101 | | "[PAUSE]" and notices about space to plan in stand on the card | Told as notices |
| 102 | | Empty boxes in a sentence, where a word's letter or number goes, are missing (AQA French and Spanish) | `add_sentence_boxes` |
| 103 | | A sample of a line in a sentence is missing ("Use a dashed line — — — to show"); so is a long arrow between two words | `add_sample_lines` |
| 104 | | A distance table whose columns are also named A, B, C is taken for a list of options | Named columns make it a table |
| 105 | | A chart whose values are printed upright is turned on its side | `turned_print` counts the digits that stand upright |
| 106 | | A heading that every option repeats is bold in the first one only | `emphasis.rs` |
| 107 | | What is printed over the paper's first group of questions is on no card: "Fragen 1–8" and who speaks, a scenario under an underlined heading | `front_matter`, `names_next` |
| 108 | | The name over what somebody says is taken for a label of their picture, and the last line of what they say is lost with it (CIE French Jun 2024) | `names_paragraph` |
| 109 | | A crossed box in the text ("Kreuzen Sie ⊠") joins the passage's frame and the list to one picture | `figure_regions` leaves crossed boxes out |
| 110 | | The list of whose pictures a booklet prints is on every card that uses the booklet | "Acknowledgements" with its list is a footer |
| 111 | | "© OCR 2018" beside the last answer line is on the card | It is taken off the line |
| 112 | | The first line of a chart's label of two lines is in the text as well as in the picture | `question_body_with_figures` |
| 113 | | "In your response to the question that follows, you must: …" is left out | It is kept: it says what this question asks |
| 114 | | The key to a chart, or the title of an axis without values, is loose beside its picture | `chart_keys`, `axis_labels` |
| 115 | | Letters that name several drawings stand under all of them, over them or far from them, and are in no picture; a label of two lines leaves its second line in the text | `whole_drawings` (one picture of the set), `second_lines` |
| 116 | | "Not to scale" and other boxed notes fall out of their picture | They stay with their drawing |
| 117 | | Speakers' names, and a line of speech that starts with a dash, run into the line before | `flow.rs` |
| 118 | | A web address broken over two lines is two words, and its rest is read as maths | `address_goes_on`, `ADDRESS_RE` |
| 119 | | "–3" and "1–3" are printed with the same dash: a minus is taken for a range, or the other way | Told by what stands before it |
| 120 | | "[1]" beside a lettered answer line is lost with the line | It is kept with its letter |
| 121 | | Root signs with no name in their font | Known by their outline (Batang and Symbol) |
| 122 | | A label the text names is in no picture and on no line, and nothing says so | The card is flagged (`unshown_labels`) |
| 123 | | A product of four letters ("N = abcd") is broken as a word | Four letters are a word only when they can be said (`join_products`) |

Tests for 70–123: `layout_format_tests`, the tests of `deterministic.rs`, `sanitize.rs` and `emphasis.rs`, and `card-render.test.mjs` for what the app shows.

The automatic checks are `cardFormatFindings` in `scripts/lib/triage-invariants.mjs`: 24 faults no question prints (a failure) and 16 a question might (a warning), run over every card by the triage and by `scripts/card-text-check.mjs`.

The checks for 1–5, 24 and 25 are `displayFindings` in `scripts/lib/triage-invariants.mjs`: they compare what the app shows with what the card stores, for every card of a run. `scripts/display-text.mjs` records the shown text of whole runs and compares two recordings. Over the 4,191 baseline cards the checks find two, both explained (an answer line of units, and a full stop inside the maths of a gap).

### The judged MAJOR cards (22, for either reader)

Business_AL_Edexcel_P1_2019-q2, Economics_GCSE_CIE_P2_2022-q1, Sociology_AL_OCR_P1_2023-q2 (8); Chemistry_AL_OCRB_P1_Jun2022-q5 (9); Maths_GCSE_Eduqas_C1F_Jun2023-q16 (10, one reader); French_GCSE_Edexcel_3H_2023-q6 (1); ComputerScience_AL_CIE_P4_Nov2020-q1 (1, 12); ComputerScience_GCSE_CIE_P1_2023-q4 (2, 11, 16); ComputerScience_GCSE_Eduqas_C1_2024-q9 (2, 11); Biology_GCSE_OCRB_P4H_Jun2023-q4 (11); Spanish_GCSE_Edexcel_3H_2019-q6 (11, one reader); Chemistry_GCSE_WJEC_U1F_Jun2022-q7 (12, 20); Economics_GCSE_EdexcelIGCSE_P1_Jan2023-q3 (12, 5, one reader); EnglishLit_AL_CIE_P1_2022-q7, EnglishLit_GCSE_EdexcelIGCSE_P2_2022-q5, EnglishLang_GCSE_CIE_P2_2022-q2 (13); EnglishLang_AL_Eduqas_C1_2022-q3, ReligiousStudies_AL_OCR_P1_2023-q4 (14, the second one reader); Economics_AL_Eduqas_C2_2022-q2, EnglishLang_GCSE_WJEC_U3_2019-q5 (16); ComputerScience_AL_OCR_P1_2022-q2 (15, 6); Physics_GCSE_CIE_P3_Jun2023-q12 (17, 20).

Other places fault 8 was seen: Economics_AL_EdexcelB_P2_2023; the source booklets bound into Politics_AL_Edexcel_P2_2024, Business_GCSE_Edexcel_P2_2023 and History_GCSE_Edexcel_P3_2022; Law_AL_OCR_P1_2023 Q5 and Q6 lost their scenario and Q7 holds the one for Q8 and Q9; Spanish_AL_CIE_8022_P2_2024 Q6 and Q14 hold the texts of the groups after them. Fault 9: Chemistry_AL_OCRB_P1_Jun2022 Q5, 10, 21, 26, 27, 29, 31, 32, 34.

## Can't be read reliably

Cases shown as one whole picture, or flagged, because their text cannot be rebuilt with certainty.

- **Papers that print no marks**: the card records 0 marks and is flagged. Edexcel M3 June 2007 (`m3_com`), questions 1–5 and 7–10; Edexcel A-level 2019 (`edexcel19_outlined`) question 4, whose marks are drawn as outlines.
- **Sources the publisher took out** ("removed due to copyright restrictions"): the card says so and is flagged. The source is not in the PDF. 15 cards of six papers: Biology AQA Jun 2020 and Jun 2024, English Language AQA Nov 2023, English Literature AQA A Jun 2021, English Literature CIE P1 2022 (twice in the baselines).
- **Match-up tasks, drawings with words in them, sums and formulae with boxes to fill in, rows of boxes to put in order**: one picture of the whole task.
- **A symbol whose font, name and outline all say nothing**: shown as � and flagged. No question of the papers here has one now.
- **Papers whose letters are drawn as outlines, or scanned, with no text behind them** (`edexcel19_outlined`): read by character recognition and always flagged; a picture can cut through a line of text.
- **A font that names every glyph alike** ("AllAndNone", in CIE papers of 2025): nothing in the file says which letter is which, and half of its outlines are shared. Each question is shown as one whole picture and is flagged. One paper has it so far: Further Mathematics CIE P2 Jun 2025, all 8 questions.
- **Papers that are page images**: no cards, or flagged ones; the text layer is a watermark or a scan's.

### Known and left (MINOR, one or two cards each)

- "|OH|" for a bond between two groups on two lines.
- French Edexcel 3H 2023 Q4 and Spanish 3H 2019 Q4, Q7: the second list of options is plain lines. Option lists inside a question of several parts are plain lines too.
- Tables printed side by side stand one under the other.
- "Take g = 9.8" stands above a paper's first mechanics question and is on that card only. Most papers print it on the front page, which goes on no card.
- `Geography_AL_WJEC_U1_2024` among the fresh papers is a resource folder, not a question paper: it has no questions, and the import says so.
- Two captions over two charts side by side run together (Economics Eduqas C2 2022 Q1, Figure 5). Boxed extracts and word banks stand without their box. "index  stack" stands outside its picture (Computer Science OCR AS P2 Jun 2025 Q6), and so does letter A of Science OCR A P5 Q7.
- Spanish CIE 31 Q3 keeps "una de las tareas siguientes"; the adverts of Spanish Edexcel 3H Q8 are plain rows; the phonemic list of English Language WJEC Unit 4 is no table.
- AQA Spanish A-level Jun 2023 Q9 (flagged): its tenth part, printed "0 9 . 1 0", is read as "(a) 0".
- A sign set apart from its number ("– 0.56 m", AQA Physics 2010 Q1).
- On a worksheet, lines of verse that are neither set in nor counted run on, as they did before this work.
- Two turns of a prose scene without line numbers can run together ("… from the shop. Alice I don't know what to tell …", *Hobson's Choice*, English Literature WJEC Unit 2 Jun 2023).
- About five unflagged cards keep one line break inside a sentence. (A source whose lines are counted in the margin keeps its lines on purpose.)

### Gates this work left alone

To consider after 1.0; none was changed here. `leftover_answer_line` flags every card with a printed gap, right ones too. A card whose lines start A, B, C, D and that shows no picture is flagged. `no_marks_signal` flags whole papers that print no marks. `table_columns_not_recovered` flags a card whose text names a table and holds none, even when the table is there as a picture (Chemistry AQA GCSE Jun 2019 Q5, complete and flagged).

### Checks that now read differently

No expected count was changed. These checks accept more than they did, because the old reading was wrong on the page:

- `sum_inline_marks` no longer stops at 25 for marks in square brackets: English papers print "[40]". It counts one side of a choice however "Either" and "Or" are set (it knew only "EITHER" and "OR"); `taggedMarks` in the triage does the same.
- `crop_exact` accepts a crop of pale graph paper where the caller lets a grid through: a grid the question asks to draw on, and the figures of a card that names a figure.
- A paper counts as unnumbered when no question 1 is found in it.
- `verify-corpus-render` reads an option's letter up to Z, as the app does; it knew A to E and called an F a leaked label.
- `table-row-changed` and `gap-hidden` ignore the thin space the app puts before a unit. `nothing-to-complete` looks inside the task's own part, so a gap in another part no longer answers for it; it now knows equations, formulae, intervals, coordinates, orders, boxes and diagrams to complete as well as sentences.
- `card-text-check` runs the worksheet program of the build folder in use (`CARGO_TARGET_DIR`); it had run an older one and reported faults the current code does not have.
- Tests changed on purpose: `two_drawings_side_by_side_are_one_whole_picture` (one picture, not two); `empty_axes_to_sketch_on_are_a_figure`; the foot of one grid (the second page of Edexcel A's June 2016 graph paper: 615.35, where the test held both pages to 619.0; its grid ends at 615.4); `a_charts_data_labels_are_no_label_row` looks among the picture's labels as well as the lines; ω, EuclidMathTwo's `g45` and `greaterthanorequalangled` are now read, where the tests held that they were not; italics and bold are in expected texts; "maths that is well formed is shown as stored" allows the thin space before a unit; the Eduqas computing card is held to "Tick (✓)", where the test had "Tick (√)": the page draws a tick.
- Round 3: "Source: News reports, 2019" is no longer held to be a notice (whose figures an extract gives is said to its reader); AQA's parts are held to the printed "**07.1**" where they were held to "(a)", in the tests, in the app's label patterns and in the triage; Edexcel A-level 2017 Q15 has two pictures, not three; Economics Eduqas C2 Q1 no longer ends in "S&P"; the star of a starred question's number is not on the card; Politics Edexcel P2 2024 Q2 starts "EITHER"; an appended reference has a blank line before it.
- Round 3, from its code review: "Write a number in each box" is held to its ☐ (the page prints the boxes) and "You must tick one box" to being on the card (158); the first cells of rows are held to the page's bold (166); AQA Business Jun 2023 Q1 is held to "**01.10**" to "**01.12**", where it was held to "(j)" to "(l)". "Length of passage" and "Tracks: 02–14" now head the AQA listening cards, as printed: a student plays the recording by them.
- In the triage, `lone-letter` passes over one thing more, the Spanish "O" (or) between the allocation of one part and the label of the next; `taggedMarks` counts parts that a sentence offers to choose from once, as `sum_inline_marks` does in the import; `part-label-dropped` counts AQA's "07.1" too.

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

### Round 1 (24 Dec 2026): faults 1–69

| | Before | After |
|---|---|---|
| Verify chain | | `cardformat2`: cargo test 665, node tests 86, calibration 243/244 and 69/69 strict, no network attempts |
| Fixture cohort of the calibration | 866 of 1048 strict | 1077 of 1286 strict |
| Triage of `papers/unused` (96) | PASS 27, REVIEW 5, FLAGGED 38, FAIL 26 | PASS 46, REVIEW 4, FLAGGED 45, FAIL 1 |
| Fresh papers (78) | 825 cards, 546 unflagged (66.2%); PASS 8, REVIEW 4, FLAGGED 32, FAIL 33 | `run-fresh3`: 831 cards, 629 unflagged (75.7%); PASS 17, REVIEW 5, FLAGGED 40, FAIL 16 |

- Papers whose verdict got worse, and why: Chemistry AQA GCSE Jun 2019 (PASS to FLAGGED: Q1 and Q2 now show the gaps they had lost, and Q5's table is a picture; the three cards are right); Business Edexcel GCSE P2 2023 (Q5 and Q7 now hold their source, and Q5 its answer line); Computer Science WJEC U3 2023 (Q9, a fault: see below).
- The one paper of `papers/unused` that fails (Edexcel IGCSE Maths Jun 2018 R) failed on its answer space "...... hours ...... minutes", which the app hides on purpose. The check (`gap-hidden`) now knows units of time.
- Of the 16 fresh papers that fail, 14 let the student choose questions, so their marks add up to more than the paper prints; one is a resource folder with no questions; and one is a fault (Computer Science OCR P2 2023, below).
- Code review: two readers (standards, task) twice. No rule of the task was broken. What they found is fixed, with tests.

### Audits

Each audit judges 60 cards of 60 papers that no fix round had seen, drawn before anything was read, by two readers (Opus 5.5) who see only the instructions, the card and the paper.

| | First (`fresh1`) A / B | Audit 1 (`audit2a`) A / B |
|---|---|---|
| CLEAN | 5 / 5 | 38 / 38 |
| MINOR | 35 / 35 | 13 / 12 |
| MAJOR | 20 / 20 | 9 / 10 |
| MAJOR on unflagged cards | 8 of 36 | 4 of 43 / 4 of 43 |

Audit 1 by board (CLEAN / MINOR / MAJOR, reader A; reader B where it differs): AQA 5/0/0, CIE 11/3/3 (11/2/4), Edexcel 9/3/3, OCR 11/3/0, WJEC and Eduqas 2/4/3.

Not passed: four MAJOR cards were unflagged (Spanish CIE Jun 2024 P3 Q1, Biology WJEC AS Oct 2020 Q5, Economics Edexcel A P2 Jun 2023 Q2, English Literature WJEC Unit 2 Jun 2023 Q2), and 54 CLEAN are asked of each reader. All its MAJOR faults and its MINOR ones are fixed in round 2 (rows with "A" above), but for two: the Further Mathematics paper under "Can't be read reliably", and Geography WJEC Jun 2025 Q4, whose Resource Box 4.2 is on the card in full but without the box round it.

### Round 2 (25 Dec 2026): faults 70–123

| | After round 1 | After round 2 |
|---|---|---|
| Verify chain | `cardformat2`: cargo test 665, node tests 86 | `cardformat3`: cargo test 757, calibration 243/244 and 69/69 strict, no network attempts, no card-text error |
| Triage of `papers/unused` (96) | PASS 46, REVIEW 4, FLAGGED 45, FAIL 1 | PASS 45, REVIEW 5, FLAGGED 46, FAIL 0; no card newly flagged |
| Fresh papers (78) | `run-fresh3`: 831 cards, 629 unflagged (75.7%); 16 papers fail | `run-fresh4`: 831 cards, 630 unflagged (75.8%); 15 papers fail |

- Two papers went from PASS to REVIEW (Biology Edexcel A Jun 2024 P1, Physics Edexcel Jun 2020): not for a card that got worse, but because the new check `gap-in-sentence` now reports a wide gap inside a line. Both are words the page prints side by side (two masses; two colours under a row of flasks, which are labels of the drawing and belong in its picture: open, in 136).
- One card of the fresh papers is newly flagged: German Edexcel 2020 P1 Q6, whose reading task was a picture and is now text. The options A to I without tags are what the multiple-choice gate stops, and the gate was left alone.
- Code review: two readers (standards, task) on the round's changes; what they found is fixed, with tests.

**A trial reading before the next audit** (`run-diag1`, not an audit): 120 cards of 120 papers already used for fixes, none of them judged before, one blind reader each: 83 CLEAN, 36 MINOR, 1 MAJOR (69% CLEAN, where an audit asks 90%). It costs no new papers and shows what is left. Its faults are the list for round 3.

### Round 3: what the trial reading found

| # | Fault | Cards judged | What is done about it |
|---|---|---|---|
| 124 | No gap between a mark tag, a boxed source, a word list or a heading and what follows it | 11 | `set_apart` (tabbed and one-word lines, the page's usual pitch), `edge_between` (the edge of a box or a wide rule between two lines), `opens_page` (a paragraph at the head of a page), `finish.rs` (after a mark tag); paragraphs a little further apart in the app |
| 125 | The star of a question's number ("2*") stands alone at the head of the card; "* (b)" becomes a bullet | 5 | The star goes with the number (`strip_question_heading`), and one before or after a part is shown as a star (`finish.rs`, `escape_lone_stars`); check `star-as-bullet` |
| 126 | An equation in two types; a lone "+" or "=" set as maths between words; a degree sign as a raised letter o | 5 | App: `remark-one-type.ts` sets words, signs between words and units in the card's own type; the degree sign is one again |
| 127 | What a section asks of the answer is left off: the texts to write about (the MAJOR), the number of words, "Refer to the source material" | 4 | `openings.rs`: `TASK_RE` keeps what a section asks (texts to write about, word counts, what the marks are for) and gives it to every alternative; `SENDS_ON_RE` keeps "Refer to the source material"; what is bold there stays bold |
| 128 | Answers to tick shown as bare lines, without their boxes | 2 | `tick_boxes` finds boxes drawn as four strokes, corner points and all, and those stacked 2 points apart; `answers_to_tick` puts ☐ before each answer with a box of its own; check `answers-without-boxes` |
| 129 | Prose with counted lines, and the turns of a transcript, break at the page's line ends | 2 | `flow.rs`: prose as wide as its page flows with its line numbers inside the sentence, shown as small chips (`remark-line-numbers.ts`); the turn of a speaker named by one letter ("S:") runs on |
| 130 | Dots for an answer after a finished sentence, which loses its stop; half of an answer space's labels | 4 | `answer-gaps.ts` hides dots after a finished sentence and keeps its stop; `is_answer_prompt` and `dotted_answer_prompt` take every label of an answer space ("Reason ____", "Error 1 line number ……") |
| 131 | A dash between words turned into a hyphen | 1 | `en_dash_minus` keeps the dash between a word or a number and a space |
| 132 | The credits of a source booklet on the card | 1 | `CREDITS_RE` knows "Sources taken/adapted from:" |
| 133 | "O" ("or") at the end of a Spanish card | 1 | `FOREIGN_OR_RE`: "O", "OU", "ODER" alone between two alternatives; the check `ends-in-choice` knows them |
| 134 | A table heading that takes two rows is split between them | 1 | `join_split_cells`: a cell over two rows, with no rule between its lines, is joined in the upper one |
| 135 | A caption printed under its picture reads as the name of the next picture | 1 | `captions_first`: a name under its picture goes over it when another picture follows, with the lines of the name and no more |
| 136 | Smaller ones: a play's title without its italics; energy levels as lines of text; a class diagram's text repeated as code, its picture cut; "Question 2.1" named where the card says (a); the indents of verse; an enquiry's title left out | 1 each | Titles over a question keep their italics and bold (`emphasis.rs`); `energy_levels` and `class_diagrams` make one picture; the card and its text name a part as the paper prints it (156); `verse.rs` sets lines in; `front_matter` takes the bold titles over a question; `join_arrow_under` takes an arrow's labels into the drawings over it; a sign stands with its number in a table's cell |
| 137 | (reading 2, MAJOR) A choice of one of several tasks or languages carries the marks of all of them (Eduqas Computer Science 2018 Q5: 60, not 20; CIE Spanish) | 2 | `share_marks` counts one alternative, also where the choice is of parts |
| 138 | (reading 2, MAJOR) The texts printed once for a section are missing from the cards of its later questions (WJEC English Language U4 Q2) | 1 | `give_section_sources` |
| 139 | (reading 2, MAJOR) Six drawings of a scale are set as a table of numbers (OCR A Chemistry 2022 Q1) | 2 | Drawn scales with their values are one picture |
| 140 | (reading 2, MAJOR) "10 Hz–20 kHz" becomes a power; "°C a 25 cm³" reads its word as a letter of the formula | 3 | `UNIT_RANGE`; `words_in_formulas` |
| 141 | (reading 2, MAJOR) An instruction beside an answer line is dropped ("Explain your answer"); the next question's header is on the card and its own is missing (AQA Spanish 2023 Q3) | 3 | `says_what_to_do`; headers of listening questions go to the question under them |
| 142 | A line that tells the student which question to start with, or that their notes are not marked, is on the card | 3 | `NAVIGATION_RE` |
| 143 | A question's direction is missing: "You should include diagrams", "You should use the same product you chose for Question 5", "The scenarios are not related", a section's list of what an answer must do | 5 | `openings.rs` |
| 144 | The booklet's figures stand after the last part, not beside the part that sends to them | 2 | `booklet_at` |
| 145 | The extract a question sends to stands after its parts | 2 | `sources_first`, `give_facing_pages` |
| 146 | A play's lines are not set in under the speaker's name | 3 | `verse.rs` |
| 147 | A question follows its source, or a source the text before it, with no gap | 4 | `turns`, `opens_page` |
| 148 | Values break over two lines ("£65 000"); an equation on a line of its own is set small; "7th" in maths type | 4 | App: `remark-one-type.ts`, `fit-math.ts` |
| 149 | A sentence that ends in a name in code is broken before it or set as a program; two classes over each other are text; a typewriter's "o" is a bullet | 2 | `code_line_text`, `class_diagrams`, `round_letter_bullets` |
| 150 | Rows to choose from under a frame of headings lose what their columns mean | 1 | `rows_as_options` |
| 151 | Labels of an answer's lines ("Named example"), a question's number printed again ("0 2" before "Item B") | 3 | `answer_space_label`, `NUMBER_AGAIN_RE` |
| 152 | (reading 3, MAJOR) A question about "this experiment" or "this study" comes without it: it is described over an earlier question (AQA Psychology 2023 P1 Q5, OCR 2021 Q21–23, Q30, Q31) | 7 | `asks_about` gives the description to every question that speaks of it |
| 153 | (reading 3, MAJOR) A figure on the page between two questions goes to the one before, though the one after names it (AQA Media Studies 2023 Q4) | 1 | `Gap::asked_next` |
| 154 | (reading 3, MAJOR) The gaps of a program to complete are dropped (OCR Computer Science 2022 P1 Q5) or its lines come apart (AS Jun 2025 P2 Q5, Q6) | 3 | `gaps_in_programs`, `in_program` |
| 155 | (reading 3, MAJOR) "Respond to TWO questions. Choose two questions from section B OR …" over every question of the section (Edexcel German 2020 P2) | 25 | `finish.rs` takes the choice off and keeps how long an answer should be |
| 156 | AQA's parts are named "(a)", not "07.1" as printed | all AQA | The printed number stands at the head of each part (`printed_labels`, `label_parts`); the checks still work on letters |
| 157 | Sentences that each end where the column does stand apart; so does a name or a number after a gap in a text to complete | 9 | `flow.rs`: `solid`, and names after a gap |
| 158 | What a section asks is still left off: "Answer TWO questions from Question 3(a) OR …", "you should draw on material from …", "you are required to …" and its list | 45 | `TASK_RE`, `of_parts` |
| 159 | "Source: OECD & WHO, 2022" under an extract is dropped as a notice | 12 | `NAVIGATION_RE` |
| 160 | "(i) endless ………… [1]" loses its word; "Difference 1 ………" stays | 4 | `asked_word`, `dotted_answer_prompt` |
| 161 | Energy levels as lines of text (Edexcel Physics 2020 P2 Q17); an arrow in a table's heading is lost (CIE Science Nov 2023 P3 Q9) | 2 | `level_diagrams`, `add_heading_arrows` |
| 162 | A picture takes in slivers of the table beside it, the bar code at the foot of the page, or the letter of its option (AQA Physics 2023 P2 Q22) | 3 and more | `with_margin`, `picture_unread_text`; the letter is painted out where the card sets it itself (`letter_beside`) |
| 163 | An underline is lost, or read as a bar over the next line (CIE English Language Nov 2021 P1 Q2, Eduqas C1 2022 Q1); a note's number is not raised | 2 | The rules a word rests on; `without_text_lines` |
| 164 | "Pon una equis ☒ en la casilla" without its crossed box (every Edexcel language paper) | 16 | `add_crossed_boxes` |
| 165 | A row of numbers spaced unevenly; "Step 10" out of line with "Step 9"; an allocation before the sum it is for; a caption or "Extract C" with no room round it | 4 | `finish.rs`: `even_rows`, `CAPTION_RE`, `SOURCE_RE` |
| 166 | A table's words in bold are plain ("X" in AQA Biology GCSE 2024 Q3) | many | `emphasis.rs`: every row but the first, which the app sets in bold |
| 167 | Units, chemical formulas and values stand in the type of formulas; a unit after "/"; "MgO = 40.3" breaks before its sign; two formulas run together | 7 | App: `rehype-plain-math.ts`, `remark-one-type.ts`, `remark-words-in-math.ts` |
| 168 | A line of verse too long for the card goes on at its left edge; a word broken in its middle in a table | 2 | App: `remark-verse.ts`, `fit-math.ts` |

### Round 3: results (25 Dec 2026)

| | After round 2 | After round 3 |
|---|---|---|
| Verify chain | `cardformat3`: cargo test 757, calibration 243/244 and 69/69 strict, no network attempts | `cardformat4`: cargo test 831, node tests 110, calibration 243/244 and 69/69 strict, no network attempts |
| Triage of `papers/unused` (96) | PASS 45, REVIEW 5, FLAGGED 46, FAIL 0 | PASS 49, REVIEW 3, FLAGGED 44, FAIL 0; no paper worse |
| Fresh papers (78) | `run-fresh4`: 831 cards, 630 unflagged (75.8%); 15 papers fail | `run-fresh5`: 831 cards, 631 unflagged (75.9%); 15 papers fail; no paper worse |
| Topics (`topic_eval --shipped`, 947 labelled cards) | | given by itself and right: 95.7% (397 cards), 95.1% with its own tags in the library, 95.3% in a new library |

- **AQA's parts now carry the number the paper prints** ("**07.1**"), where the cards said "(a)". This reverses the July 2026 rule of one labelling scheme, because a card is to say what its page says (156). The import still works on letters, and the number is written in at the very end. To go back to letters, `finish` leaves out its call of `label_parts`.
- No card of the 3,820 in the three sets is newly flagged. Four lost their flag, and each was read against its page and is right: Computer Science OCR P2 2023 Q2, Biology AQA AS Jun 2020 P1 Q2, Chemistry AQA AS Jun 2020 P1 Q1 (labels of answer lines gone), Computer Science Eduqas Jun 2018 C2 Q1 (its class diagram is one picture).
- One card's marks changed: Computer Science Eduqas Jun 2018 C2 Q5 is worth 20, as printed. It said 60, the sum of three languages to choose from.
- Import cache version 15.
- Topic labels: Geography Edexcel A GCSE Jun 2022 P1 has a card for Question 2 now, which the old import had folded into Question 4. It is labelled "Coastal landscapes", its printed title, and Question 4 no longer carries the labels it had borrowed.
- Worksheets: a line set in by an odd number of spaces gave LaTeX a character it does not know, and lines of verse ran on with gaps inside them. Lines set in or counted now keep their own line. Found after the chain: the library's tests and the LaTeX of all 213 papers were run again with the fix, the import was not touched.
- Four checks of the triage were wrong about right cards and were corrected, with tests: a gap inside a formula as the app shows it now, dots for an answer after a finished sentence, a power to write in a box, and a choice of parts.
- Code review: two readers (standards, task) on the round's changes. They found a number with the space of its thousands taken apart ("12 500"), an experiment given to a question that has its own, a star put on two allocations of the same size, a sentence dropped with the choice in it, and the triage counting a choice of parts twice. All are fixed, with tests. The import's four showed on none of the 5,210 cards of the 426 papers in use; the triage's would have failed two correct cards.

**Trial readings** (not audits; 120 cards each, one blind reader a card, papers already used for fixes):

| Reading | After | CLEAN | MINOR | MAJOR |
|---|---|---|---|---|
| 1 (`run-diag1`) | round 2 | 83 | 36 | 1 |
| 2 (`run-diag2`) | the fixes of 124–136 | 91 | 23 | 6 |
| 3 (`run-diag3`) | the fixes of 137–151 | 83 | 32 | 5 |

The faults of reading 3 (152–168) were fixed after it, and no reading was made since. So nothing measures yet how good the cards of round 3 are: an audit asks for 90% CLEAN, and the last reading found 69%.

**What is left before 1.0:** two audits in a row that pass, each on papers no fix has seen. `papers/audit-3` and `papers/audit-4` are downloaded for them and have not been looked at. The work was stopped here, as asked on 25 Dec 2026.

### After round 3: plays and poems (25 Dec 2026)

Seen in the open app, on the card of *The Changeling* (English Literature CIE P1 2022 Q4), and fixed on request.

| # | Fault | Cards | Fix |
|---|---|---|---|
| 169 | A line the paper counts (5, 10, 15 …) stands further right than its neighbours, on the card and on the worksheet | every counted poem and play | The number stands at the right-hand edge, as in the paper's margin: `remark-line-numbers.ts`, and `\linecount` on the worksheet (`set_wide_spaces`). In prose that runs on it stays inside its sentence |
| 170 | A speech loses its place under its speaker's name | 6 papers with plays | `verse.rs` knows more names (with a colon, with a number: "1 SENATOR"), a speech that goes on over the page or after a direction, scenes in prose, and speeches printed under a name with a line to itself (AQA) |

- On the way: a direction in italics before a wide space printed its asterisks on a worksheet ("*[To Cominius]*").
- Compared over all 426 papers: only plays changed, and dialogues in two Spanish papers, whose speakers now all stand apart from what they say.
- Import cache version 16. A card already in a library gets the numbers' new place at once; its speeches move when its paper is imported again.
- Verify chain `cardformat5`: cargo test 833, node tests 111, calibration 243/244 and 69/69 strict, no network attempts, every worksheet compiles, no text check fails. Triage of `papers/unused`: PASS 48, REVIEW 4, FLAGGED 44, FAIL 0, every card as in `cardformat4`.
- The 49 and 3 given for `cardformat4` above left out the render check: with it, Physics '17 is in REVIEW, as after rounds 1 and 2 (KaTeX warns that it has no measure for the "Ω" of its Question 25).
