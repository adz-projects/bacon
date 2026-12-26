//! Bacon: app setup, plugin registration, the command surface.

mod ai_models;
#[cfg(target_os = "android")]
mod android;
mod approvals;
mod author_context;
mod bacon_mcp_install;
mod bigtiny;
mod commands;
mod config;
mod context_menu;
mod context_window;
mod crash_log;
mod critique;
mod db;
mod decider;
mod effort;
mod export;
mod fatal;
mod filing;
mod folder_rules;
mod grants;
mod images;
mod import;
mod library;
mod lifecycle;
mod models;
mod note_context;
mod openrouter;
mod organize;
mod pending;
mod progress;
mod prompts;
mod quote;
mod read_more;
mod reference;
mod reset;
mod revision;
mod sorting;
mod spellcheck;
mod state;
mod turns;
mod util;
mod vault;
mod windows;

use tauri::{Emitter, Manager};

use state::AppState;

/// Every IPC command, wrapped by the breadcrumb in `run`.
macro_rules! command_list {
    () => {
        tauri::generate_handler![
            commands::approvals::list_pending_approvals,
            commands::approvals::answer_approval,
            commands::approvals::list_approval_rules,
            commands::approvals::delete_approval_rule,
            commands::config::get_config,
            commands::diagnostics::breadcrumb,
            context_menu::context_menu_choose,
            commands::config::patch_config,
            commands::config::get_config_recovered,
            commands::vault::vault_status,
            commands::vault::vault_enable_encryption,
            commands::vault::vault_disable_encryption,
            commands::vault::vault_change_password,
            commands::vault::vault_unlock,
            commands::vault::vault_lock,
            commands::provider::list_providers,
            commands::provider::upsert_provider,
            commands::provider::delete_provider,
            commands::provider::test_provider_connection,
            commands::provider::test_provider_draft,
            commands::provider::discover_provider_models,
            ai_models::list_models,
            ai_models::describe_provider_models,
            commands::mcp_servers::list_mcp_servers,
            commands::mcp_servers::add_mcp_server,
            commands::mcp_servers::update_mcp_server,
            commands::mcp_servers::delete_mcp_server,
            commands::mcp_servers::set_mcp_server_enabled,
            commands::mcp_servers::connect_mcp_server,
            commands::mcp_servers::get_kitty_tools_enabled,
            commands::mcp_servers::set_kitty_tools_enabled,
            commands::mcp_servers::get_web_tools_enabled,
            commands::mcp_servers::set_web_tools_enabled,
            commands::mcp_servers::get_library_tools_enabled,
            commands::mcp_servers::set_library_tools_enabled,
            commands::mcp_servers::get_partner_mcp_servers,
            commands::mcp_servers::set_mcp_server_partner,
            commands::mcp_servers::get_brave_key_set,
            commands::mcp_servers::set_brave_key,
            commands::mcp_servers::bacon_mcp_status,
            commands::mcp_servers::install_bacon_mcp_kitty,
            commands::mcp_servers::uninstall_bacon_mcp_kitty,
            commands::mcp_servers::install_bacon_mcp_claude,
            commands::mcp_servers::uninstall_bacon_mcp_claude,
            commands::stack::get_stack_status,
            commands::stack::get_startup_phase,
            commands::stack::get_engine_info,
            commands::stack::restart_backend,
            commands::notes::list_folders,
            commands::titles::suggest_title,
            organize::undo_changes,
            effort::card_effort_options,
            effort::redetect_effort,
            commands::notes::get_note_position,
            commands::notes::set_note_position,
            commands::notes::create_folder,
            commands::notes::rename_folder,
            commands::notes::move_folder,
            commands::notes::delete_folder,
            commands::notes::list_notes,
            commands::notes::create_note,
            commands::notes::get_note,
            commands::notes::update_note,
            commands::notes::save_note,
            commands::notes::ack_close,
            commands::notes::delete_note,
            commands::notes::move_note,
            commands::notes::set_last_note,
            commands::notes::take_initial_note,
            commands::comments::sync_thread_anchors,
            commands::comments::resolve_thread,
            commands::comments::reopen_thread,
            commands::comments::delete_thread,
            commands::notes::list_tags,
            commands::notes::create_tag,
            commands::notes::rename_tag,
            commands::notes::delete_tag,
            commands::notes::tags_for_note,
            commands::notes::set_note_tags,
            commands::notes::tags_for_items,
            commands::notes::edit_item_tags,
            commands::notes::list_versions,
            commands::notes::get_version,
            commands::notes::restore_version,
            commands::notes::snapshot_note,
            commands::notes::save_milestone,
            commands::notes::label_version,
            commands::notes::pin_version,
            spellcheck::spell_check,
            spellcheck::spell_suggest,
            spellcheck::spell_add_word,
            spellcheck::spell_remove_word,
            spellcheck::spell_personal_words,
            commands::notes::list_filing_log,
            commands::notes::undo_filing,
            commands::search::search,
            commands::search::rebuild_index,
            commands::search::mention_candidates,
            commands::search::index_status,
            commands::search::chunk_text,
            commands::models::embedding_status,
            commands::models::download_embedding_model,
            commands::models::cancel_download,
            commands::sources::import_files,
            commands::sources::import_web,
            commands::sources::import_text,
            commands::sources::list_sources,
            commands::sources::get_source,
            commands::sources::source_text,
            commands::sources::source_vision_pending,
            commands::sources::source_image,
            commands::sources::move_source,
            commands::sources::delete_source,
            commands::sources::convert_source_to_note,
            commands::sources::list_source_notes,
            commands::sources::add_source_note,
            commands::sources::update_source_note,
            commands::sources::delete_source_note,
            commands::links::open_link,
            commands::images::save_image,
            commands::images::load_image,
            commands::links::new_window,
            commands::models::remove_embedding_model,
            commands::config::reset_app,
            commands::export::preexport_checks,
            commands::reference::lookup_reference,
            commands::export::export_note_docx,
            commands::export::export_note_md,
            commands::pdf::export_pdf,
            commands::export::preview_folder_docx,
            commands::export::export_folder_docx,
            commands::export::export_folder_md,
            commands::export::export_note_csv,
            commands::export::export_folder_csv,
            commands::export::export_source_text,
            commands::comments::list_threads,
            commands::comments::create_thread,
            commands::comments::thread_history,
            commands::comments::send_comment,
            commands::comments::accept_suggestion,
            commands::comments::reject_suggestion,
            commands::comments::accept_revision,
            commands::comments::cancel_waiting_comments,
            commands::comments::reject_revision,
            commands::comments::insert_thread_slot,
            commands::partner::partner_history,
            commands::partner::send_partner,
            commands::partner::write_with_partner,
            commands::partner::critique_with_partner,
            commands::partner::research_with_partner,
            commands::partner::cancel_critique_brief,
            commands::partner::save_critique_memo,
            commands::partner::reset_partner,
            commands::partner::partner_settings,
            commands::partner::set_partner_settings,
            author_context::list_author_context_notes,
            commands::ask::ask_context,
            commands::ask::start_conversation,
            commands::ask::list_conversations,
            commands::ask::conversation_history,
            commands::ask::ask_send,
            commands::ask::compile_send,
            commands::ask::save_answer,
            commands::turns::stop_turn,
            commands::turns::ask_running,
            commands::quoting::chats_quoting_notes,
            commands::style::build_style_sheet,
            commands::style::style_evidence_status,
            commands::ask::append_answer,
            commands::ask::delete_conversation,
            commands::filing::maybe_file_note,
            commands::filing::list_filing_decisions,
            commands::filing::correct_filing_decision,
            commands::filing::refile_note,
            commands::decision_model::get_decision_model_key_set,
            commands::decision_model::set_decision_model_key,
            commands::decision_model::test_decision_model,
            commands::vision::read_source_vision,
            commands::vision::draft_alt_text,
            commands::taxonomy::list_genres,
            commands::taxonomy::sidebar_taxonomy,
            commands::taxonomy::list_subjects,
            commands::taxonomy::create_subject,
            commands::taxonomy::update_subject_description,
            commands::taxonomy::rename_subject,
            commands::taxonomy::delete_subject,
            commands::taxonomy::merge_subjects,
            commands::taxonomy::get_item_taxonomy,
            commands::taxonomy::set_item_genre,
            commands::taxonomy::add_item_subject,
            commands::taxonomy::remove_item_subject,
            commands::taxonomy::set_primary_subject,
            commands::taxonomy::confirm_item_taxonomy,
            commands::taxonomy::list_filtered_items,
            commands::taxonomy::set_note_style_sample,
            commands::taxonomy::list_smart_views,
            commands::taxonomy::create_smart_view,
            commands::taxonomy::delete_smart_view,
            commands::taxonomy::seed_subjects,
            commands::taxonomy::list_review_batch,
            commands::sorting::maybe_sort_note,
            commands::sorting::resort_item,
            commands::sorting::resort_items,
            commands::sorting::list_sorting_log,
            commands::sorting::undo_sorting_entry,
            commands::sorting::undo_sorting_batch,
            commands::sorting::undo_sorting_today,
            commands::sorting::get_sorting_metrics,
            commands::sorting::migration_preview,
            commands::sorting::start_library_migration,
            commands::sorting::cancel_library_migration,
            commands::sorting::run_subject_upkeep,
            commands::taxonomy::list_folder_rules,
            commands::taxonomy::create_folder_rule,
            commands::taxonomy::toggle_folder_rule,
            commands::taxonomy::delete_folder_rule,
            organize::preview_folder_gather,
            organize::apply_folder_gather,
        ]
    };
}

/// Pins the handler's type, so the closure from `generate_handler!` can be
/// kept in a variable and wrapped.
fn invoke_handler<F>(f: F) -> F
where
    F: Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static,
{
    f
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Tracing (stdout + logs/bacon.log) and the panic hook (logs/crash.log).
    crash_log::init();

    // A reset asked for in Settings is carried out before anything opens the
    // files it removes.
    #[cfg(desktop)]
    reset::apply_pending();

    let (cfg, recovered) = config::load_with_recovery();

    let commands = invoke_handler(command_list!());

    let builder = tauri::Builder::default();

    // Single instance first: a second launch focuses the running window
    // rather than racing it for the engine identity.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        // The first window if it is still open, else any other one.
        let window = app
            .get_webview_window(windows::MAIN)
            .or_else(|| app.webview_windows().into_values().next());
        if let Some(window) = window {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }));

    #[cfg(target_os = "android")]
    let builder = builder.plugin(android::init());

    let builder = builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init());

    builder
        .manage(AppState::new(cfg, recovered))
        .setup(|app| {
            let handle = app.handle().clone();
            // Did the last run end cleanly? (A second launch never gets here:
            // the single-instance plugin's setup has already sent it away.)
            let unclean_exit = crash_log::begin_session();

            {
                let emit_handle = handle.clone();
                config::on_saved(move || {
                    let _ = emit_handle.emit("config://changed", ());
                });
            }

            #[cfg(target_os = "android")]
            {
                if let Ok(dir) = app.path().app_data_dir() {
                    config::init_app_dir(dir);
                }
                let state = app.state::<AppState>();
                let (cfg, recovered) = config::load_with_recovery();
                *state.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
            }

            let db_path = config::db_path()?;
            let pool = tauri::async_runtime::block_on(db::init(&db_path))
                .unwrap_or_else(|e| fatal::could_not_start(&e));
            let state = app.state::<AppState>();
            let _ = state.db.set(pool.clone());
            if unclean_exit {
                db::spawn_quick_check(pool.clone());
            }
            // One-time decoupling of Style Calibration from legacy tags.
            let (style_tag, sheet_id) = {
                let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
                (
                    cfg.effective_author_tag().map(str::to_string),
                    cfg.style_sheet_note_id.clone(),
                )
            };
            if let Err(e) = tauri::async_runtime::block_on(
                author_context::migrate_style_samples_from_tag(&pool, style_tag.as_deref()),
            ) {
                tracing::warn!("style sample migration: {e}");
            }
            if let Err(e) = tauri::async_runtime::block_on(db::notes::sync_style_sheet_note(
                &pool,
                sheet_id.as_deref(),
            )) {
                tracing::warn!("style sheet sync: {e}");
            }
            // Old one-model provider cards become providers, before anything
            // reads the AI model choices or the engine is attached.
            tauri::async_runtime::block_on(ai_models::migrate::run(&handle));
            db::spawn_data_version_watcher(&handle, db_path);
            let maint_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                match db::versions::thin(&pool, chrono::Utc::now()).await {
                    Ok(n) if n > 0 => tracing::info!("thinned {n} old note versions"),
                    Err(e) => tracing::warn!("version thinning: {e}"),
                    _ => {}
                }
                match commands::sources::reextract_stale_sources(&pool).await {
                    Ok(n) if n > 0 => {
                        tracing::info!("converted {n} imported sources again");
                        crate::bigtiny::embeddings::spawn_index_sweep(&maint_handle);
                    }
                    Err(e) => tracing::warn!("source re-conversion: {e}"),
                    _ => {}
                }
            });

            commands::vault::spawn_autolock(&handle);
            // Comments and filings that waited for a provider.
            pending::spawn_retry(&handle);

            if let Err(e) = windows::create_main(&handle) {
                fatal::could_not_start(&e);
            }
            lifecycle::start_stack(&handle);
            Ok(())
        })
        .invoke_handler(move |invoke| {
            // A breadcrumb per IPC command (repeats counted), then the command.
            crash_log::command_started(invoke.message.command());
            commands(invoke)
        })
        .build(tauri::generate_context!())
        .unwrap_or_else(|e| fatal::could_not_start(&e.to_string()))
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested { code, .. } => {
                crash_log::crumb!("exit requested (code {code:?})");
            }
            tauri::RunEvent::Exit => {
                lifecycle::shutdown(app);
                crash_log::end_session();
            }
            _ => {}
        });
}
