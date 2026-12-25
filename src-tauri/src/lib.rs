use sqlx::SqlitePool;
use std::sync::Arc;
use tauri::Manager;
use tokio::sync::Mutex;

/// Shared application state — holds the SQLite connection pool.
/// Wrapped in Arc<Mutex<>> so it can safely be accessed from concurrent Tauri commands.
mod db;

mod backup;
mod commands;
mod deterministic;
mod doc_map;
mod emphasis;
mod finish;
mod flow;
mod geometry;
pub mod layout;
pub mod mark_scheme_deterministic;
pub mod ocr;
mod openings;
mod outlines;
pub mod pdf_render;
pub mod pipeline;
pub mod sanitize;
mod pdf_decrypt;
mod source_pages;
pub(crate) mod stroke_census;
mod taxonomy;
pub mod topic_lists;
pub mod topic_model;
pub mod topic_scoring;
pub mod topic_suggestions;
mod verse;
pub mod worksheet;
#[cfg(test)]
mod card_format_tests;
#[cfg(test)]
mod test_support;
pub mod validate;
pub mod marker_client;

pub struct AppState {
    pub db: Arc<Mutex<SqlitePool>>,
    pub cancel_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Only one import runs at a time: an import attempts a non-blocking
    /// `try_lock` and rejects an overlapping one instead of queueing it.
    pub extraction_in_progress: tokio::sync::Mutex<()>,
    /// The local topic model, loaded the first time it is needed.
    pub topic_model: Arc<topic_suggestions::TopicModelSlot>,
}

// ---------------------------------------------------------------------------
// App entry point
// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init());
    // Updates from the project's GitHub releases, and the restart into one.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build()).plugin(tauri_plugin_process::init());
    builder
        .setup(|app| {
            let app_handle = app.handle().clone();

            // Resolve a writable path for the SQLite database inside the OS app-data directory.
            let data_dir = app_handle
                .path()
                .app_data_dir()
                .expect("Failed to resolve app data directory");

            // Initialise the connection pool and run migrations on a blocking thread
            let pool = match tauri::async_runtime::block_on(db::init_db(data_dir.clone())) {
                Ok(pool) => pool,
                Err(failure) => {
                    // Say why, and where the backup is, instead of panicking.
                    // (Blocking on the dialog here would deadlock: it runs on
                    // this thread's event loop.)
                    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.hide();
                    }
                    let mut message = format!(
                        "MergeMark could not open your library at {}:\n\n{}",
                        data_dir.join("mergemark.db").display(),
                        failure.message
                    );
                    if let Some(backup) = &failure.backup {
                        message.push_str(&format!("\n\nA copy of your library from before this version first opened it is at {}.", backup.display()));
                    }
                    app.dialog()
                        .message(message)
                        .title("MergeMark could not start")
                        .kind(MessageDialogKind::Error)
                        .show(|_| std::process::exit(1));
                    return Ok(());
                }
            };

            // The topic model ships with the app, in its resources
            // (MERGEMARK_TOPIC_MODEL names another folder, for development).
            let topic_model_dir = std::env::var_os("MERGEMARK_TOPIC_MODEL")
                .map(std::path::PathBuf::from)
                .or_else(|| app_handle.path().resource_dir().ok().map(|d| d.join("topic-model")));
            app.manage(AppState {
                db: Arc::new(Mutex::new(pool)),
                cancel_flag: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                extraction_in_progress: tokio::sync::Mutex::new(()),
                topic_model: Arc::new(topic_suggestions::TopicModelSlot::from_dir(topic_model_dir)),
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            backup::export_backup,
            backup::preview_backup,
            backup::import_backup,
            commands::get_all_questions,
            commands::add_question,
            commands::delete_question,
            commands::delete_all_questions,
            commands::delete_questions_by_paper,
            commands::import_questions,
            commands::compile_worksheet,
            commands::parse_pdf,
            commands::import_paper,
            commands::update_question,
            commands::mark_question_verified,
            commands::show_source_pages,
            commands::relocate_source,
            commands::get_paper_names,
            commands::cancel_import,
            commands::export_worksheet_markdown,
            commands::export_flashcards,
            commands::import_flashcards,
            taxonomy::get_taxonomy_tree,
            taxonomy::add_subject,
            taxonomy::rename_subject,
            taxonomy::delete_subject,
            taxonomy::add_module,
            taxonomy::rename_module,
            taxonomy::delete_module,
            taxonomy::add_topic,
            taxonomy::rename_topic,
            taxonomy::set_topic_description,
            taxonomy::delete_topic,
            topic_suggestions::accept_topic_suggestion, topic_suggestions::accept_topic_suggestion_for,
            topic_suggestions::dismiss_topic_suggestion,
            topic_suggestions::get_topic_settings,
            topic_suggestions::set_topic_auto_assign,
            topic_suggestions::suggest_topics_for_text,
            topic_suggestions::suggest_topics_for_untagged,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
