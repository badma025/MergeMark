# Topics in 1.0 — plan and handoff

> **Start here** for the work that now stands between MergeMark and v1.0.0. Decided by the user on
> 18 Oct 2026. It assumes no memory of the session that produced it. The release plan it extends is
> [`RELEASE_1_0_PLAN.md`](RELEASE_1_0_PLAN.md) (read its "Where things stand"); the import engine's
> history is [`TRIAGE_FIX_REPORT.md`](TRIAGE_FIX_REPORT.md), including the all-subjects measurement
> that led here.

## Where things stand

*Updated 18 Oct 2026, after T1–T6 (commits `344a098`..`f8cfdfb`, and the docs commit that rc.8 tags).*

- **T1–T5 are done.**
  - T1: 47 subjects and 794 topics, approved by the user.
  - T2: all-MiniLM-L6-v2 in 8 bits, chosen over bge-small-en-v1.5 and multilingual-e5-small (`output/topic-eval/summary.md`).
  - T3: the classifier in the app.
  - T4: the interface.
  - T5: `scripts/fetch-topic-model.sh`, bundled on both platforms, CI step. The Windows installer is 34.3 MB.
- **The shipped numbers** (`topic_eval --shipped src-tauri/topic-model`, `output/topic-eval/shipped.md`) on 946 questions from 85 papers in 40 subjects. The labels were made by Claude during T2, not by a person (`scripts/fixtures/topic-labels.json`).
  - **New library:** top-1 75.9%, top-3 92.0%; 42.3% of cards tagged, 95.5% of those right.
  - **With tagged cards:** 42.7% tagged, 96.0% right.
  - **When the tagged cards carry the model's own tags:** 42.9% tagged, 95.6% right.
  - **Bare topic names** are only suggested (top-3 81.0%), as are subjects of fewer than 6 topics.
- **T6 is done.**
  - The code review (both axes) and its fix pass (`f8cfdfb`), and the end-to-end run in the app (`output/e2e-topics/`).
  - The verify chain `topics1` at `f8cfdfb` came back clean:
    - Tests: 489 Rust passed, 0 failed (4 ignored), and 54 Node.
    - Calibration as `run-rc7b`: 243/244 strict, 69/69 test papers, all 96 rows fresh, offline and zero-attempt. Card by card, 0 of 1,352 changed.
    - Triage as `run-unused-rc7b` (its two sleep-killed papers taken from `run-unused-rc7b-redo`): every paper the same verdict, 0 of 1,368 cards changed.
    - Topics are the only difference: the calibration and triage run without the model, so the old keyword topics are gone from their cards.
  - Every ruling is in `.superpowers/sdd/TOPICS_1_0_PLAN/progress.md` (git-ignored).
- **T7:** the user approved rc.8 on a clean chain.
  - Done: master pushed, the rc.7 draft and tag removed, rc.8 tagged at the commit that adds this line.
  - Next: the draft is checked, then the user installs it on Windows and the Mac. Then `v1.0.0` is tagged at the same commit, its draft checked, and the user publishes it.
- **Left for 1.0.1** (the code review's minor findings, judged not worth delaying 1.0):
  - Accepting two suggestions on one card within milliseconds of each other could lose one; the read and the write are not one transaction.
  - An import keeps a card's vector computed before the text is sanitised, filed under the sanitised text's hash. The difference is a few delimiters.
  - The cached import path turns a failed read of a card's topics into "no card", and writes the cached subtopic.
  - Tidying:
    - The suggestion-chip markup is duplicated in `QuestionCard` and `AddQuestionModal`.
    - Topics, suggestions and dismissals travel as a tuple.
    - `topic_eval` passes scope and kind as strings.
    - `topic_suggestions.rs` holds several jobs.
    - `TopicModelSlot::with` and `TopicModel::spec` are unused.
    - `set_topic_description` holds the library lock.
    - A `"Needs Review"` literal in `pipeline.rs` sits beside `NEEDS_REVIEW`.
  - `MERGEMARK_TOPIC_MODEL` (a model-folder override for development) also works in release builds.
  - The labels in `scripts/fixtures/topic-labels.json` were made by Claude. A person checking a sample would firm up the precision figures.
- The import engine converged for 1.0 (two blinded audits without a wrong strict card on maths and science).
- An all-subjects measurement on 18 Oct 2026 (67 papers, `run-subjects-v1`) found wrong strict cards in English literature and Spanish ("sin" set as the sine function). That fault is fixed, verified and committed (`3939745`). The essay subjects' other faults are for 1.0.1.
- **rc.7** (`v1.0.0-rc.7`, at `043de63`) is built and its draft checked (both jobs green; every signature carries key `51088306F548AC07`). It has **not** been install-tested, and is superseded by this work: its draft and tag are removed when rc.8 is cut.
- The rc.4, rc.5 and rc.6 drafts and tags are already removed. **v1.0.0 is not tagged.**
- A blinded audit pack of 42 cards from 14 subjects is ready at `output/triage/run-subjects-v2/audit-pack/`, for the user to judge in a separate session (`JUDGE.md` there). Its results steer 1.0.1, not this plan.

## The goal

Imported questions get topics from the subject's topic list, in **every** subject, offline. Today the only classifier is keyword matching against topic names (`pipeline.rs` `classify_topics_deferred`): it tagged 3 of 9 questions on a Further Maths paper, since a question rarely names its topic. The app ships topic lists for four maths subjects only (`db.rs` `seed_taxonomy`).

## Decisions already taken (18 Oct 2026)

| | |
|---|---|
| Approach | **A local embedding model** (sentence embeddings), not a small generative model: a question is compared with each topic (its name and a one-line description) and with the user's own tagged cards. A generative model may come later as an option, not in 1.0. |
| Where it runs | **On the computer.** No network request: the model ships **inside the installer**. The app's only network request stays the signed update check. |
| Behaviour | **Assign when confident, otherwise suggest.** Confident topics are tagged; less certain ones show on the card as suggestions accepted with one click. Accepting and removing tags teaches it (the user's tagged cards are compared too). |
| Model choice | **Measure about three candidates** on a labelled set and ship the winner (quantised if it holds its accuracy). The user approved downloading the candidates for the evaluation (open licences, e.g. `all-MiniLM-L6-v2`, `bge-small-en-v1.5`, `multilingual-e5-small`; under 1 GB in all, into a gitignored folder). |
| Topic lists | **The main GCSE and A-level subjects** (about 20), one list a subject drawn from the main boards' public specifications, each topic with a one-line description. Users edit them and add their own. |
| New subjects | A subject the user creates works too: the model compares with whatever topics it has. Bare names give it less to go on, so it suggests more and assigns less; an optional description per topic, and the user's own tags, improve it. A subject with **no topics** imports untagged and the card suggests adding topics. The model cannot invent topic names (that is the old "Auto-Topics", a generative job, not in 1.0). |
| The no-AI rule | Relaxed by the user for this one use: a **local** model, for **topics** only, never sending anything anywhere. Every other part of the rule stands (no AI requests of any kind; the import's text is never written by a model). |

## Workstreams

### T1 — Topic lists for the main subjects
- About 20 subjects, GCSE and A-level where both are common: English language, English literature, history, geography, biology, chemistry, physics, combined science, maths, further maths, psychology, sociology, business, economics, religious studies, computer science, French, Spanish, German, PE, law, politics, media studies, design and technology (adjust to what the specifications support).
- From the boards' public specifications (AQA, Edexcel/Pearson, OCR, WJEC/Eduqas, CIE). One list a subject, modules where the subject has them, each topic with a **one-line description** in plain words (what a question on it asks about). Keep the existing four maths lists' names; add descriptions.
- **Existing libraries must get them without losing edits:** seed missing subjects, modules and topics by name only; never rename, delete or overwrite a user's. Additive schema change: `topics.description TEXT` (the `ALTER TABLE … ADD COLUMN` pattern in `db.rs`).
- **Stop and show the user the lists** before building on them (a skim, not a review of every line): they are content the user owns.

### T2 — A labelled set and the model comparison
- Label the correct topics for the cards of the 67 subject papers (`papers/subjects/` plus the two in `papers/used/` that became fixtures; cards in `output/triage/run-subjects-v2/` and the fixtures' calibration run) and a slice of maths and science (for example 15 papers from `papers/used/`). Commit the labels as a fixture (`scripts/fixtures/topic-labels.json`, cards keyed by paper and question number). A card can carry more than one topic.
- Evaluate with the **same Rust code the app will run** (an example binary over the labelled set), not a separate Python pipeline, so the numbers are the shipped behaviour's.
- Measure, per subject and overall: top-1 accuracy, top-3 recall, and the **precision of auto-assignment at a confidence threshold** with how many cards it assigns. Compare: names only, names plus descriptions, plus the user-tags neighbour signal (simulate by leave-one-out on the labelled cards of the same subject), for each candidate model, full precision and quantised.
- Choose the threshold for **auto-assigned tags to be right at least 95% of the time**; below it, suggestions (top 3).
- **Report the numbers to the user** with the choice of model; carry on unless the result is poor (say, under 70% top-3 recall overall), which needs the user.

### T3 — The classifier in the app
- **Inference in pure Rust**, so nothing new needs bundling as a DLL or dylib: Hugging Face `candle` (BERT-family models; check the chosen model's architecture is supported) or `tract`. Tokenizer: the `tokenizers` crate with features chosen to avoid native code where possible (the default regex backend is C). Do **not** enable any download features (`hf-hub`, `reqwest`): the crate graph has no network dependencies, and must keep none.
- Load the model from the app's resources (as `pdfium.dll` is found next to the executable on Windows and in the bundle's Frameworks on macOS; see `pdf_render.rs` `bind_pdfium`). If it is missing or fails to load, imports still work and simply get no topics (say so in the import report).
- Topic vectors: embed each topic's "name: description" once and cache them (recompute when the taxonomy changes). Card vectors for the user-tags signal: embed on save, cache in the database (new table), recompute lazily.
- At import (`pipeline.rs`, where `classify_topics_deferred` runs today), for each card: score topics by similarity to the card's text, blended with the nearest tagged cards' topics. Above the threshold, assign; otherwise store the top 3 as **suggestions** (additive column, e.g. `questions.suggested_topics` JSON). Keep keyword matches as a strong signal if the evaluation shows they help.
- Commands: accept a suggestion (moves it into `topics`), dismiss one; a "Suggest topics for untagged cards" action for existing libraries (Settings), running in the background with progress.
- The topic lists change → classifications are not redone silently; the user can re-run the suggestion action.

### T4 — The interface
- `QuestionCard.tsx`: suggestions as distinct chips beside the topic badges (dashed outline, "+ Moments?"), one click to accept, a small × to dismiss. Assigned topics look as they do now.
- `TaxonomyManager.tsx`: a description field per topic, with a line saying what it is for ("helps MergeMark suggest this topic").
- The edit dialog's topic picker shows suggestions first.
- `AddQuestionModal.tsx`: suggest topics for a hand-written question as its text is typed (debounced), same chips.
- Settings: "Suggest topics for untagged cards" (T3), and a switch to turn automatic tagging off (suggestions only), default on.

### T5 — Packaging and CI
- **The model is not committed to git** (the repository is public and GitHub refuses files over 100 MB; `.git` is already large). Fetch it at build time from a pinned URL and revision, checked against its SHA-256, as `scripts/fetch-pdfium-macos.sh` does for PDFium; a local dev script does the same into a gitignored path.
- Bundle it as a resource on both platforms (`tauri.windows.conf.json`, `tauri.macos.conf.json`), with its licence in `licenses/`.
- Check the installer and update bundle sizes, and that the macOS universal build and the updater artifacts still build and sign (`release.yml`, `scripts/check-signing.mjs`).
- README and `docs/BETA_TESTERS.md`: say a local topic model runs on the computer and sends nothing anywhere; keep the "no AI requests" claims true.

### T6 — Verification
- `cargo test` with `MERGEMARK_REQUIRE_FIXTURES=1`: unit tests for scoring, thresholds and the additive migrations; a real-paper test that a paper's cards get the expected topics; a test that a missing model degrades to no topics without failing the import.
- `bash scripts/verify.sh <stamp>`: calibration must stay 22/22 fresh, **243/244 strict**, 69/69 test papers, zero network attempts, with **no change to any card's text or marks** (`node scripts/card-changes.mjs` against `run-rc7b`; topics may change, content may not). Triage of `papers/unused` likewise against `run-unused-rc7b` (allow for the laptop sleeping: a paper "taking" hours was killed by the timeout on waking; re-run it alone).
- The topic evaluation (T2) re-run on the final build: the shipped numbers.
- **End to end in the real app** with `scripts/e2e/` (its README): import papers in several subjects, see assigned topics and suggestions, accept and dismiss, edit a topic description, a new subject with bare topic names, a subject with no topics, the Settings action on an existing library. Check the console stays clean.
- The code-review skill before each verify chain.

### T7 — Release
- Commit; remove the rc.7 draft and tag (`gh release delete v1.0.0-rc.7 --cleanup-tag`); tag `v1.0.0-rc.8` by name (never `--tags`; old local tags `v1.0.0-byok` and `v1.0.0-free` must not be pushed).
- Check the draft as for every candidate: both jobs green, `latest.json` lists `windows-x86_64`, `darwin-aarch64`, `darwin-x86_64`, every signature carries key `51088306F548AC07`.
- **The user installs it on Windows and the Mac.** On Windows, the user checks `C:\Users\alimb\AppData\Local\MergeMark\mergemark.exe`'s Date modified is rc.8's build time (an rc.6 test once ran on rc.4's copy without anyone noticing). The installed app is started from the Start menu, never from a command run in Claude (from a Claude session, AppData is a stale sandbox copy).
- Then: remove the rc.8 draft and tag, tag `v1.0.0` at rc.8's commit, check its draft the same way, and **the user publishes it**.

## Where to stop

Work through T1 → T2 → T3/T4/T5 → T6 → T7, reporting at each boundary. Stop and ask only:
1. After T1: the user skims the topic lists.
2. After T2: report the model comparison; stop only if the result is poor.
3. The installs (T7), and anything outward-facing: pushing, tagging, publishing.
4. If the model cannot be built into the app without a native library, a network-capable crate, or a large rise in installer size beyond ~150 MB: that changes a decision.

## Non-negotiables

- The import's question text, marks and figures are never touched by the model. Topics are labels.
- Nothing leaves the computer; no network crate enters the graph.
- Never relax an import gate or expected count to move a metric. Never edit Rust while calibration or triage runs (they `cargo run` once per paper; iterate in a copy of `src-tauri`).
- On Windows: Python writes CRLF and Git Bash `sed -i` writes LF; write files containing backslashes with an editor, not a heredoc.
- The laptop on battery runs these chains ten times slower; check power before a long run.
