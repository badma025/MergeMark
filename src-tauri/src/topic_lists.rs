//! The topic lists MergeMark ships (`topic_lists.json`): each subject's
//! modules and topics, drawn from the boards' public specifications, every
//! topic with a one-line description of what a question on it asks about.
//! A library gets them once per version of the lists, matched by name: what
//! it lacks is added, and nothing it has is renamed, deleted or overwritten.

use serde::Deserialize;
use sqlx::SqlitePool;
use std::sync::OnceLock;

#[derive(Debug, Deserialize)]
pub struct TopicLists {
    pub version: i64,
    pub subjects: Vec<SubjectList>,
}

#[derive(Debug, Deserialize)]
pub struct SubjectList {
    pub name: String,
    /// The version of the lists that first shipped this subject; its modules
    /// and topics inherit it. 0 is the four maths lists every library was
    /// seeded with before the lists had a version.
    #[serde(default = "first_version")]
    pub since: i64,
    pub modules: Vec<ModuleList>,
}

#[derive(Debug, Deserialize)]
pub struct ModuleList {
    pub name: String,
    pub since: Option<i64>,
    pub topics: Vec<TopicEntry>,
}

#[derive(Debug, Deserialize)]
pub struct TopicEntry {
    pub name: String,
    pub description: String,
    pub since: Option<i64>,
}

fn first_version() -> i64 {
    1
}

/// The lists this build ships.
pub fn shipped() -> &'static TopicLists {
    static LISTS: OnceLock<TopicLists> = OnceLock::new();
    LISTS.get_or_init(|| serde_json::from_str(include_str!("topic_lists.json")).expect("topic_lists.json is valid"))
}

/// Give the library the shipped lists it has not had yet.
pub async fn seed(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    seed_lists(pool, shipped()).await
}

/// Where the library records the version of the lists it was given.
const VERSION_KEY: &str = "topic_lists_version";

async fn seed_lists(pool: &SqlitePool, lists: &TopicLists) -> Result<(), sqlx::Error> {
    let stored: Option<String> = sqlx::query_scalar("SELECT value FROM meta WHERE key = ?").bind(VERSION_KEY).fetch_optional(pool).await?;
    // The version the library already has. One that never had the lists was
    // seeded with the four maths lists (version 0), unless it has no subject
    // at all: a new library, which gets every list.
    let had = match stored.and_then(|v| v.parse::<i64>().ok()) {
        Some(version) => version,
        None => {
            let subjects: i64 = sqlx::query_scalar("SELECT count(*) FROM subjects").fetch_one(pool).await?;
            if subjects == 0 { -1 } else { 0 }
        }
    };
    if had >= lists.version {
        return Ok(());
    }

    let mut tx = pool.begin().await?;
    for subject in &lists.subjects {
        let found: Option<String> = sqlx::query_scalar("SELECT id FROM subjects WHERE trim(name) = ? COLLATE NOCASE")
            .bind(&subject.name)
            .fetch_optional(&mut *tx)
            .await?;
        // Missing and given before: the user deleted it.
        let Some(subject_id) = (match found {
            Some(id) => Some(id),
            None if subject.since > had => Some(insert(&mut tx, "INSERT INTO subjects (id, name) VALUES (?, ?)", None, &subject.name).await?),
            None => None,
        }) else {
            continue;
        };
        for module in &subject.modules {
            let since = module.since.unwrap_or(subject.since);
            let found: Option<String> = sqlx::query_scalar("SELECT id FROM modules WHERE subject_id = ? AND trim(name) = ? COLLATE NOCASE")
                .bind(&subject_id)
                .bind(&module.name)
                .fetch_optional(&mut *tx)
                .await?;
            let Some(module_id) = (match found {
                Some(id) => Some(id),
                None if since > had => Some(insert(&mut tx, "INSERT INTO modules (id, subject_id, name) VALUES (?, ?, ?)", Some(&subject_id), &module.name).await?),
                None => None,
            }) else {
                continue;
            };
            for topic in &module.topics {
                let found: Option<String> = sqlx::query_scalar("SELECT id FROM topics WHERE module_id = ? AND trim(name) = ? COLLATE NOCASE")
                    .bind(&module_id)
                    .bind(&topic.name)
                    .fetch_optional(&mut *tx)
                    .await?;
                match found {
                    // A topic of the same name: described, if it never was.
                    Some(id) => {
                        sqlx::query("UPDATE topics SET description = ? WHERE id = ? AND description IS NULL")
                            .bind(&topic.description)
                            .bind(id)
                            .execute(&mut *tx)
                            .await?;
                    }
                    None if topic.since.unwrap_or(since) > had => {
                        sqlx::query("INSERT INTO topics (id, module_id, name, description) VALUES (?, ?, ?, ?)")
                            .bind(uuid::Uuid::new_v4().to_string())
                            .bind(&module_id)
                            .bind(&topic.name)
                            .bind(&topic.description)
                            .execute(&mut *tx)
                            .await?;
                    }
                    None => {}
                }
            }
        }
    }
    sqlx::query("INSERT OR REPLACE INTO meta (key, value) VALUES (?, ?)")
        .bind(VERSION_KEY)
        .bind(lists.version.to_string())
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

/// Inserts a subject (no parent) or a module (its subject as parent) under a
/// new id, and returns the id.
async fn insert(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, sql: &str, parent: Option<&str>, name: &str) -> Result<String, sqlx::Error> {
    let id = uuid::Uuid::new_v4().to_string();
    let mut query = sqlx::query(sql).bind(&id);
    if let Some(parent) = parent {
        query = query.bind(parent);
    }
    query.bind(name).execute(&mut **tx).await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    fn scratch_dir() -> PathBuf {
        std::env::temp_dir().join(format!("mm_topics_{}", uuid::Uuid::new_v4()))
    }

    async fn topic_rows(pool: &SqlitePool) -> Vec<(String, String, String, Option<String>)> {
        sqlx::query_as(
            "SELECT s.name, m.name, t.name, t.description FROM topics t JOIN modules m ON m.id = t.module_id JOIN subjects s ON s.id = m.subject_id",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    async fn subject_names(pool: &SqlitePool) -> HashSet<String> {
        sqlx::query_scalar("SELECT name FROM subjects").fetch_all(pool).await.unwrap().into_iter().collect()
    }

    /// A library written before the lists: the four maths lists as the old
    /// seed wrote them (no descriptions), with a user's changes.
    async fn library_before_the_lists(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        let url = format!("sqlite://{}?mode=rwc", dir.join("mergemark.db").display());
        let pool = SqlitePool::connect(&url).await.unwrap();
        for sql in [
            "CREATE TABLE subjects (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE)",
            "CREATE TABLE modules (id TEXT PRIMARY KEY, subject_id TEXT NOT NULL, name TEXT NOT NULL, FOREIGN KEY(subject_id) REFERENCES subjects(id) ON DELETE CASCADE, UNIQUE(subject_id, name))",
            "CREATE TABLE topics (id TEXT PRIMARY KEY, module_id TEXT NOT NULL, name TEXT NOT NULL, FOREIGN KEY(module_id) REFERENCES modules(id) ON DELETE CASCADE, UNIQUE(module_id, name))",
            // A-level maths, its Pure topic "Proof" renamed by the user and a topic of their own added.
            "INSERT INTO subjects VALUES ('alm', 'A Level Mathematics (Edexcel)')",
            "INSERT INTO modules VALUES ('pure', 'alm', 'Pure')",
            "INSERT INTO topics VALUES ('t1', 'pure', 'Proof and logic')",
            "INSERT INTO topics VALUES ('t2', 'pure', 'Integration')",
            "INSERT INTO topics VALUES ('t3', 'pure', 'My own topic')",
            // GCSE maths as seeded.
            "INSERT INTO subjects VALUES ('gm', 'GCSE Mathematics (Edexcel)')",
            "INSERT INTO modules VALUES ('gmm', 'gm', 'GCSE Mathematics')",
            "INSERT INTO topics VALUES ('t4', 'gmm', 'Number')",
            // A subject of the user's own, and one the lists now ship, in another case.
            "INSERT INTO subjects VALUES ('mine', 'Astronomy')",
            "INSERT INTO subjects VALUES ('bio', 'gcse biology')",
            "INSERT INTO modules VALUES ('biom', 'bio', 'Paper 1')",
            // (The user deleted A-level Further Maths and GCSE Further Maths.)
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        pool.close().await;
    }

    /// A new library gets every shipped list, each topic with its description.
    #[tokio::test]
    async fn a_new_library_gets_every_list_with_descriptions() {
        let dir = scratch_dir();
        let pool = crate::db::init_db(dir.clone()).await.unwrap();
        let lists = shipped();
        let expected: HashSet<String> = lists.subjects.iter().map(|s| s.name.clone()).collect();
        assert_eq!(subject_names(&pool).await, expected);
        let rows = topic_rows(&pool).await;
        let shipped_topics: usize = lists.subjects.iter().flat_map(|s| &s.modules).map(|m| m.topics.len()).sum();
        assert_eq!(rows.len(), shipped_topics);
        assert!(rows.iter().all(|(_, _, _, d)| d.as_deref().is_some_and(|d| !d.is_empty())), "a topic has no description");
        assert!(rows.iter().any(|(s, m, t, _)| s == "GCSE Biology" && m == "GCSE Biology" && t == "Photosynthesis"));
        assert!(rows.iter().any(|(s, m, t, _)| s == "A Level Further Mathematics (Edexcel)" && m == "Decision Mathematics 1" && t == "Critical path analysis"));
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A library from before the lists gets the new subjects and the maths
    /// topics' descriptions, and keeps every change its user made.
    #[tokio::test]
    async fn an_old_library_gets_the_lists_and_keeps_its_edits() {
        let dir = scratch_dir();
        library_before_the_lists(&dir).await;
        let pool = crate::db::init_db(dir.clone()).await.unwrap();
        let names = subject_names(&pool).await;
        assert!(names.contains("GCSE Chemistry"), "a new subject is added");
        assert!(names.contains("Astronomy"), "the user's own subject stays");
        assert!(!names.contains("A Level Further Mathematics (Edexcel)"), "a maths list the user deleted stays deleted");
        assert!(!names.contains("GCSE Further Mathematics (AQA)"), "a maths list the user deleted stays deleted");
        assert!(names.contains("gcse biology") && !names.contains("GCSE Biology"), "a subject is matched by name whatever its case");

        let rows = topic_rows(&pool).await;
        let topic = |s: &str, m: &str, t: &str| rows.iter().find(|r| r.0 == s && r.1 == m && r.2 == t).map(|r| r.3.clone());
        let alm = "A Level Mathematics (Edexcel)";
        assert_eq!(topic(alm, "Pure", "Proof and logic"), Some(None), "a renamed topic keeps its name");
        assert_eq!(topic(alm, "Pure", "Proof"), None, "a maths topic the user renamed is not added back");
        assert_eq!(topic(alm, "Pure", "My own topic"), Some(None), "the user's topic stays, with no description");
        assert!(topic(alm, "Pure", "Integration").flatten().is_some_and(|d| d.contains("by parts")), "a maths topic gets its description");
        assert!(topic("GCSE Mathematics (Edexcel)", "GCSE Mathematics", "Number").flatten().is_some());
        assert_eq!(topic(alm, "Statistics", "Probability"), None, "a module of an old list is not added");
        // The subject the lists ship under the user's spelling gets their
        // module and topics beside the user's own module.
        assert!(topic("gcse biology", "GCSE Biology", "Photosynthesis").flatten().is_some());
        let user_module: i64 = sqlx::query_scalar("SELECT count(*) FROM modules WHERE id = 'biom' AND name = 'Paper 1'").fetch_one(&pool).await.unwrap();
        assert_eq!(user_module, 1);
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The lists are given once: what the user deletes or clears afterwards
    /// is not put back at a later launch.
    #[tokio::test]
    async fn the_lists_are_given_once() {
        let dir = scratch_dir();
        let pool = crate::db::init_db(dir.clone()).await.unwrap();
        sqlx::query("DELETE FROM subjects WHERE name = 'GCSE Chemistry'").execute(&pool).await.unwrap();
        sqlx::query("UPDATE topics SET description = '' WHERE name = 'Photosynthesis'").execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM topics WHERE name = 'Respiration and exercise'").execute(&pool).await.unwrap();
        pool.close().await;
        let pool = crate::db::init_db(dir.clone()).await.unwrap();
        assert!(!subject_names(&pool).await.contains("GCSE Chemistry"));
        let rows = topic_rows(&pool).await;
        assert!(rows.iter().filter(|r| r.2 == "Photosynthesis").all(|r| r.3.as_deref() == Some("")));
        assert!(!rows.iter().any(|r| r.2 == "Respiration and exercise"));
        // A library whose user deleted every subject keeps none.
        sqlx::query("DELETE FROM subjects").execute(&pool).await.unwrap();
        pool.close().await;
        let pool = crate::db::init_db(dir.clone()).await.unwrap();
        assert!(subject_names(&pool).await.is_empty());
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every list is well formed: names unique where the database needs
    /// them, every topic described in one plain line, versions in range.
    #[test]
    fn the_shipped_lists_are_well_formed() {
        let lists = shipped();
        let mut subjects = HashSet::new();
        for subject in &lists.subjects {
            assert!(subjects.insert(subject.name.to_lowercase()), "subject {} twice", subject.name);
            assert!(!subject.modules.is_empty(), "{} has no module", subject.name);
            assert!((0..=lists.version).contains(&subject.since));
            let mut modules = HashSet::new();
            for module in &subject.modules {
                assert!(modules.insert(module.name.to_lowercase()), "module {} twice in {}", module.name, subject.name);
                assert!(!module.topics.is_empty(), "{} / {} has no topic", subject.name, module.name);
                let mut topics = HashSet::new();
                for topic in &module.topics {
                    let at = format!("{} / {} / {}", subject.name, module.name, topic.name);
                    assert!(topics.insert(topic.name.to_lowercase()), "topic twice: {at}");
                    assert_eq!(topic.name.trim(), topic.name, "{at}");
                    let d = &topic.description;
                    assert!(d.len() >= 20 && d.len() <= 260 && !d.contains('\n') && d.ends_with('.'), "description of {at}: {d:?}");
                    assert!(topic.since.map_or(true, |v| (subject.since..=lists.version).contains(&v)), "{at}");
                }
            }
        }
    }
}
