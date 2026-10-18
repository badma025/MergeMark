//! Measures topic suggestions on the labelled cards
//! (`scripts/fixtures/topic-labels.json`) with the code the app runs:
//! `topic_model` embeds, `topic_scoring` scores and decides.
//!
//! ```text
//! cargo run --release --example topic_eval -- [--models DIR] [--runs DIR,DIR] [--labels FILE] [--out DIR] [--only NAME]
//! cargo run --release --example topic_eval -- --probe DIR
//! cargo run --release --example topic_eval -- --shipped DIR [--runs DIR,DIR] [--labels FILE] [--out DIR]
//! ```
//!
//! Each candidate model in `--models` (a folder per model, as the app loads
//! it) is measured at full precision and in 8 bits, with topics as names
//! only and as names with descriptions, with and without the tagged-cards
//! signal (each paper scored with the other papers of its subject as the
//! tagged cards), over a grid of softmax temperatures and name bonuses. A
//! card's text comes from the cards JSON of its paper in a triage or
//! calibration run (`--runs`). The report goes to `--out`.
//!
//! `--shipped DIR` measures one model folder as the app runs it, with the
//! calibration in its `topic-model.json`: the shipped numbers.

use mergemark_lib::topic_lists::shipped;
use mergemark_lib::topic_model::{self, ModelFile, ModelSpec, Pooling, Scope, TopicModel};
use mergemark_lib::topic_scoring::{card_text, decide, score_topics, topic_text, ScoredTopic, ScoringParams, TaggedCard, TopicVector};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Deserialize)]
struct Labels {
    papers: Vec<LabelledPaper>,
}

#[derive(Deserialize)]
struct LabelledPaper {
    paper: String,
    slug: String,
    subject: String,
    module: String,
    cards: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct RunCard {
    question_number: Option<u32>,
    content: String,
}

/// A labelled card.
struct Card {
    paper: usize,
    subject: String,
    module: String,
    text: String,
    labels: Vec<String>,
}

/// A topic of a labelled subject.
struct Topic {
    subject: String,
    module: String,
    name: String,
    description: String,
}

/// A way of running a model: its folder, the weights, and its spec.
struct Embedding {
    label: String,
    model: String,
    weights: PathBuf,
    dir: PathBuf,
    spec: ModelSpec,
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    if let Some(dir) = arg(&args, "--probe") {
        if let Some(text) = arg(&args, "--text") {
            let model = TopicModel::load(Path::new(&dir))?;
            let v = model.embed_queries(&[text.as_str()])?.remove(0);
            println!("{:?}", &v[..8]);
            return Ok(());
        }
        return probe(Path::new(&dir));
    }
    let labels_path = arg(&args, "--labels").map(PathBuf::from).unwrap_or_else(|| root.join("scripts/fixtures/topic-labels.json"));
    let models = arg(&args, "--models").map(PathBuf::from).unwrap_or_else(|| root.join("output/topic-models"));
    let out = arg(&args, "--out").map(PathBuf::from).unwrap_or_else(|| root.join("output/topic-eval"));
    let runs: Vec<PathBuf> = arg(&args, "--runs")
        .map(|r| r.split(',').map(PathBuf::from).collect())
        .unwrap_or_else(|| vec![root.join("output/triage/run-subjects-v2"), root.join("output/zero-cost-orchestration/c-calibration/run-rc7b")]);
    let only = arg(&args, "--only");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;

    let (cards, topics) = load_cards(&labels_path, &runs)?;
    let labelled = cards.iter().filter(|c| !c.labels.is_empty()).count();
    eprintln!("{} cards from {} papers ({labelled} with topics), {} topics in their subjects", cards.len(), cards.iter().map(|c| c.paper).max().map_or(0, |p| p + 1), topics.len());
    if let Some(dir) = arg(&args, "--shipped") {
        return measure_shipped(Path::new(&dir), &cards, &topics, &out);
    }

    let cache = out.join("cache");
    std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let mut results = Vec::new();
    for embedding in embeddings(&models)? {
        if only.as_deref().is_some_and(|o| !embedding.label.starts_with(o)) {
            continue;
        }
        let started = Instant::now();
        // Vectors are kept by model and text: a later run only scores.
        let mut model: Option<TopicModel> = None;
        let mut embed = |kind: &str, texts: &[String]| -> Result<Vec<Vec<f32>>, String> {
            let file = cache.join(format!("{}.bin", cache_key(&embedding, kind, texts)));
            if let Some(vectors) = read_vectors(&file, texts.len()) {
                return Ok(vectors);
            }
            if model.is_none() {
                model = Some(TopicModel::load_with(&embedding.dir, &embedding.weights, embedding.spec.clone())?);
            }
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            let m = model.as_ref().expect("loaded above");
            let vectors = if kind == "cards" { m.embed_queries(&refs)? } else { m.embed_passages(&refs)? };
            write_vectors(&file, &vectors)?;
            Ok(vectors)
        };
        let card_vectors = embed("cards", &cards.iter().map(|c| c.text.clone()).collect::<Vec<_>>())?;
        let named_vectors = embed("topics", &topics.iter().map(|t| topic_text(&t.name, None)).collect::<Vec<_>>())?;
        let described_vectors = embed("topics", &topics.iter().map(|t| topic_text(&t.name, Some(&t.description))).collect::<Vec<_>>())?;
        let seconds = started.elapsed().as_secs_f32();
        eprintln!("{}: embedded {} cards and {} topic texts in {seconds:.1} s", embedding.label, cards.len(), 2 * topics.len());
        let mut grid = Vec::new();
        for (topic_form, topic_vectors) in [("names", &named_vectors), ("names+descriptions", &described_vectors)] {
            for scope in ["subject", "module"] {
                let mut neighbour_grid = vec![(0usize, 0.0f32)];
                for k in [5usize, 10] {
                    for offset in [0.0f32, 0.02, 0.05, 0.1, 0.2] {
                        neighbour_grid.push((k, offset));
                    }
                }
                for (neighbours, neighbour_offset) in neighbour_grid {
                    for &name_bonus in &[0.0f32, 0.03, 0.06] {
                        for &temperature in &[0.01f32, 0.02, 0.03, 0.05, 0.08] {
                            grid.push((topic_form, topic_vectors, scope, ScoringParams { temperature, neighbours, neighbour_offset, name_bonus }));
                        }
                    }
                }
            }
        }
        use rayon::prelude::*;
        let labels: Vec<Vec<String>> = cards.iter().map(|c| c.labels.clone()).collect();
        let measured: Vec<Measure> = grid
            .par_iter()
            .map(|(topic_form, topic_vectors, scope, params)| {
                let scored = score_all(&cards, &card_vectors, &topics, topic_vectors, *topic_form == "names+descriptions", scope, params, &labels);
                Measure::of(&embedding, topic_form, scope, *params, seconds, &cards, &scored)
            })
            .collect();
        results.extend(measured);
    }
    write_report(&out, &results, &cards)?;
    Ok(())
}

/// The labelled cards with their texts, and the topics of their subjects.
fn load_cards(labels_path: &Path, runs: &[PathBuf]) -> Result<(Vec<Card>, Vec<Topic>), String> {
    let labels: Labels = serde_json::from_slice(&std::fs::read(labels_path).map_err(|e| format!("{}: {e}", labels_path.display()))?)
        .map_err(|e| format!("{}: {e}", labels_path.display()))?;
    let lists = shipped();
    let mut topics = Vec::new();
    for subject in &lists.subjects {
        if labels.papers.iter().any(|p| p.subject == subject.name) {
            for module in &subject.modules {
                for topic in &module.topics {
                    topics.push(Topic { subject: subject.name.clone(), module: module.name.clone(), name: topic.name.clone(), description: topic.description.clone() });
                }
            }
        }
    }
    let mut cards = Vec::new();
    let mut problems = Vec::new();
    for (index, paper) in labels.papers.iter().enumerate() {
        if !topics.iter().any(|t| t.subject == paper.subject && t.module == paper.module) {
            problems.push(format!("{}: no module {} in {}", paper.slug, paper.module, paper.subject));
        }
        let Some(json) = find_cards(runs, &paper.slug) else {
            problems.push(format!("{}: no cards JSON in the runs ({})", paper.slug, paper.paper));
            continue;
        };
        let run_cards: Vec<RunCard> = serde_json::from_slice(&std::fs::read(&json).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", json.display()))?;
        let by_number: HashMap<u32, &RunCard> = run_cards.iter().filter_map(|c| c.question_number.map(|n| (n, c))).collect();
        for (number, names) in &paper.cards {
            let number: u32 = number.parse().map_err(|_| format!("{}: card {number:?}", paper.slug))?;
            let Some(card) = by_number.get(&number) else {
                problems.push(format!("{}: no card {number}", paper.slug));
                continue;
            };
            for name in names {
                if !topics.iter().any(|t| t.subject == paper.subject && &t.name == name) {
                    problems.push(format!("{} Q{number}: {name:?} is no topic of {}", paper.slug, paper.subject));
                }
            }
            cards.push(Card { paper: index, subject: paper.subject.clone(), module: paper.module.clone(), text: card_text(&card.content), labels: names.clone() });
        }
        for number in by_number.keys() {
            if !paper.cards.contains_key(&number.to_string()) {
                problems.push(format!("{}: card {number} is not labelled", paper.slug));
            }
        }
    }
    if !problems.is_empty() {
        return Err(format!("the labels do not match the cards or the lists:\n  {}", problems.join("\n  ")));
    }
    Ok((cards, topics))
}

fn find_cards(runs: &[PathBuf], slug: &str) -> Option<PathBuf> {
    let file = format!("{slug}_cards.json");
    fn walk(dir: &Path, file: &str, depth: usize) -> Option<PathBuf> {
        let entries = std::fs::read_dir(dir).ok()?;
        let mut dirs = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name().is_some_and(|n| n == file) {
                return Some(path);
            }
            if depth > 0 && path.is_dir() {
                dirs.push(path);
            }
        }
        dirs.sort();
        dirs.iter().find_map(|d| walk(d, file, depth - 1))
    }
    runs.iter().find_map(|r| walk(r, &file, 3))
}

/// The ways each candidate in `models` is run: at full precision and in 8
/// bits (written beside the model when missing), with the prefixes its
/// authors give for a query and for a passage.
fn embeddings(models: &Path) -> Result<Vec<Embedding>, String> {
    let candidates: &[(&str, Pooling, usize, &[(&str, &str, &str)])] = &[
        ("minilm-l6", Pooling::Mean, 256, &[("", "", "")]),
        ("bge-small-en", Pooling::Cls, 512, &[("", "", ""), ("+instruction", "Represent this sentence for searching relevant passages: ", "")]),
        ("e5-small-multi", Pooling::Mean, 512, &[("+query/passage", "query: ", "passage: "), ("+query/query", "query: ", "query: ")]),
    ];
    let mut out = Vec::new();
    for (name, pooling, max_tokens, prefixes) in candidates {
        let dir = models.join(name);
        if !dir.join(topic_model::WEIGHTS).exists() {
            eprintln!("{name}: not in {} (skipped)", models.display());
            continue;
        }
        let q8 = dir.join(topic_model::WEIGHTS_8BIT);
        if !q8.exists() {
            topic_model::quantize_8bit(&dir.join(topic_model::WEIGHTS), &q8)?;
        }
        for (weights, precision) in [(dir.join(topic_model::WEIGHTS), "f32"), (q8, "q8")] {
            for (suffix, query, passage) in prefixes.iter() {
                out.push(Embedding {
                    label: format!("{name}{suffix} {precision}"),
                    model: name.to_string(),
                    weights: weights.clone(),
                    dir: dir.clone(),
                    spec: ModelSpec { pooling: *pooling, max_tokens: *max_tokens, query_prefix: query.to_string(), passage_prefix: passage.to_string() },
                });
            }
        }
    }
    Ok(out)
}

/// Names an embedding run: the model, its weights and spec, the kind of
/// text and the texts.
fn cache_key(embedding: &Embedding, kind: &str, texts: &[String]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(embedding.label.as_bytes());
    hash.update(embedding.weights.to_string_lossy().as_bytes());
    hash.update(serde_json::to_string(&embedding.spec).unwrap_or_default().as_bytes());
    hash.update(kind.as_bytes());
    for text in texts {
        hash.update([0u8]);
        hash.update(text.as_bytes());
    }
    hash.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn read_vectors(file: &Path, count: usize) -> Option<Vec<Vec<f32>>> {
    let bytes = std::fs::read(file).ok()?;
    let n = u32::from_le_bytes(bytes.get(0..4)?.try_into().ok()?) as usize;
    let dim = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    if n != count || bytes.len() != 8 + 4 * n * dim {
        return None;
    }
    let floats: Vec<f32> = bytes[8..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    Some(floats.chunks(dim).map(<[f32]>::to_vec).collect())
}

fn write_vectors(file: &Path, vectors: &[Vec<f32>]) -> Result<(), String> {
    let dim = vectors.first().map_or(0, Vec::len);
    let mut bytes = Vec::with_capacity(8 + 4 * vectors.len() * dim);
    bytes.extend((vectors.len() as u32).to_le_bytes());
    bytes.extend((dim as u32).to_le_bytes());
    for v in vectors {
        for x in v {
            bytes.extend(x.to_le_bytes());
        }
    }
    std::fs::write(file, bytes).map_err(|e| e.to_string())
}

/// Each card's topics, most probable first, scored against its subject's
/// topics (or its module's, for scope "module"; `described`: the topic
/// vectors are of names with descriptions); with neighbours, the cards of
/// the subject's other papers stand as tagged cards, with `examples` (by
/// card) as their topics: the labels for a user's tags, or the model's own.
#[allow(clippy::too_many_arguments)]
fn score_all(cards: &[Card], vectors: &[Vec<f32>], topics: &[Topic], topic_vectors: &[Vec<f32>], described: bool, scope: &str, params: &ScoringParams, examples: &[Vec<String>]) -> Vec<Vec<ScoredTopic>> {
    cards
        .iter()
        .enumerate()
        .map(|(i, card)| {
            let candidates: Vec<TopicVector> = topics
                .iter()
                .zip(topic_vectors)
                .filter(|(t, _)| t.subject == card.subject && (scope == "subject" || t.module == card.module))
                .map(|(t, v)| TopicVector { name: t.name.clone(), vector: v.clone(), described: described && !t.description.trim().is_empty() })
                .collect();
            // Two modules of a subject can share a topic name: one candidate a name.
            let mut seen = std::collections::HashSet::new();
            let candidates: Vec<TopicVector> = candidates.into_iter().filter(|t| seen.insert(t.name.clone())).collect();
            let tagged: Vec<TaggedCard> = if params.neighbours > 0 {
                cards
                    .iter()
                    .zip(vectors)
                    .zip(examples)
                    .filter(|((c, _), topics)| c.subject == card.subject && c.paper != card.paper && !topics.is_empty())
                    .map(|((_, v), topics)| TaggedCard { vector: v.clone(), topics: topics.clone() })
                    .collect()
            } else {
                Vec::new()
            };
            score_topics(&vectors[i], &card.text, &candidates, &tagged, params)
        })
        .collect()
}

#[derive(Serialize, Clone)]
struct Measure {
    embedding: String,
    model: String,
    topics: String,
    scope: String,
    /// Tagged cards consulted (0: none), and the offset taken from their
    /// similarity.
    neighbours: usize,
    neighbour_offset: f32,
    temperature: f32,
    name_bonus: f32,
    embed_seconds: f32,
    cards: usize,
    labelled: usize,
    top1: f32,
    top3: f32,
    /// At each precision aimed for: the lowest probability at which the top
    /// topic is assigned with that share of assigned topics right, over all
    /// cards, and each subject decided at the threshold chosen on the other
    /// subjects' cards.
    targets: Vec<Target>,
    per_subject: BTreeMap<String, SubjectMeasure>,
}

#[derive(Serialize, Clone)]
struct Target {
    precision: f32,
    threshold: Option<f32>,
    assigned: usize,
    assigned_right: usize,
    held_out_assigned: usize,
    held_out_right: usize,
}

#[derive(Serialize, Clone, Default)]
struct SubjectMeasure {
    cards: usize,
    labelled: usize,
    top1: usize,
    top3: usize,
    /// At 95% precision.
    assigned: usize,
    assigned_right: usize,
}

const PRECISIONS: [f32; 4] = [0.95, 0.96, 0.97, 0.98];

/// The lowest threshold whose assignments are at least `precision` right,
/// from (probability of the top topic, whether it is right) pairs.
fn threshold(decided: &[(f32, bool)], precision: f32) -> Option<f32> {
    let mut sorted = decided.to_vec();
    sorted.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (mut right, mut best) = (0usize, None);
    for (n, (p, ok)) in sorted.iter().enumerate() {
        right += *ok as usize;
        // Only where the next card's probability differs: a threshold takes
        // every card at its value.
        if sorted.get(n + 1).is_some_and(|next| next.0 == *p) {
            continue;
        }
        if right as f32 >= precision * (n + 1) as f32 {
            best = Some(*p);
        }
    }
    best
}

impl Measure {
    fn of(embedding: &Embedding, topics: &str, scope: &str, params: ScoringParams, embed_seconds: f32, cards: &[Card], scored: &[Vec<ScoredTopic>]) -> Self {
        let decided: Vec<(f32, bool)> = cards.iter().zip(scored).map(|(c, s)| s.first().map_or((0.0, false), |t| (t.probability, c.labels.contains(&t.name)))).collect();
        let subjects: std::collections::BTreeSet<&str> = cards.iter().map(|c| c.subject.as_str()).collect();
        let targets: Vec<Target> = PRECISIONS
            .iter()
            .map(|&precision| {
                let t = threshold(&decided, precision);
                let (assigned, assigned_right) = decided.iter().filter(|(p, _)| t.is_some_and(|t| *p >= t)).fold((0, 0), |(a, r), (_, ok)| (a + 1, r + *ok as usize));
                // Leave one subject out: its threshold comes from the others.
                let (mut held_out_assigned, mut held_out_right) = (0, 0);
                for subject in &subjects {
                    let others: Vec<(f32, bool)> = cards.iter().zip(&decided).filter(|(c, _)| c.subject != *subject).map(|(_, d)| *d).collect();
                    if let Some(t) = threshold(&others, precision) {
                        for (_, (p, ok)) in cards.iter().zip(&decided).filter(|(c, _)| c.subject == *subject) {
                            if *p >= t {
                                held_out_assigned += 1;
                                held_out_right += *ok as usize;
                            }
                        }
                    }
                }
                Target { precision, threshold: t, assigned, assigned_right, held_out_assigned, held_out_right }
            })
            .collect();
        let at95 = targets[0].threshold;
        let mut per_subject: BTreeMap<String, SubjectMeasure> = BTreeMap::new();
        for ((card, s), (p, ok)) in cards.iter().zip(scored).zip(&decided) {
            let m = per_subject.entry(card.subject.clone()).or_default();
            m.cards += 1;
            if !card.labels.is_empty() {
                m.labelled += 1;
                m.top1 += s.first().is_some_and(|t| card.labels.contains(&t.name)) as usize;
                m.top3 += s.iter().take(3).any(|t| card.labels.contains(&t.name)) as usize;
            }
            if at95.is_some_and(|t| *p >= t) {
                m.assigned += 1;
                m.assigned_right += *ok as usize;
            }
        }
        let labelled = per_subject.values().map(|m| m.labelled).sum::<usize>();
        let sum = |f: fn(&SubjectMeasure) -> usize| per_subject.values().map(f).sum::<usize>();
        Measure {
            embedding: embedding.label.clone(),
            model: embedding.model.clone(),
            topics: topics.to_string(),
            scope: scope.to_string(),
            neighbours: params.neighbours,
            neighbour_offset: params.neighbour_offset,
            temperature: params.temperature,
            name_bonus: params.name_bonus,
            embed_seconds,
            cards: cards.len(),
            labelled,
            top1: sum(|m| m.top1) as f32 / labelled.max(1) as f32,
            top3: sum(|m| m.top3) as f32 / labelled.max(1) as f32,
            targets,
            per_subject,
        }
    }

    fn coverage(&self) -> f32 {
        self.targets[0].assigned as f32 / self.cards.max(1) as f32
    }

    fn held_out_precision(&self, target: usize) -> f32 {
        let t = &self.targets[target];
        t.held_out_right as f32 / t.held_out_assigned.max(1) as f32
    }
}

fn pct(x: f32) -> String {
    format!("{:.1}%", 100.0 * x)
}

fn write_report(out: &Path, results: &[Measure], cards: &[Card]) -> Result<(), String> {
    std::fs::write(out.join("results.json"), serde_json::to_string(results).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut md = String::new();
    md.push_str(&format!("# Topic evaluation\n\n{} cards ({} with topics). Top-1: the most probable topic is a right one. Top-3: a right one is among the three most probable. Assigned: cards whose top topic reaches the threshold at which 95% of assigned topics are right; held out: each subject decided at the threshold chosen on the others.\n\n", cards.len(), cards.iter().filter(|c| !c.labels.is_empty()).count()));
    md.push_str("## Best of each way of running a model\n\nThe row with the most cards assigned at 95% precision (ties: higher top-3), per embedding, topic form and signal, over temperatures, name bonuses and (with tagged cards) the number of tagged cards and their offset, subject-wide.\n\n");
    md.push_str("| embedding | topics | tagged cards | top-1 | top-3 | threshold | assigned | precision | held-out precision | held-out assigned | temperature | name bonus | embed s |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
    let mut groups: BTreeMap<(String, String, bool), &Measure> = BTreeMap::new();
    for m in results.iter().filter(|m| m.scope == "subject") {
        let key = (m.embedding.clone(), m.topics.clone(), m.neighbours > 0);
        let better = groups.get(&key).is_none_or(|b| (m.targets[0].assigned, (m.top3 * 1e4) as i64) > (b.targets[0].assigned, (b.top3 * 1e4) as i64));
        if better {
            groups.insert(key, m);
        }
    }
    let row = |m: &Measure| {
        let t = &m.targets[0];
        format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {:.1} |\n",
            m.embedding,
            m.topics,
            if m.neighbours > 0 { format!("{} (offset {})", m.neighbours, m.neighbour_offset) } else { "no".into() },
            pct(m.top1),
            pct(m.top3),
            t.threshold.map_or("—".into(), |t| format!("{t:.3}")),
            pct(m.coverage()),
            if t.assigned > 0 { pct(t.assigned_right as f32 / t.assigned as f32) } else { "—".into() },
            if t.held_out_assigned > 0 { pct(m.held_out_precision(0)) } else { "—".into() },
            pct(t.held_out_assigned as f32 / m.cards.max(1) as f32),
            m.temperature,
            m.name_bonus,
            m.embed_seconds
        )
    };
    for m in groups.values() {
        md.push_str(&row(m));
    }
    md.push_str("\n## Subject-wide or module-only\n\nThe same settings with each card scored against its paper's module only (as the import's module choice would allow).\n\n| embedding | topics | tagged cards | top-1 subject | top-1 module | top-3 subject | top-3 module | assigned subject | assigned module |\n|---|---|---|---|---|---|---|---|---|\n");
    for ((embedding, topics, _), m) in &groups {
        if let Some(module) = results.iter().find(|r| r.scope == "module" && &r.embedding == embedding && &r.topics == topics && r.neighbours == m.neighbours && r.neighbour_offset == m.neighbour_offset && r.temperature == m.temperature && r.name_bonus == m.name_bonus) {
            md.push_str(&format!("| {embedding} | {topics} | {} | {} | {} | {} | {} | {} | {} |\n", m.neighbours, pct(m.top1), pct(module.top1), pct(m.top3), pct(module.top3), pct(m.coverage()), pct(module.coverage())));
        }
    }
    if let Some(best) = groups.values().max_by_key(|m| (m.targets[0].assigned, (m.top3 * 1e4) as i64)) {
        md.push_str(&format!("\n## The best: {} / {} / tagged cards {} (offset {}) / temperature {} / name bonus {}\n\nAt each precision aimed for, on all cards and held out by subject:\n\n| aimed for | threshold | assigned | precision | held-out assigned | held-out precision |\n|---|---|---|---|---|---|\n", best.embedding, best.topics, best.neighbours, best.neighbour_offset, best.temperature, best.name_bonus));
        for (i, t) in best.targets.iter().enumerate() {
            md.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} |\n",
                pct(t.precision),
                t.threshold.map_or("—".into(), |x| format!("{x:.3}")),
                pct(t.assigned as f32 / best.cards as f32),
                pct(t.assigned_right as f32 / t.assigned.max(1) as f32),
                pct(t.held_out_assigned as f32 / best.cards as f32),
                pct(best.held_out_precision(i))
            ));
        }
        md.push_str("\nBy subject (assigned at 95%):\n\n| subject | cards | top-1 | top-3 | assigned | right |\n|---|---|---|---|---|---|\n");
        for (subject, s) in &best.per_subject {
            md.push_str(&format!("| {subject} | {} | {} | {} | {} | {} |\n", s.cards, pct(s.top1 as f32 / s.labelled.max(1) as f32), pct(s.top3 as f32 / s.labelled.max(1) as f32), s.assigned, s.assigned_right));
        }
    }
    std::fs::write(out.join("summary.md"), md).map_err(|e| e.to_string())?;
    eprintln!("report: {}", out.join("summary.md").display());
    Ok(())
}

/// The lower end of the 95% (Wilson) interval of a share `right` of `n`.
fn wilson_low(right: usize, n: usize) -> f32 {
    if n == 0 {
        return 0.0;
    }
    let (n, p, z) = (n as f64, right as f64 / n as f64, 1.96f64);
    ((p + z * z / (2.0 * n) - z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt()) / (1.0 + z * z / n)) as f32
}

/// Counts of one way of running the shipped model, overall or in a subject.
#[derive(Default, Clone, Copy)]
struct Tally {
    cards: usize,
    top1: usize,
    top3: usize,
    assigned: usize,
    right: usize,
    suggested: usize,
    suggested_right: usize,
}

impl Tally {
    /// A card's topics as scored, decided as the app decides them.
    fn add(&mut self, labels: &[String], scored: &[ScoredTopic], threshold: f32) {
        let top1 = scored.first().is_some_and(|t| labels.contains(&t.name));
        let top3 = scored.iter().take(3).any(|t| labels.contains(&t.name));
        self.cards += 1;
        self.top1 += top1 as usize;
        self.top3 += top3 as usize;
        let decision = decide(scored, scored.len(), Some(threshold));
        if decision.assigned.is_empty() {
            self.suggested += 1;
            self.suggested_right += decision.suggested.iter().any(|t| labels.contains(t)) as usize;
        } else {
            self.assigned += 1;
            self.right += decision.assigned.iter().all(|t| labels.contains(t)) as usize;
        }
    }
}

/// The model in `dir` as the app runs it (its weights, spec and calibration
/// from `topic-model.json`, and the app's own decision), on the labelled
/// cards: in a library whose subject has tagged cards (the labelled cards of
/// its other papers), in one whose tagged cards carry the model's own tags
/// (papers imported and left as tagged), in a new one (none), and with bare
/// topic names (no descriptions). Written to `out`/shipped.md.
fn measure_shipped(dir: &Path, cards: &[Card], topics: &[Topic], out: &Path) -> Result<(), String> {
    let file = ModelFile::read(dir)?;
    let c = file.calibration;
    let started = Instant::now();
    let model = TopicModel::load(dir)?;
    let card_vectors = model.embed_queries(&cards.iter().map(|c| c.text.as_str()).collect::<Vec<_>>())?;
    let topic_texts: Vec<String> = topics.iter().map(|t| topic_text(&t.name, Some(&t.description))).collect();
    let topic_vectors = model.embed_passages(&topic_texts.iter().map(String::as_str).collect::<Vec<_>>())?;
    let name_texts: Vec<String> = topics.iter().map(|t| topic_text(&t.name, None)).collect();
    let name_vectors = model.embed_passages(&name_texts.iter().map(String::as_str).collect::<Vec<_>>())?;
    let seconds = started.elapsed().as_secs_f32();
    let scope = match c.scope {
        Scope::Subject => "subject",
        Scope::Module => "module",
    };
    let params = |neighbours: usize| ScoringParams { temperature: c.temperature, neighbours, neighbour_offset: c.neighbour_offset, name_bonus: c.name_bonus };
    let labels: Vec<Vec<String>> = cards.iter().map(|c| c.labels.clone()).collect();
    // The tags the model gives each card by itself, in a new library.
    let own: Vec<Vec<String>> = score_all(cards, &card_vectors, topics, &topic_vectors, true, scope, &params(0), &labels)
        .iter()
        .map(|s| decide(s, s.len(), Some(c.threshold)).assigned)
        .collect();
    let libraries: [(&str, Vec<Vec<ScoredTopic>>); 4] = [
        ("tagged cards (the subject's other papers, as labelled)", score_all(cards, &card_vectors, topics, &topic_vectors, true, scope, &params(c.neighbours), &labels)),
        ("tagged cards carrying the model's own tags", score_all(cards, &card_vectors, topics, &topic_vectors, true, scope, &params(c.neighbours), &own)),
        ("a new library (no tagged cards)", score_all(cards, &card_vectors, topics, &topic_vectors, true, scope, &params(0), &labels)),
        ("bare topic names (no descriptions), new library", score_all(cards, &card_vectors, topics, &name_vectors, false, scope, &params(0), &labels)),
    ];
    let mut overall = Vec::new();
    let mut by_subject: BTreeMap<String, Vec<Tally>> = BTreeMap::new();
    for (i, (_, scored)) in libraries.iter().enumerate() {
        let mut all = Tally::default();
        for (card, s) in cards.iter().zip(scored.iter()) {
            all.add(&card.labels, s, c.threshold);
            by_subject.entry(card.subject.clone()).or_insert_with(|| vec![Tally::default(); libraries.len()])[i].add(&card.labels, s, c.threshold);
        }
        overall.push(all);
    }
    let share = |a: usize, n: usize| pct(a as f32 / n.max(1) as f32);
    let mut md = format!(
        "# The shipped topic model\n\n`{}` from {}: {} labelled cards and {} topics embedded in {seconds:.1} s. Calibration: temperature {}, threshold {}, {} nearest tagged cards (offset {}), name bonus {}, {scope}-wide.\n\nAssigned: the top topic reaches the threshold; precision is the share of assigned topics that are right, with the lower end of its 95% interval. Suggested: the other cards, which show their three most probable topics.\n\n| library | top-1 | top-3 | assigned | precision | (95% interval from) | suggested with a right one |\n|---|---|---|---|---|---|---|\n",
        file.name,
        dir.display(),
        cards.len(),
        topics.len(),
        c.temperature,
        c.threshold,
        c.neighbours,
        c.neighbour_offset,
        c.name_bonus
    );
    for ((label, _), t) in libraries.iter().zip(&overall) {
        md.push_str(&format!(
            "| {label} | {} | {} | {} ({}) | {} | {} | {} |\n",
            share(t.top1, t.cards),
            share(t.top3, t.cards),
            share(t.assigned, t.cards),
            t.assigned,
            share(t.right, t.assigned),
            pct(wilson_low(t.right, t.assigned)),
            share(t.suggested_right, t.suggested)
        ));
    }
    md.push_str("\n## By subject\n\n| subject | cards | top-1 | top-3 | assigned, right (tagged cards) | assigned, right (the model's own tags) | assigned, right (new library) |\n|---|---|---|---|---|---|---|\n");
    for (subject, t) in &by_subject {
        md.push_str(&format!(
            "| {subject} | {} | {} | {} | {}, {} | {}, {} | {}, {} |\n",
            t[0].cards,
            share(t[0].top1, t[0].cards),
            share(t[0].top3, t[0].cards),
            t[0].assigned,
            t[0].right,
            t[1].assigned,
            t[1].right,
            t[2].assigned,
            t[2].right
        ));
    }
    std::fs::write(out.join("shipped.md"), &md).map_err(|e| e.to_string())?;
    for ((label, _), t) in libraries.iter().zip(&overall) {
        eprintln!(
            "{label}: top-1 {}, top-3 {}, assigned {} ({}) at {} precision (95% interval from {})",
            share(t.top1, t.cards),
            share(t.top3, t.cards),
            share(t.assigned, t.cards),
            t.assigned,
            share(t.right, t.assigned),
            pct(wilson_low(t.right, t.assigned))
        );
    }
    eprintln!("report: {}", out.join("shipped.md").display());
    Ok(())
}

/// Embeds a few sentences with a model folder's full-precision and 8-bit
/// weights and prints their similarities, as a check that it runs.
fn probe(dir: &Path) -> Result<(), String> {
    let texts = [
        "Explain how the rate of photosynthesis depends on light intensity.",
        "Photosynthesis: the light-dependent reactions and limiting factors such as light intensity and carbon dioxide.",
        "Respiration: glycolysis, the Krebs cycle and oxidative phosphorylation.",
        "Explore how Shakespeare presents ambition in Macbeth.",
        "La pollution et le recyclage protègent la planète.",
        "The environment: pollution, recycling and climate change.",
    ];
    let q8 = dir.join(topic_model::WEIGHTS_8BIT);
    if !q8.exists() {
        topic_model::quantize_8bit(&dir.join(topic_model::WEIGHTS), &q8)?;
    }
    let spec: ModelSpec = serde_json::from_slice(&std::fs::read(dir.join(topic_model::SPEC_FILE)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut all = Vec::new();
    for weights in [dir.join(topic_model::WEIGHTS), q8] {
        let started = Instant::now();
        let model = TopicModel::load_with(dir, &weights, spec.clone())?;
        let loaded = started.elapsed().as_secs_f32();
        let vectors = model.embed_queries(&texts)?;
        println!("{}: loaded in {loaded:.2} s, embedded {} texts in {:.2} s", weights.display(), texts.len(), started.elapsed().as_secs_f32() - loaded);
        for i in 0..texts.len() {
            let row: Vec<String> = (0..texts.len()).map(|j| format!("{:.3}", topic_model::similarity(&vectors[i], &vectors[j]))).collect();
            println!("  {}  {}", row.join(" "), &texts[i][..30.min(texts[i].len())]);
        }
        all.push(vectors);
    }
    let agreement: Vec<f32> = all[0].iter().zip(&all[1]).map(|(a, b)| topic_model::similarity(a, b)).collect();
    println!("full precision vs 8-bit, cosine per text: {agreement:?}");
    Ok(())
}
