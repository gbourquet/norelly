//! Shell Tauri de Norelly : adaptateur entrant (commandes IPC, protocoles
//! personnalisés) et point d'assemblage des adaptateurs (ADR-008).

#[cfg(test)]
mod acl_tests;
pub mod actions;
pub mod calendar;
pub mod carddav;
#[cfg(test)]
mod command_tests;
pub mod commands;
pub mod compose;
pub mod contact_duplicates;
pub mod contact_export;
pub mod contact_import;
pub mod contact_lists;
pub mod contacts;
pub mod folders;
pub mod ipc;
pub mod labels;
pub mod logs;
pub mod mail;
pub mod protocols;
pub mod reading;
pub mod remote_images;
pub mod search;
pub mod settings;
pub mod single_instance;
pub mod state;
pub mod task_from_mail;
pub mod tasks;
#[cfg(test)]
mod test_app;
pub mod updates;

use norelly_domain::ports::AccountRepository;
use tauri::Manager;

/// Chemin des bindings TypeScript générés, relatif à `app/src-tauri`.
pub const BINDINGS_PATH: &str = "../src/lib/ipc/bindings.ts";

/// Constructeur du contrat IPC : liste des commandes exposées.
#[must_use]
pub fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(tauri_specta::collect_commands![
            commands::list_accounts,
            commands::discover_settings,
            commands::add_account,
            commands::check_display_name,
            commands::oauth_provider_for,
            commands::cancel_oauth_sign_in,
            commands::add_oauth_account,
            commands::reconnect_account,
            commands::change_password,
            commands::change_servers,
            commands::trust_certificate,
            commands::allow_file_secrets,
            commands::secrets_backend,
            commands::remove_account,
            reading::list_folders,
            reading::list_conversations,
            reading::conversation_messages,
            reading::open_message,
            reading::allow_remote_images,
            reading::reading_preferences,
            reading::set_prefer_plain_text,
            reading::sync_account,
            reading::open_external,
            reading::open_site_page,
            reading::save_attachment,
            reading::open_attachment,
            actions::perform_action,
            actions::mark_opened_seen,
            actions::undo_actions,
            actions::set_archive_folder,
            labels::list_labels,
            labels::label_menu,
            labels::create_label,
            labels::set_label_color,
            labels::rename_label,
            labels::delete_label,
            folders::create_folder,
            folders::rename_folder,
            folders::move_folder,
            folders::delete_folder,
            search::search_messages,
            settings::get_settings,
            settings::save_settings,
            settings::show_notification,
            compose::prepare_compose,
            compose::save_draft,
            compose::send_draft,
            compose::discard_draft,
            compose::schedule_draft,
            compose::unschedule_send,
            compose::list_drafts,
            compose::open_draft,
            compose::outbox,
            compose::retry_send,
            compose::cancel_send,
            compose::parse_recipient,
            compose::check_recipients,
            compose::suggest_contacts,
            compose::pick_attachments,
            compose::attach_dropped,
            contacts::list_contacts,
            contacts::get_contact,
            contacts::create_contact,
            contacts::update_contact,
            contacts::delete_contacts,
            contact_import::preview_contact_import,
            contact_import::apply_contact_import,
            contact_import::discard_contact_import,
            contact_export::export_contacts,
            contact_duplicates::find_contact_duplicates,
            contact_duplicates::dismiss_contact_duplicates,
            contact_duplicates::merge_contacts,
            contact_duplicates::preview_contact_merge,
            contact_lists::list_contact_lists,
            contact_lists::get_contact_list,
            contact_lists::create_contact_list,
            contact_lists::update_contact_list,
            contact_lists::delete_contact_list,
            contact_lists::add_to_contact_list,
            contact_lists::expand_contact_list,
            contact_lists::suggest_contact_lists,
            carddav::find_carddav_books,
            carddav::connect_carddav,
            carddav::carddav_status,
            carddav::sync_carddav,
            carddav::disconnect_carddav,
            calendar::list_calendars,
            calendar::ensure_primary_calendars,
            calendar::read_calendar_period,
            calendar::agenda_tasks::read_calendar_tasks,
            calendar::availability::calendar_availability,
            calendar::create_calendar,
            calendar::rename_calendar,
            calendar::set_calendar_color,
            calendar::set_calendar_visible,
            calendar::calendar_event_count,
            calendar::delete_calendar,
            calendar::export::export_calendar,
            calendar::export::prepare_event_mail,
            calendar::read_calendar_planning,
            calendar::import::preview_calendar_import,
            calendar::import::apply_calendar_import,
            calendar::import::discard_calendar_import,
            calendar::search::search_calendar_events,
            calendar::events::create_calendar_event,
            calendar::events::get_calendar_event,
            calendar::events::update_calendar_event,
            calendar::events::delete_calendar_event,
            calendar::scheduling::invitation_route,
            calendar::from_mail::prepare_event_from_message,
            calendar::from_mail::find_linked_mail,
            task_from_mail::prepare_task_from_message,
            calendar::invitations::message_invitation,
            calendar::attachment::calendar_attachment,
            calendar::attachment::preview_calendar_attachment_import,
            calendar::invitation_actions::add_invitation_to_calendar,
            calendar::invitation_actions::remove_cancelled_event,
            calendar::invitations::accept_counter,
            calendar::invitations::decline_counter,
            calendar::invitation_reply::respond_to_invitation,
            calendar::invitations::propose_new_time,
            calendar::occurrences::get_calendar_occurrence,
            calendar::occurrences::update_calendar_occurrence,
            calendar::occurrences::delete_calendar_occurrence,
            calendar::reminders::start_reminders,
            calendar::reminders::list_reminders,
            calendar::reminders::snooze_reminder,
            calendar::reminders::dismiss_reminder,
            calendar::reminders::dismiss_all_reminders,
            calendar::subscriptions::subscribe_calendar,
            calendar::subscriptions::refresh_calendar_subscription,
            calendar::subscriptions::unsubscribe_calendar,
            calendar::online::propose_online_calendar,
            calendar::online::find_online_calendars,
            calendar::online::confirm_online_calendar_host,
            calendar::online::skip_online_calendar_host,
            calendar::online::forget_online_calendar_search,
            calendar::online::link_online_calendars,
            calendar::online::online_calendar_status,
            calendar::online::sync_online_calendar,
            calendar::online::unlink_online_calendar,
            calendar::sharing::calendar_sharing_support,
            calendar::sharing::calendar_shares,
            calendar::sharing::share_calendar,
            calendar::sharing::unshare_calendar,
            calendar::sharing::calendar_share_invitations,
            calendar::sharing::reply_calendar_share,
            tasks::list_task_lists,
            tasks::ensure_default_task_list,
            tasks::create_task_list,
            tasks::rename_task_list,
            tasks::delete_task_list,
            tasks::export::export_task_list,
            tasks::list_tasks,
            tasks::get_task,
            tasks::create_task,
            tasks::update_task,
            tasks::set_task_done,
            tasks::set_task_priority,
            tasks::set_task_in_process,
            tasks::view_tasks,
            tasks::delete_task,
            tasks::create_subtask,
            tasks::complete_task_with_subtasks,
            updates::update_status,
            updates::install_update,
        ])
        .events(tauri_specta::collect_events![
            ipc::SyncEventDto,
            ipc::ComposeEventDto,
            ipc::UpdateEventDto,
            ipc::ReminderEventDto,
            ipc::CalendarSubscriptionEventDto,
            ipc::OnlineCalendarEventDto
        ])
        // Borne du domaine reprise telle quelle par l'interface (cases
        // cochées du carnet) : Rust reste seul juge.
        .constant(
            "MAX_CONTACT_SELECTION",
            norelly_domain::contacts::MAX_CONTACT_SELECTION,
        )
        // Taille maximale du carnet, citée par le message d'un carnet
        // plein ; Rust seul la fait respecter.
        .constant("MAX_CONTACTS", norelly_domain::contacts::MAX_CONTACTS)
        // Bornes d'une fiche : lignes d'adresses postales et de sites
        // proposées par le formulaire ; Rust revalide.
        .constant(
            "MAX_POSTAL_ADDRESSES",
            norelly_domain::contact_details::MAX_POSTAL_ADDRESSES,
        )
        .constant(
            "MAX_CONTACT_WEBSITES",
            norelly_domain::contact_details::MAX_CONTACT_WEBSITES,
        )
        // Limite de destinataires d'un message, pour le texte de
        // l'avertissement de l'éditeur ; la décision passe par
        // `check_recipients`.
        .constant(
            "MAX_RECIPIENTS",
            norelly_domain::compose::draft::MAX_RECIPIENTS,
        )
}

/// Configuration de l'export TypeScript (en-tête stable).
#[must_use]
pub fn typescript() -> specta_typescript::Typescript {
    specta_typescript::Typescript::default()
        .header("// Fichier généré par tauri-specta (app/src-tauri) : ne pas modifier.\n// Régénérer : ./scripts/gen-bindings.sh\n")
}

/// Lance l'application.
///
/// # Panics
/// Si la boucle d'événements Tauri ne peut pas démarrer (erreur fatale au
/// lancement, rien à récupérer).
#[allow(clippy::expect_used)]
pub fn run() {
    let builder = specta_builder();
    let app = protocols::register(tauri::Builder::default())
        .plugin(protocols::navigation_guard())
        .plugin(tauri_plugin_dialog::init());
    // Installateur NSIS seulement (ADR-006) : aucune permission accordée à
    // l'interface, le module n'est appelé que depuis Rust (`updates`).
    #[cfg(feature = "updater")]
    let app = app.plugin(tauri_plugin_updater::Builder::new().build());
    let app = app
        .manage(updates::Updates::default())
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app);
            let data_dir = app.path().app_data_dir()?;
            logs::init(&data_dir);
            // Relance de Norelly : la fenêtre revient au premier plan.
            if let Some(endpoint) = app.try_state::<single_instance::Endpoint>() {
                let handle = app.handle().clone();
                single_instance::listen(endpoint.inner().clone(), move || {
                    bring_main_window_back(&handle)
                });
            }
            let cache_dir = app.path().app_cache_dir()?;
            let state = state::AppState::open(&data_dir, &cache_dir)?;
            app.manage(state);
            #[cfg(feature = "updater")]
            updates::spawn_checks(app.handle());
            // Fichiers déposés sur la fenêtre : les chemins viennent de
            // l'événement natif et restent ici ; l'interface ne reçoit
            // qu'un jeton (`attach_dropped`).
            if let Some(window) = app.get_webview_window("main") {
                let handle = app.handle().clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop {
                        paths, ..
                    }) = event
                    {
                        let files: Vec<_> = paths.iter().filter(|p| p.is_file()).cloned().collect();
                        if files.is_empty() {
                            return;
                        }
                        let count = u32::try_from(files.len()).unwrap_or(u32::MAX);
                        let token = handle
                            .state::<state::AppState>()
                            .mail
                            .remember_dropped(files);
                        let _ = tauri_specta::Event::emit(
                            &ipc::ComposeEventDto::FilesDropped { token, count },
                            &handle,
                        );
                    }
                });
            }
            // Rafraîchissement périodique des agendas abonnés par lien.
            let handle = app.handle().clone();
            app.state::<state::AppState>()
                .subscriptions
                .start(move |updated| {
                    handle.state::<state::AppState>().reminders.changed();
                    let event = calendar::subscriptions::event_dto(&updated);
                    let _ = tauri_specta::Event::emit(&event, &handle);
                });
            // Synchronisation de l'agenda en ligne des comptes reliés.
            let handle = app.handle().clone();
            app.state::<state::AppState>()
                .online
                .start(move |account, result| {
                    if result.is_ok_and(|report| report.pulled > 0) {
                        handle.state::<state::AppState>().reminders.changed();
                    }
                    if let Some(event) = calendar::online::event_dto(account) {
                        let _ = tauri_specta::Event::emit(&event, &handle);
                    }
                });
            // Ménage des photos de contact qu'aucun contact ne porte plus.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                state::sweep_contact_photos(&handle.state::<state::AppState>()).await;
            });
            // Synchronisation de chaque compte enregistré.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<state::AppState>();
                match state.accounts.list().await {
                    Ok(accounts) => {
                        for account in &accounts {
                            if let Err(e) = state
                                .mail
                                .start(
                                    &handle,
                                    account,
                                    &state.secrets,
                                    &state.exceptions,
                                    &state.contacts,
                                )
                                .await
                            {
                                tracing::warn!(error = %e, "synchronisation non démarrée");
                            }
                        }
                    }
                    Err(e) => tracing::error!(error = %e, "lecture des comptes"),
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("échec du démarrage de Norelly");
    // Instance unique (ADR-006) : verrou pris avant l'ouverture de la base
    // (`setup`) et avant la création de la fenêtre (au lancement de la
    // boucle d'événements). Un second lancement ramène la fenêtre de
    // l'instance déjà lancée et se termine sans rien ouvrir. Un échec est
    // écrit dans le journal (seul témoin : ni fenêtre ni base à ce stade).
    let data_dir = match app.path().app_data_dir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("Norelly : démarrage impossible ({e})");
            std::process::exit(1);
        }
    };
    match single_instance::start(&data_dir) {
        Ok(single_instance::Launch::Primary { lock, endpoint }) => {
            app.manage(lock);
            app.manage(endpoint);
        }
        Ok(single_instance::Launch::Secondary { answered }) => {
            if !answered {
                single_instance::log_startup(&data_dir, &single_instance::StartupNotice::NoAnswer);
            }
            return;
        }
        Err(e) => {
            single_instance::log_startup(
                &data_dir,
                &single_instance::StartupNotice::LockFailed(e.clone()),
            );
            eprintln!("Norelly : démarrage impossible ({e})");
            std::process::exit(1);
        }
    }
    app.run(|_, _| {});
}

/// Restaure, affiche et donne le focus à la fenêtre principale. `false`
/// si elle n'existe pas (pas encore créée, ou application en train de se
/// fermer).
fn bring_main_window_back<R: tauri::Runtime>(handle: &tauri::AppHandle<R>) -> bool {
    let Some(window) = handle.get_webview_window("main") else {
        return false;
    };
    let _ = window.unminimize();
    let shown = window.show().is_ok();
    let _ = window.set_focus();
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les bindings TypeScript commités correspondent au contrat Rust.
    /// Pour les régénérer : `./scripts/gen-bindings.sh`.
    #[test]
    fn bindings_are_up_to_date() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let committed = manifest.join(BINDINGS_PATH);
        let generated =
            std::env::temp_dir().join(format!("norelly-bindings-{}.ts", std::process::id()));
        if let Err(e) = specta_builder().export(typescript(), &generated) {
            panic!("export des bindings impossible : {e}");
        }
        let fresh = std::fs::read_to_string(&generated).unwrap_or_default();
        let _ = std::fs::remove_file(&generated);
        if std::env::var_os("NORELLY_UPDATE_BINDINGS").is_some() {
            if let Err(e) = std::fs::write(&committed, &fresh) {
                panic!("écriture de {} : {e}", committed.display());
            }
            return;
        }
        let current = std::fs::read_to_string(&committed).unwrap_or_default();
        assert!(
            current == fresh,
            "bindings TypeScript périmés ({}) : lancer ./scripts/gen-bindings.sh",
            committed.display()
        );
    }
}
