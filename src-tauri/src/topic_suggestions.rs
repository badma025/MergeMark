//! Topics for cards from the local topic model (topic_model.rs): assigned
//! when the model is confident, otherwise suggested on the card, where one
//! click accepts a suggestion and another dismisses it. Accepted and
//! user-made tags teach it: the tagged cards of a subject are compared too.
//!
//! The model and its vectors never leave the computer. A topic's vector (of
//! its name and description) and a card's are kept in the library
//! (`topic_vectors`, `card_vectors`), each with the model and the text it was
//! computed from, so a text is embedded again only when it changes.

use crate::topic_model::{Calibration, ModelFile, Scope, TopicModel};
use crate::topic_scoring::{card_text, decide, score_topics, topic_text, Decision, ScoredTopic, ScoringParams, TaggedCard, TopicVector, SUGGESTIONS};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// What turns texts into vectors for topic suggestions: the topic model, or
/// a stand-in in tests.
pub trait Embedder: Send + Sync {
    /// Names the model: vectors kept from another model are computed again.
    fn id(&self) -> &str;
    fn calibration(&self) -> Calibration;
    fn embed_cards(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String>;
    fn embed_topics(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String>;
}

/// The topic model in a folder, with its name and calibration.
pub struct LoadedModel {
    model: TopicModel,
    file: ModelFile,
}

impl LoadedModel {
    /// Loads the model in `dir`, preferring its 8-bit weights.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let file = ModelFile::read(dir)?;
        let weights = [crate::topic_model::WEIGHTS_8BIT, crate::topic_model::WEIGHTS].iter().map(|w| dir.join(w)).find(|p| p.exists());
        let weights = weights.ok_or_else(|| format!("no weights in {}", dir.display()))?;
        let model = TopicModel::load_with(dir, &weights, file.spec.clone())?;
        Ok(Self { model, file })
    }
}

impl Embedder for LoadedModel {
    fn id(&self) -> &str {
        &self.file.name
    }
    fn calibration(&self) -> Calibration {
        self.file.calibration
    }
    fn embed_cards(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        self.model.embed_queries(texts)
    }
    fn embed_topics(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        self.model.embed_passages(texts)
    }
}

/// The app's topic model, loaded the first time it is needed. A model that
/// is missing or does not load leaves imports working, without topics.
pub struct TopicModelSlot {
    dir: Option<PathBuf>,
    loaded: OnceLock<Result<Arc<dyn Embedder>, String>>,
}

impl TopicModelSlot {
    /// The model in `dir` (none: the app has no topic model).
    pub fn from_dir(dir: Option<PathBuf>) -> Self {
        Self { dir, loaded: OnceLock::new() }
    }

    /// A model already loaded (tests).
    pub fn with(embedder: Arc<dyn Embedder>) -> Self {
        let slot = Self::from_dir(None);
        let _ = slot.loaded.set(Ok(embedder));
        slot
    }

    /// The model, loading it the first time (this blocks: call it from a
    /// blocking thread).
    pub fn get(&self) -> Result<Arc<dyn Embedder>, String> {
        self.loaded
            .get_or_init(|| match &self.dir {
                Some(dir) => LoadedModel::load(dir).map(|m| Arc::new(m) as Arc<dyn Embedder>),
                None => Err("MergeMark's topic model is not installed".into()),
            })
            .clone()
    }

    /// The model, loaded on a blocking thread.
    pub async fn load(self: &Arc<Self>) -> Result<Arc<dyn Embedder>, String> {
        let slot = Arc::clone(self);
        tokio::task::spawn_blocking(move || slot.get()).await.map_err(|e| e.to_string())?
    }
}

/// Topic names from a card's JSON array column (none when it is empty or
/// unreadable).
pub fn names(json: Option<&str>) -> Vec<String> {
    json.and_then(|j| serde_json::from_str::<Vec<String>>(j).ok()).unwrap_or_default()
}

pub fn json(names: &[String]) -> String {
    serde_json::to_string(names).unwrap_or_else(|_| "[]".into())
}

fn text_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn to_blob(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn from_blob(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

/// Which vectors a table keeps.
#[derive(Clone, Copy)]
enum Kept {
    Topics,
    Cards,
}

impl Kept {
    fn table(self) -> (&'static str, &'static str) {
        match self {
            Kept::Topics => ("topic_vectors", "topic_id"),
            Kept::Cards => ("card_vectors", "question_id"),
        }
    }
}

/// The vectors of `items` (key, text): kept ones read back, the others
/// embedded and kept.
async fn vectors(pool: &SqlitePool, embedder: &Arc<dyn Embedder>, kept: Kept, items: &[(String, String)]) -> Result<HashMap<String, Vec<f32>>, String> {
    let (table, key) = kept.table();
    let mut out = HashMap::new();
    let mut missing = Vec::new();
    for chunk in items.chunks(400) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!("SELECT {key}, text_hash, vector FROM {table} WHERE model = ? AND {key} IN ({marks})");
        let mut query = sqlx::query_as::<_, (String, String, Vec<u8>)>(&sql).bind(embedder.id());
        for (id, _) in chunk {
            query = query.bind(id);
        }
        let rows: HashMap<String, (String, Vec<u8>)> = query.fetch_all(pool).await.map_err(|e| e.to_string())?.into_iter().map(|(id, hash, blob)| (id, (hash, blob))).collect();
        for (id, text) in chunk {
            match rows.get(id) {
                Some((hash, blob)) if *hash == text_hash(text) => {
                    out.insert(id.clone(), from_blob(blob));
                }
                _ => missing.push((id.clone(), text.clone())),
            }
        }
    }
    if !missing.is_empty() {
        let texts: Vec<String> = missing.iter().map(|(_, t)| t.clone()).collect();
        let model = Arc::clone(embedder);
        let embedded = tokio::task::spawn_blocking(move || {
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            match kept {
                Kept::Topics => model.embed_topics(&refs),
                Kept::Cards => model.embed_cards(&refs),
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
        for ((id, text), vector) in missing.iter().zip(embedded) {
            sqlx::query(&format!("INSERT OR REPLACE INTO {table} ({key}, model, text_hash, vector) VALUES (?, ?, ?, ?)"))
                .bind(id)
                .bind(embedder.id())
                .bind(text_hash(text))
                .bind(to_blob(&vector))
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            out.insert(id.clone(), vector);
        }
        tx.commit().await.map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Keeps the vectors of cards already embedded (at import, or on save).
pub async fn keep_card_vectors(pool: &SqlitePool, embedder: &Arc<dyn Embedder>, cards: &[(String, String, Vec<f32>)]) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    for (id, content, vector) in cards {
        sqlx::query("INSERT OR REPLACE INTO card_vectors (question_id, model, text_hash, vector) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(embedder.id())
            .bind(text_hash(&card_text(content)))
            .bind(to_blob(vector))
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())
}

/// Tagged cards of a subject compared with each new card, most recent first.
const TAGGED_CARDS: i64 = 200;

/// What a card gets: topics assigned, or suggested, and its vector (kept
/// for comparing later cards with it).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TopicOutcome {
    pub assigned: Vec<String>,
    pub suggested: Vec<String>,
    pub vector: Vec<f32>,
}

/// A card to classify: its content, its topics and the topics its user
/// dismissed (neither is suggested again).
pub struct CardInput<'a> {
    pub content: &'a str,
    pub topics: &'a [String],
    pub dismissed: &'a [String],
}

/// A subject's topics prepared for scoring cards: each topic's vector and
/// the subject's tagged cards with theirs.
pub struct Classifier {
    embedder: Arc<dyn Embedder>,
    topics: Vec<TopicVector>,
    tagged: Vec<TaggedCard>,
    auto_assign: bool,
}

impl Classifier {
    /// The classifier for `subject` (and, when the model compares a card
    /// with its module's topics only, `module`), or none when there is no
    /// topic to compare with. The cards of `exclude_paper` are not among the
    /// tagged cards (an import of that paper replaces them).
    pub async fn prepare(pool: &SqlitePool, embedder: Arc<dyn Embedder>, subject: &str, module: Option<&str>, exclude_paper: Option<&str>) -> Result<Option<Self>, String> {
        let module = match embedder.calibration().scope {
            Scope::Module => module,
            Scope::Subject => None,
        };
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT t.id, t.name, t.description FROM topics t JOIN modules m ON m.id = t.module_id JOIN subjects s ON s.id = m.subject_id \
             WHERE (trim(s.name) = trim(?1) COLLATE NOCASE OR s.id = ?1) AND (?2 IS NULL OR trim(m.name) = trim(?2) COLLATE NOCASE OR m.id = ?2) \
             ORDER BY m.name, t.name",
        )
        .bind(subject)
        .bind(module)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
        // Two modules can share a topic name: a card is tagged with names.
        let mut seen = std::collections::HashSet::new();
        let rows: Vec<_> = rows.into_iter().filter(|(_, name, _)| seen.insert(name.trim().to_lowercase())).collect();
        if rows.is_empty() {
            return Ok(None);
        }
        let items: Vec<(String, String)> = rows.iter().map(|(id, name, description)| (id.clone(), topic_text(name, description.as_deref()))).collect();
        let topic_vectors = vectors(pool, &embedder, Kept::Topics, &items).await?;
        let topics = rows
            .iter()
            .filter_map(|(id, name, description)| {
                let described = description.as_deref().is_some_and(|d| !d.trim().is_empty());
                topic_vectors.get(id).map(|v| TopicVector { name: name.trim().to_string(), vector: v.clone(), described })
            })
            .collect();

        let tagged_rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT id, content, topics FROM questions WHERE trim(subject) = trim(?) COLLATE NOCASE \
             AND topics IS NOT NULL AND topics NOT IN ('', '[]', ?) AND (? IS NULL OR COALESCE(paper_name, '') != ?) \
             ORDER BY rowid DESC LIMIT ?",
        )
        .bind(subject)
        .bind(json(&[NEEDS_REVIEW.to_string()]))
        .bind(exclude_paper)
        .bind(exclude_paper)
        .bind(TAGGED_CARDS)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
        let items: Vec<(String, String)> = tagged_rows.iter().map(|(id, content, _)| (id.clone(), card_text(content))).collect();
        let card_vectors = vectors(pool, &embedder, Kept::Cards, &items).await?;
        let tagged = tagged_rows
            .into_iter()
            .filter_map(|(id, _, topics)| card_vectors.get(&id).map(|v| TaggedCard { vector: v.clone(), topics: names(topics.as_deref()) }))
            .collect();

        let auto_assign = auto_assign(pool).await?;
        Ok(Some(Self { embedder, topics, tagged, auto_assign }))
    }

    fn params(&self) -> (ScoringParams, f32) {
        let c = self.embedder.calibration();
        (ScoringParams { temperature: c.temperature, neighbours: c.neighbours, neighbour_offset: c.neighbour_offset, name_bonus: c.name_bonus }, c.threshold)
    }

    /// Topics for each card, as [`decide`] gives them: one assigned when the
    /// model is confident (and automatic tagging is on, and the card has no
    /// topic), otherwise the best few suggested. A topic the card has, or
    /// that its user dismissed, is not suggested.
    pub fn classify(&self, cards: &[CardInput]) -> Result<Vec<TopicOutcome>, String> {
        let texts: Vec<String> = cards.iter().map(|c| card_text(c.content)).collect();
        let vectors = self.embedder.embed_cards(&texts.iter().map(String::as_str).collect::<Vec<_>>())?;
        let (params, threshold) = self.params();
        Ok(cards
            .iter()
            .zip(texts.iter().zip(vectors))
            .map(|(card, (text, vector))| {
                let mut scored = score_topics(&vector, text, &self.topics, &self.tagged, &params);
                scored.retain(|s| !card.topics.contains(&s.name) && !card.dismissed.contains(&s.name));
                let threshold = (self.auto_assign && card.topics.is_empty()).then_some(threshold);
                let Decision { assigned, suggested } = decide(&scored, self.topics.len(), threshold);
                TopicOutcome { assigned, suggested, vector }
            })
            .collect())
    }

    /// The most probable topics for a text being written, best first.
    pub fn suggest(&self, text: &str) -> Result<Vec<ScoredTopic>, String> {
        let text = card_text(text);
        let vector = self.embedder.embed_cards(&[&text])?.remove(0);
        let (params, _) = self.params();
        Ok(score_topics(&vector, &text, &self.topics, &self.tagged, &params).into_iter().take(SUGGESTIONS).collect())
    }
}

impl Classifier {
    pub fn embedder(&self) -> &Arc<dyn Embedder> {
        &self.embedder
    }
}

/// The topic model prepared for an import or another task on a subject's
/// cards, or why there is none: no model, or no topics in the subject.
pub struct Prepared {
    pub classifier: Option<Arc<Classifier>>,
    pub note: Option<String>,
}

pub const NO_TOPICS: &str = "This subject has no topics yet: add some in Settings → Curriculum Taxonomy and MergeMark will suggest them.";

/// Prepares the topic model for `subject` (loading the model the first
/// time), comparing with its tagged cards except `exclude_paper`'s.
pub async fn prepare(state: &crate::AppState, subject: &str, module: Option<&str>, exclude_paper: Option<&str>) -> Prepared {
    let failed = |e: String| Prepared { classifier: None, note: Some(format!("Topics were not suggested: {e}.")) };
    let embedder = match state.topic_model.load().await {
        Ok(embedder) => embedder,
        Err(e) => return failed(e),
    };
    let pool = state.db.lock().await.clone();
    match Classifier::prepare(&pool, embedder, subject, module, exclude_paper).await {
        Ok(Some(classifier)) => Prepared { classifier: Some(Arc::new(classifier)), note: None },
        Ok(None) => Prepared { classifier: None, note: Some(NO_TOPICS.into()) },
        Err(e) => failed(e),
    }
}

/// The topic that stands for "no topic" on a card an import could not read.
pub const NEEDS_REVIEW: &str = "Needs Review";

/// A card's topics and suggestions as an import of it leaves them: the
/// topics it has (a user's, or an earlier import's) are kept with their
/// suggestions; a card with none takes the import's, less the topics its
/// user took off it or dismissed.
pub fn merge_imported(existing: Option<(Option<String>, Option<String>, Option<String>)>, topics: Vec<String>, suggested: Vec<String>) -> (Vec<String>, Vec<String>) {
    let Some((old_topics, old_suggested, dismissed)) = existing else {
        return (topics, suggested);
    };
    let old_topics = names(old_topics.as_deref());
    if !old_topics.is_empty() && old_topics != [NEEDS_REVIEW] {
        return (old_topics, names(old_suggested.as_deref()));
    }
    let dismissed = names(dismissed.as_deref());
    let allowed = |t: &String| !dismissed.contains(t);
    (topics.into_iter().filter(allowed).collect(), suggested.into_iter().filter(allowed).collect())
}

impl crate::pipeline::TopicClassifier for Classifier {
    fn classify(&self, contents: &[&str]) -> Result<Vec<TopicOutcome>, String> {
        let cards: Vec<CardInput> = contents.iter().map(|content| CardInput { content, topics: &[], dismissed: &[] }).collect();
        Classifier::classify(self, &cards)
    }
}

const AUTO_ASSIGN_KEY: &str = "topics_auto_assign";

/// Whether confident topics are assigned (the default) or only suggested.
pub async fn auto_assign(pool: &SqlitePool) -> Result<bool, String> {
    let value: Option<String> = sqlx::query_scalar("SELECT value FROM meta WHERE key = ?").bind(AUTO_ASSIGN_KEY).fetch_optional(pool).await.map_err(|e| e.to_string())?;
    Ok(value.as_deref() != Some("0"))
}

pub async fn set_auto_assign(pool: &SqlitePool, on: bool) -> Result<(), String> {
    sqlx::query("INSERT OR REPLACE INTO meta (key, value) VALUES (?, ?)").bind(AUTO_ASSIGN_KEY).bind(if on { "1" } else { "0" }).execute(pool).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// What the action on cards without topics did.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UntaggedSummary {
    /// Cards with no topic, that were looked at.
    pub cards: usize,
    pub assigned: usize,
    pub suggested: usize,
    /// Subjects whose cards were left: they have no topics.
    pub subjects_without_topics: Vec<String>,
}

/// Gives the library's cards that have no topic their topics, or fresh
/// suggestions (after the topic lists change, say), subject by subject,
/// telling `progress` (cards done, cards in all) as it goes.
pub async fn suggest_for_untagged(pool: &SqlitePool, embedder: Arc<dyn Embedder>, progress: impl Fn(usize, usize)) -> Result<UntaggedSummary, String> {
    let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, subject, content, dismissed_topics FROM questions \
         WHERE (topics IS NULL OR topics IN ('', '[]')) AND trim(content) != '' \
         ORDER BY subject, rowid",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut summary = UntaggedSummary { cards: rows.len(), ..Default::default() };
    let mut done = 0;
    progress(done, rows.len());
    let mut by_subject: Vec<(String, Vec<&(String, String, String, Option<String>)>)> = Vec::new();
    for row in &rows {
        match by_subject.last_mut() {
            Some((subject, cards)) if *subject == row.1 => cards.push(row),
            _ => by_subject.push((row.1.clone(), vec![row])),
        }
    }
    for (subject, cards) in by_subject {
        let Some(classifier) = Classifier::prepare(pool, Arc::clone(&embedder), &subject, None, None).await? else {
            summary.subjects_without_topics.push(subject);
            done += cards.len();
            progress(done, rows.len());
            continue;
        };
        let classifier = Arc::new(classifier);
        for batch in cards.chunks(16) {
            let contents: Vec<String> = batch.iter().map(|c| c.2.clone()).collect();
            let dismissed: Vec<Vec<String>> = batch.iter().map(|c| names(c.3.as_deref())).collect();
            let worker = Arc::clone(&classifier);
            let outcomes = tokio::task::spawn_blocking(move || {
                let inputs: Vec<CardInput> = contents.iter().zip(&dismissed).map(|(content, dismissed)| CardInput { content, topics: &[], dismissed }).collect();
                worker.classify(&inputs)
            })
            .await
            .map_err(|e| e.to_string())??;
            let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
            for (card, outcome) in batch.iter().zip(&outcomes) {
                // A card its user tagged while this ran keeps their topics.
                let written = sqlx::query(
                    "UPDATE questions SET topics = ?, suggested_topics = ?, subtopic = CASE WHEN ? THEN ? ELSE subtopic END \
                     WHERE id = ? AND (topics IS NULL OR topics IN ('', '[]'))",
                )
                .bind(json(&outcome.assigned))
                .bind(json(&outcome.suggested))
                .bind(!outcome.assigned.is_empty())
                .bind(outcome.assigned.first())
                .bind(&card.0)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?
                .rows_affected()
                    > 0;
                if written {
                    summary.assigned += !outcome.assigned.is_empty() as usize;
                    summary.suggested += !outcome.suggested.is_empty() as usize;
                }
            }
            tx.commit().await.map_err(|e| e.to_string())?;
            let vectors: Vec<(String, String, Vec<f32>)> = batch.iter().zip(outcomes).map(|(card, o)| (card.0.clone(), card.2.clone(), o.vector)).collect();
            keep_card_vectors(pool, classifier.embedder(), &vectors).await?;
            done += batch.len();
            progress(done, rows.len());
        }
    }
    Ok(summary)
}

/// A card's topics, suggested topics and dismissed topics.
async fn card_topics(pool: &SqlitePool, id: &str) -> Result<(Vec<String>, Vec<String>, Vec<String>), String> {
    let row: Option<(Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT topics, suggested_topics, dismissed_topics FROM questions WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    let (topics, suggested, dismissed) = row.ok_or_else(|| format!("No card {id}"))?;
    Ok((names(topics.as_deref()), names(suggested.as_deref()), names(dismissed.as_deref())))
}

/// A card's topics and suggestions as the card shows them (JSON lists).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardTopics {
    pub topics: String,
    pub suggested_topics: String,
}

pub async fn shown(pool: &SqlitePool, id: &str) -> Result<CardTopics, String> {
    let (topics, suggested, _) = card_topics(pool, id).await?;
    Ok(CardTopics { topics: json(&topics), suggested_topics: json(&suggested) })
}

/// A card's suggestions and dismissed topics (JSON lists) once its topics are
/// set by hand to `topics`: a suggestion it now has is no longer suggested,
/// a topic taken off it is not suggested for it again, and a dismissed topic
/// chosen for it is no longer dismissed.
pub async fn after_edit(pool: &SqlitePool, id: &str, topics: &[String]) -> Result<(String, String), String> {
    let (old, mut suggested, mut dismissed) = card_topics(pool, id).await?;
    for topic in old.into_iter().filter(|t| t != NEEDS_REVIEW && !topics.contains(t)) {
        if !dismissed.contains(&topic) {
            dismissed.push(topic);
        }
    }
    dismissed.retain(|t| !topics.contains(t));
    suggested.retain(|t| !topics.contains(t) && !dismissed.contains(t));
    Ok((json(&suggested), json(&dismissed)))
}

/// Moves a suggested topic into the card's topics. The first topic a card
/// gets is also its subtopic, as an import's is.
pub async fn accept_suggestion(pool: &SqlitePool, id: &str, topic: &str) -> Result<CardTopics, String> {
    let (mut topics, mut suggested, _) = card_topics(pool, id).await?;
    let first = topics.is_empty();
    if !topics.iter().any(|t| t == topic) {
        topics.push(topic.to_string());
    }
    suggested.retain(|t| t != topic);
    sqlx::query("UPDATE questions SET topics = ?, suggested_topics = ?, subtopic = CASE WHEN ? THEN ? ELSE subtopic END WHERE id = ?")
        .bind(json(&topics))
        .bind(json(&suggested))
        .bind(first)
        .bind(topic)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    shown(pool, id).await
}

/// Tags with `topic` each of the cards `ids` that suggests it (in a review of
/// a topic's suggested cards, all at once), saying what each tagged card
/// shows now; the others, and cards that no longer exist, are left alone.
pub async fn accept_suggestion_for(pool: &SqlitePool, ids: &[String], topic: &str) -> Result<Vec<(String, CardTopics)>, String> {
    let mut shown = Vec::new();
    for id in ids {
        let Ok((_, suggested, _)) = card_topics(pool, id).await else { continue };
        if suggested.iter().any(|t| t == topic) {
            shown.push((id.clone(), accept_suggestion(pool, id, topic).await?));
        }
    }
    Ok(shown)
}

/// Removes a suggestion from the card, and remembers it so that it is not
/// suggested for the card again.
pub async fn dismiss_suggestion(pool: &SqlitePool, id: &str, topic: &str) -> Result<CardTopics, String> {
    let (_, mut suggested, mut dismissed) = card_topics(pool, id).await?;
    suggested.retain(|t| t != topic);
    if !dismissed.iter().any(|t| t == topic) {
        dismissed.push(topic.to_string());
    }
    sqlx::query("UPDATE questions SET suggested_topics = ?, dismissed_topics = ? WHERE id = ?")
        .bind(json(&suggested))
        .bind(json(&dismissed))
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    shown(pool, id).await
}

// ── Commands ─────────────────────────────────────────────────────────────

use tauri::{Emitter, State};

#[tauri::command]
pub async fn accept_topic_suggestion(id: String, topic: String, state: State<'_, crate::AppState>) -> Result<CardTopics, String> {
    let pool = state.db.lock().await.clone();
    accept_suggestion(&pool, &id, &topic).await
}

#[tauri::command]
pub async fn accept_topic_suggestion_for(ids: Vec<String>, topic: String, state: State<'_, crate::AppState>) -> Result<Vec<(String, CardTopics)>, String> {
    let pool = state.db.lock().await.clone();
    accept_suggestion_for(&pool, &ids, &topic).await
}

#[tauri::command]
pub async fn dismiss_topic_suggestion(id: String, topic: String, state: State<'_, crate::AppState>) -> Result<CardTopics, String> {
    let pool = state.db.lock().await.clone();
    dismiss_suggestion(&pool, &id, &topic).await
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicSettings {
    /// Whether confident topics are assigned, or only suggested.
    pub auto_assign: bool,
    /// Why there are no topic suggestions, when there are none.
    pub unavailable: Option<String>,
}

/// The topic settings, and whether the topic model loads.
#[tauri::command]
pub async fn get_topic_settings(state: State<'_, crate::AppState>) -> Result<TopicSettings, String> {
    let unavailable = state.topic_model.load().await.err();
    let pool = state.db.lock().await.clone();
    Ok(TopicSettings { auto_assign: auto_assign(&pool).await?, unavailable })
}

#[tauri::command]
pub async fn set_topic_auto_assign(enabled: bool, state: State<'_, crate::AppState>) -> Result<(), String> {
    let pool = state.db.lock().await.clone();
    set_auto_assign(&pool, enabled).await
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedTopic {
    pub name: String,
    pub probability: f32,
}

/// The topics a card being written would get, best first (none when the
/// subject has no topics or there is no topic model).
#[tauri::command]
pub async fn suggest_topics_for_text(subject: String, module: Option<String>, text: String, state: State<'_, crate::AppState>) -> Result<Vec<SuggestedTopic>, String> {
    if card_text(&text).split_whitespace().count() < 3 {
        return Ok(Vec::new());
    }
    let Some(classifier) = prepare(&state, &subject, module.as_deref(), None).await.classifier else {
        return Ok(Vec::new());
    };
    let scored = tokio::task::spawn_blocking(move || classifier.suggest(&text)).await.map_err(|e| e.to_string())??;
    Ok(scored.into_iter().map(|s| SuggestedTopic { name: s.name, probability: s.probability }).collect())
}

/// Gives the cards that have no topic and no suggestion their topics,
/// sending `topic-suggestions-progress` events ({ done, total }) as it goes.
#[tauri::command]
pub async fn suggest_topics_for_untagged(app: tauri::AppHandle, state: State<'_, crate::AppState>) -> Result<UntaggedSummary, String> {
    let embedder = state.topic_model.load().await?;
    let pool = state.db.lock().await.clone();
    suggest_for_untagged(&pool, embedder, |done, total| {
        let _ = app.emit("topic-suggestions-progress", serde_json::json!({ "done": done, "total": total }));
    })
    .await
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A stand-in model: a text's vector counts its words in a small hashed
    /// space, so texts sharing words are close.
    pub(crate) struct WordsModel {
        pub calibration: Calibration,
        pub embedded: std::sync::atomic::AtomicUsize,
    }

    impl WordsModel {
        pub(crate) fn new() -> Self {
            Self {
                calibration: Calibration { temperature: 0.05, threshold: 0.6, neighbours: 3, neighbour_offset: 0.0, name_bonus: 0.0, scope: Scope::Subject },
                embedded: Default::default(),
            }
        }

        fn embed(&self, texts: &[&str]) -> Vec<Vec<f32>> {
            self.embedded.fetch_add(texts.len(), std::sync::atomic::Ordering::Relaxed);
            texts
                .iter()
                .map(|t| {
                    let mut v = vec![0f32; 1024];
                    for word in t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3) {
                        let h = word.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
                        v[(h % 1024) as usize] += 1.0;
                    }
                    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
                    v.into_iter().map(|x| x / n).collect()
                })
                .collect()
        }
    }

    impl Embedder for WordsModel {
        fn id(&self) -> &str {
            "words"
        }
        fn calibration(&self) -> Calibration {
            self.calibration
        }
        fn embed_cards(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            Ok(self.embed(texts))
        }
        fn embed_topics(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            Ok(self.embed(texts))
        }
    }

    async fn library() -> (SqlitePool, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("mm_suggest_{}", uuid::Uuid::new_v4()));
        (crate::db::init_db(dir.clone()).await.unwrap(), dir)
    }

    async fn card(pool: &SqlitePool, id: &str, topics: &str, suggested: &str) {
        sqlx::query("INSERT INTO questions (id, subject, subtopic, topics, suggested_topics, marks, content, math_snippet, is_code) VALUES (?, 'GCSE Physics', 'Imported', ?, ?, 2, 'A wave question.', '', 0)")
            .bind(id)
            .bind(topics)
            .bind(suggested)
            .execute(pool)
            .await
            .unwrap();
    }

    async fn columns(pool: &SqlitePool, id: &str) -> (Vec<String>, Vec<String>, Vec<String>, String) {
        let (topics, suggested, dismissed, subtopic): (Option<String>, Option<String>, Option<String>, String) =
            sqlx::query_as("SELECT topics, suggested_topics, dismissed_topics, subtopic FROM questions WHERE id = ?").bind(id).fetch_one(pool).await.unwrap();
        (names(topics.as_deref()), names(suggested.as_deref()), names(dismissed.as_deref()), subtopic)
    }

    #[tokio::test]
    async fn accepting_a_suggestion_tags_the_card() {
        let (pool, dir) = library().await;
        card(&pool, "q", "[]", r#"["Waves","Forces"]"#).await;
        accept_suggestion(&pool, "q", "Waves").await.unwrap();
        assert_eq!(columns(&pool, "q").await, (vec!["Waves".into()], vec!["Forces".into()], vec![], "Waves".into()));
        // A second topic is added beside the first, and accepting twice changes nothing.
        accept_suggestion(&pool, "q", "Forces").await.unwrap();
        accept_suggestion(&pool, "q", "Forces").await.unwrap();
        assert_eq!(columns(&pool, "q").await, (vec!["Waves".into(), "Forces".into()], vec![], vec![], "Waves".into()));
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_dismissed_suggestion_is_remembered() {
        let (pool, dir) = library().await;
        card(&pool, "q", r#"["Energy stores and transfers"]"#, r#"["Waves","Forces"]"#).await;
        dismiss_suggestion(&pool, "q", "Forces").await.unwrap();
        dismiss_suggestion(&pool, "q", "Forces").await.unwrap();
        assert_eq!(columns(&pool, "q").await, (vec!["Energy stores and transfers".into()], vec!["Waves".into()], vec!["Forces".into()], "Imported".into()));
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn accepting_and_dismissing_say_what_the_card_shows() {
        let (pool, dir) = library().await;
        card(&pool, "q", "[]", r#"["Waves","Forces","Electricity"]"#).await;
        let shown = accept_suggestion(&pool, "q", "Waves").await.unwrap();
        assert_eq!(shown, CardTopics { topics: r#"["Waves"]"#.into(), suggested_topics: r#"["Forces","Electricity"]"#.into() });
        let shown = dismiss_suggestion(&pool, "q", "Forces").await.unwrap();
        assert_eq!(shown, CardTopics { topics: r#"["Waves"]"#.into(), suggested_topics: r#"["Electricity"]"#.into() });
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The editor saves a card's topics: a suggestion chosen there is no
    /// longer suggested, a topic taken off is not suggested again, and a
    /// dismissed topic chosen by hand is no longer dismissed.
    #[tokio::test]
    async fn topics_set_by_hand_settle_the_suggestions() {
        let (pool, dir) = library().await;
        card(&pool, "q", r#"["Energy stores and transfers"]"#, r#"["Waves","Forces"]"#).await;
        sqlx::query(r#"UPDATE questions SET dismissed_topics = '["Electricity"]' WHERE id = 'q'"#).execute(&pool).await.unwrap();
        let chosen = vec!["Waves".to_string(), "Electricity".to_string()];
        let (suggested, dismissed) = after_edit(&pool, "q", &chosen).await.unwrap();
        assert_eq!(names(Some(&suggested)), vec!["Forces".to_string()]);
        assert_eq!(names(Some(&dismissed)), vec!["Energy stores and transfers".to_string()]);
        // The stand-in for an unread card is not a topic its user took off.
        card(&pool, "r", r#"["Needs Review"]"#, "[]").await;
        let (_, dismissed) = after_edit(&pool, "r", &["Waves".to_string()]).await.unwrap();
        assert!(names(Some(&dismissed)).is_empty());
        assert!(after_edit(&pool, "none", &chosen).await.is_err());
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A topic accepted for many cards at once tags the cards that suggest
    /// it, and leaves the others as they were.
    #[tokio::test]
    async fn a_topic_is_accepted_for_the_cards_that_suggest_it() {
        let (pool, dir) = library().await;
        card(&pool, "a", "[]", r#"["Waves","Forces"]"#).await;
        card(&pool, "b", r#"["Energy stores and transfers"]"#, r#"["Waves"]"#).await;
        card(&pool, "c", "[]", r#"["Forces"]"#).await;
        let ids: Vec<String> = ["a", "b", "c", "none"].iter().map(|s| s.to_string()).collect();
        let shown = accept_suggestion_for(&pool, &ids, "Waves").await.unwrap();
        assert_eq!(shown.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(shown[0].1, CardTopics { topics: r#"["Waves"]"#.into(), suggested_topics: r#"["Forces"]"#.into() });
        assert_eq!(columns(&pool, "b").await.0, vec!["Energy stores and transfers".to_string(), "Waves".to_string()]);
        assert_eq!(columns(&pool, "c").await, (vec![], vec!["Forces".into()], vec![], "Imported".into()));
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_card_that_does_not_exist_is_an_error() {
        let (pool, dir) = library().await;
        assert!(accept_suggestion(&pool, "none", "Waves").await.is_err());
        assert!(dismiss_suggestion(&pool, "none", "Waves").await.is_err());
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn words() -> Arc<dyn Embedder> {
        Arc::new(WordsModel::new())
    }

    /// A card clearly about one topic gets it; one that could be several
    /// gets suggestions instead, never what it has or what was dismissed.
    #[tokio::test]
    async fn a_confident_topic_is_assigned_and_others_suggested() {
        let (pool, dir) = library().await;
        let classifier = Classifier::prepare(&pool, words(), "GCSE Physics", None, None).await.unwrap().expect("GCSE Physics has topics");
        let card = "Describe radioactive decay: alpha, beta and gamma radiation, half-life and nuclear equations for isotopes.";
        let unclear = "Explain your answer.";
        let outcomes = classifier.classify(&[CardInput { content: card, topics: &[], dismissed: &[] }, CardInput { content: unclear, topics: &[], dismissed: &[] }]).unwrap();
        assert_eq!(outcomes[0].assigned, vec!["Atomic structure and radioactivity".to_string()]);
        assert!(outcomes[0].suggested.is_empty());
        assert!(outcomes[1].assigned.is_empty());
        assert_eq!(outcomes[1].suggested.len(), SUGGESTIONS);
        // The same card already tagged, or with the topic dismissed, is not given it again.
        let tagged = ["Atomic structure and radioactivity".to_string()];
        let again = classifier.classify(&[CardInput { content: card, topics: &tagged, dismissed: &[] }, CardInput { content: card, topics: &[], dismissed: &tagged }]).unwrap();
        for outcome in &again {
            assert!(outcome.assigned.is_empty() && !outcome.suggested.contains(&tagged[0]), "{outcome:?}");
        }
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With automatic tagging off, a confident topic is suggested, first.
    #[tokio::test]
    async fn with_automatic_tagging_off_topics_are_only_suggested() {
        let (pool, dir) = library().await;
        set_auto_assign(&pool, false).await.unwrap();
        let classifier = Classifier::prepare(&pool, words(), "GCSE Physics", None, None).await.unwrap().unwrap();
        let card = "Describe radioactive decay: alpha, beta and gamma radiation, half-life and nuclear equations for isotopes.";
        let outcome = classifier.classify(&[CardInput { content: card, topics: &[], dismissed: &[] }]).unwrap().remove(0);
        assert!(outcome.assigned.is_empty());
        assert_eq!(outcome.suggested[0], "Atomic structure and radioactivity");
        assert!(auto_assign(&pool).await.unwrap() == false);
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A subject with no topics gets no classifier; one the user made with
    /// bare topic names gets one.
    #[tokio::test]
    async fn a_subject_without_topics_has_no_classifier() {
        let (pool, dir) = library().await;
        for sql in [
            "INSERT INTO subjects (id, name) VALUES ('s1', 'Astronomy'), ('s2', 'Origami')",
            "INSERT INTO modules (id, subject_id, name) VALUES ('m1', 's1', 'Main'), ('m2', 's2', 'Main')",
            "INSERT INTO topics (id, module_id, name) VALUES ('t1', 'm1', 'Black holes'), ('t2', 'm1', 'Comets')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        assert!(Classifier::prepare(&pool, words(), "Origami", None, None).await.unwrap().is_none());
        let classifier = Classifier::prepare(&pool, words(), "astronomy", None, None).await.unwrap().expect("bare names are topics");
        let suggested = classifier.suggest("Why do comets have tails?").unwrap();
        assert_eq!(suggested[0].name, "Comets");
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A topic's vector is computed once, and again when its description
    /// changes; a tagged card's likewise when its text changes.
    #[tokio::test]
    async fn vectors_are_kept_until_their_text_changes() {
        let (pool, dir) = library().await;
        let model = Arc::new(WordsModel::new());
        let embedder: Arc<dyn Embedder> = model.clone();
        let count = || model.embedded.load(std::sync::atomic::Ordering::Relaxed);
        Classifier::prepare(&pool, Arc::clone(&embedder), "GCSE Physics", None, None).await.unwrap();
        let first = count();
        assert_eq!(first, 13, "GCSE Physics has 13 topics");
        Classifier::prepare(&pool, Arc::clone(&embedder), "GCSE Physics", None, None).await.unwrap();
        assert_eq!(count(), first, "kept vectors are read back");
        sqlx::query("UPDATE topics SET description = 'Sound.' WHERE name = 'Waves'").execute(&pool).await.unwrap();
        card(&pool, "q", r#"["Waves"]"#, "[]").await;
        Classifier::prepare(&pool, Arc::clone(&embedder), "GCSE Physics", None, None).await.unwrap();
        assert_eq!(count(), first + 2, "the changed topic and the new tagged card");
        sqlx::query("UPDATE questions SET content = 'A sound question.' WHERE id = 'q'").execute(&pool).await.unwrap();
        Classifier::prepare(&pool, Arc::clone(&embedder), "GCSE Physics", None, None).await.unwrap();
        assert_eq!(count(), first + 3, "the edited card");
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Tagged cards pull a new card towards their topics; the cards of the
    /// paper being imported again are not among them.
    #[tokio::test]
    async fn tagged_cards_are_compared_except_the_papers_own() {
        let (pool, dir) = library().await;
        sqlx::query("INSERT INTO questions (id, subject, subtopic, topics, marks, content, math_snippet, is_code, paper_name, question_number) VALUES ('t', 'GCSE Physics', 'Space physics', '[\"Space physics\"]', 2, 'Quokka wombat platypus echidna.', '', 0, 'Old paper', 1)")
            .execute(&pool)
            .await
            .unwrap();
        // A card an import could not read is an example of no topic.
        sqlx::query("INSERT INTO questions (id, subject, subtopic, topics, marks, content, math_snippet, is_code, paper_name, question_number) VALUES ('u', 'GCSE Physics', 'Imported', '[\"Needs Review\"]', 2, 'Unread.', '', 0, 'Old paper', 2)")
            .execute(&pool)
            .await
            .unwrap();
        let card = CardInput { content: "Quokka wombat platypus echidna.", topics: &[], dismissed: &[] };
        let with = Classifier::prepare(&pool, words(), "GCSE Physics", None, Some("New paper")).await.unwrap().unwrap();
        assert_eq!(with.tagged.len(), 1);
        let outcome = with.classify(&[card]).unwrap().remove(0);
        assert!(outcome.assigned == ["Space physics"] || outcome.suggested.first().map(String::as_str) == Some("Space physics"), "{outcome:?}");
        let card = CardInput { content: "Quokka wombat platypus echidna.", topics: &[], dismissed: &[] };
        let without = Classifier::prepare(&pool, words(), "GCSE Physics", None, Some("Old paper")).await.unwrap().unwrap();
        let outcome = without.classify(&[card]).unwrap().remove(0);
        assert!(outcome.assigned.is_empty() && outcome.suggested.first().map(String::as_str) != Some("Space physics"), "{outcome:?}");
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A paper imported again keeps the topics its cards have, and does not
    /// suggest again what was dismissed; a card that had none, or only the
    /// "Needs Review" stand-in, takes the import's.
    #[test]
    fn an_import_again_keeps_a_cards_topics() {
        let s = |v: &[&str]| v.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let new = || (s(&["Waves"]), s(&["Forces", "Motion"]));
        assert_eq!(merge_imported(None, new().0, new().1), new());
        let tagged = Some((Some(r#"["Energy stores and transfers"]"#.to_string()), Some(r#"["Motion"]"#.to_string()), None));
        assert_eq!(merge_imported(tagged, new().0, new().1), (s(&["Energy stores and transfers"]), s(&["Motion"])));
        let review = Some((Some(r#"["Needs Review"]"#.to_string()), None, None));
        assert_eq!(merge_imported(review, new().0, new().1), new());
        let dismissed = Some((Some("[]".to_string()), Some(r#"["Forces"]"#.to_string()), Some(r#"["Forces"]"#.to_string())));
        assert_eq!(merge_imported(dismissed, vec![], new().1), (vec![], s(&["Motion"])));
        // A topic its user took off the card is not put back by the import.
        let taken_off = Some((Some("[]".to_string()), Some("[]".to_string()), Some(r#"["Waves"]"#.to_string())));
        assert_eq!(merge_imported(taken_off, s(&["Waves"]), vec![]), (vec![], vec![]));
    }

    /// The action on an existing library gives the cards with no topic their
    /// topics, or fresh suggestions (after the lists change, say), leaves the
    /// tagged cards alone, and names the subjects it could not help (no
    /// topics).
    #[tokio::test]
    async fn cards_without_topics_are_given_them_on_request() {
        let (pool, dir) = library().await;
        let insert = |id: &'static str, subject: &'static str, topics: &'static str, suggested: &'static str, content: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query("INSERT INTO questions (id, subject, subtopic, topics, suggested_topics, marks, content, math_snippet, is_code) VALUES (?, ?, 'Imported', ?, ?, 1, ?, '', 0)")
                    .bind(id)
                    .bind(subject)
                    .bind(topics)
                    .bind(suggested)
                    .bind(content)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
        };
        let decay = "Describe radioactive decay: alpha, beta and gamma radiation, half-life and nuclear equations for isotopes.";
        insert("untagged", "GCSE Physics", "[]", "[]", decay).await;
        insert("unclear", "GCSE Physics", "[]", "[]", "Explain your answer fully.").await;
        insert("tagged", "GCSE Physics", r#"["Waves"]"#, "[]", "Echoes of sound reflect from a cliff.").await;
        insert("suggested", "GCSE Physics", "[]", r#"["Waves"]"#, decay).await;
        insert("paper", "Origami", "[]", "[]", "Fold a crane.").await;
        let seen = std::sync::Mutex::new(Vec::new());
        let summary = suggest_for_untagged(&pool, words(), |done, total| seen.lock().unwrap().push((done, total))).await.unwrap();
        assert_eq!(summary, UntaggedSummary { cards: 4, assigned: 2, suggested: 1, subjects_without_topics: vec!["Origami".into()] });
        assert_eq!(seen.lock().unwrap().last(), Some(&(4, 4)));
        assert_eq!(columns(&pool, "untagged").await, (vec!["Atomic structure and radioactivity".into()], vec![], vec![], "Atomic structure and radioactivity".into()));
        assert_eq!(columns(&pool, "unclear").await.1.len(), SUGGESTIONS);
        assert_eq!(columns(&pool, "tagged").await.0, vec!["Waves".to_string()]);
        // An old suggestion gives way to the current lists' verdict.
        assert_eq!(columns(&pool, "suggested").await.0, vec!["Atomic structure and radioactivity".to_string()]);
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM card_vectors WHERE question_id IN ('untagged', 'unclear')").fetch_one(&pool).await.unwrap();
        assert_eq!(kept, 2, "the classified cards' vectors are kept");
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A subject the user made with bare topic names: its cards are given
    /// suggestions, never a topic by the model alone.
    #[tokio::test]
    async fn a_bare_topic_name_is_suggested_not_assigned() {
        let (pool, dir) = library().await;
        sqlx::query("INSERT INTO subjects (id, name) VALUES ('bare', 'Bare Physics')").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO modules (id, subject_id, name) VALUES ('bare-m', 'bare', 'Bare Physics')").execute(&pool).await.unwrap();
        for name in ["Radioactive decay", "Waves", "Forces", "Electricity", "Magnetism", "Energy", "Space"] {
            sqlx::query("INSERT INTO topics (id, module_id, name) VALUES (?, 'bare-m', ?)").bind(uuid::Uuid::new_v4().to_string()).bind(name).execute(&pool).await.unwrap();
        }
        let classifier = Classifier::prepare(&pool, words(), "Bare Physics", None, None).await.unwrap().unwrap();
        let card = CardInput { content: "Radioactive decay: radioactive decay of radioactive isotopes.", topics: &[], dismissed: &[] };
        let outcome = classifier.classify(&[card]).unwrap().remove(0);
        assert!(outcome.assigned.is_empty(), "{outcome:?}");
        assert_eq!(outcome.suggested.first().map(String::as_str), Some("Radioactive decay"), "{outcome:?}");
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in model that, the first time it embeds cards, tags the card
    /// "busy" as its user would while the action runs.
    struct TaggedMeanwhile {
        words: WordsModel,
        pool: SqlitePool,
        done: std::sync::atomic::AtomicBool,
    }

    impl Embedder for TaggedMeanwhile {
        fn id(&self) -> &str {
            "words"
        }
        fn calibration(&self) -> Calibration {
            self.words.calibration
        }
        fn embed_cards(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            if !self.done.swap(true, std::sync::atomic::Ordering::SeqCst) {
                let pool = self.pool.clone();
                tokio::runtime::Handle::current()
                    .block_on(async move { sqlx::query(r#"UPDATE questions SET topics = '["Waves"]' WHERE id = 'busy'"#).execute(&pool).await })
                    .map_err(|e| e.to_string())?;
            }
            self.words.embed_cards(texts)
        }
        fn embed_topics(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            self.words.embed_topics(texts)
        }
    }

    /// A card its user tags while the action runs keeps its user's topics.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_card_tagged_meanwhile_keeps_its_users_topics() {
        let (pool, dir) = library().await;
        let decay = "Describe radioactive decay: alpha, beta and gamma radiation, half-life and nuclear equations for isotopes.";
        sqlx::query("INSERT INTO questions (id, subject, subtopic, topics, suggested_topics, marks, content, math_snippet, is_code) VALUES ('busy', 'GCSE Physics', 'Imported', '[]', '[]', 1, ?, '', 0)")
            .bind(decay)
            .execute(&pool)
            .await
            .unwrap();
        let model = Arc::new(TaggedMeanwhile { words: WordsModel::new(), pool: pool.clone(), done: Default::default() });
        let summary = suggest_for_untagged(&pool, model, |_, _| {}).await.unwrap();
        assert_eq!(columns(&pool, "busy").await, (vec!["Waves".into()], vec![], vec![], "Imported".into()));
        assert_eq!((summary.cards, summary.assigned, summary.suggested), (1, 0, 0), "{summary:?}");
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No model: loading says so, and nothing panics.
    #[test]
    fn a_missing_model_is_an_error_not_a_panic() {
        let slot = TopicModelSlot::from_dir(Some(std::env::temp_dir().join(format!("mm_no_model_{}", uuid::Uuid::new_v4()))));
        assert!(slot.get().is_err());
        assert!(TopicModelSlot::from_dir(None).get().is_err());
    }
}
