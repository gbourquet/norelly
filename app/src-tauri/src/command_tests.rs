//! Commandes IPC appelées sans webview (application factice) : entrées
//! revalidées, codes d'erreur, effets sur le stockage réel.

use crate::actions::{mark_opened_seen, perform_action, set_archive_folder, undo_actions};
use crate::compose::{
    cancel_send, discard_draft, outbox, prepare_compose, retry_send, save_draft, send_draft,
    suggest_contacts,
};
use crate::ipc::{
    ActionDto, ComposeKindDto, ErrorCodeDto, FieldDto, IpcError, OutboxStateDto, RecipientDto,
    ScopeDto,
};
use crate::reading::{list_conversations, list_folders};
use crate::test_app::test_app;
use norelly_domain::ports::{OutboxStore, OutgoingMessage};

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

fn id32(raw: i64) -> u32 {
    u32::try_from(raw).unwrap_or_else(|_| panic!("identifiant"))
}

#[tokio::test]
async fn folders_conversations_and_actions_round_trip() {
    let t = test_app().await;
    let account = id32(t.account.get());
    let folders = list_folders(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(folders.len(), 3);
    let inbox = folders
        .iter()
        .find(|f| f.role == "inbox")
        .map(|f| f.id)
        .unwrap_or_else(|| panic!("INBOX"));
    let scope = ScopeDto::Mailbox { id: inbox };
    let page = list_conversations(t.state(), scope.clone(), None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(page.items.len(), 2);
    let first = page.items[0].id;

    let result = perform_action(t.state(), vec![first], scope.clone(), ActionDto::Delete)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(result.messages, 1);
    let after = list_conversations(t.state(), scope.clone(), None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(after.items.len(), 1, "masquée tout de suite");
    let undone = undo_actions(t.state(), result.ops)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(undone, 1);

    // Entrées refusées.
    assert_eq!(
        code(perform_action(t.state(), vec![0], scope.clone(), ActionDto::Delete).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Conversation))
    );
    assert_eq!(
        code(
            perform_action(
                t.state(),
                vec![first; 1001],
                scope.clone(),
                ActionDto::Archive
            )
            .await
        )
        .0,
        ErrorCodeDto::TooManyMessages
    );
    assert_eq!(
        code(undo_actions(t.state(), vec![0]).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    // Pas de dossier d'archives ni de repli : refus explicite.
    assert_eq!(
        code(perform_action(t.state(), vec![first], scope, ActionDto::Archive).await).0,
        ErrorCodeDto::NoArchive
    );
    // Repli : seulement un dossier du compte.
    assert_eq!(
        code(set_archive_folder(t.state(), account, Some(999_999)).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Mailbox))
    );
    set_archive_folder(t.state(), account, Some(inbox))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(set_archive_folder(t.state(), 0, None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
}

/// Message aux adresses illisibles (base altérée) : montré sans
/// destinataire, il peut être retiré, sans empêcher de lire ni d'annuler les
/// autres.
#[tokio::test]
async fn an_unreadable_outbox_message_can_be_cancelled() {
    let t = test_app().await;
    let account = id32(t.account.get());
    let state = t.state();
    let mut ids = Vec::new();
    for from in ["a@b.fr\r\nDATA", "alice@example.com"] {
        let message = OutgoingMessage {
            from: from.into(),
            recipients: vec!["bob@example.com".into()],
            raw: b"Subject: x\r\n\r\ncorps".to_vec(),
        };
        let id = state
            .mail
            .compose
            .enqueue(t.account, &message, b"copie", "Sujet", None, i64::MAX)
            .await
            .unwrap_or_else(|e| panic!("{e}"));
        ids.push(id32(id.get()));
    }
    let items = outbox(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(items.len(), 2);
    assert!(matches!(items[0].state, OutboxStateDto::Queued { .. }));
    assert!(items[0].recipients.is_empty());
    assert!(matches!(items[1].state, OutboxStateDto::Queued { .. }));
    for id in ids {
        cancel_send(t.state(), account, id)
            .await
            .unwrap_or_else(|e| panic!("{e:?}"));
    }
    assert!(
        outbox(t.state(), account)
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .is_empty()
    );
}

#[tokio::test]
async fn drafts_are_saved_sent_listed_and_cancelled() {
    let t = test_app().await;
    let account = id32(t.account.get());
    let mut draft = prepare_compose(t.state(), account, ComposeKindDto::New, None, String::new())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!((draft.account, draft.id), (account, None));
    // Réponse sans message : refusée.
    assert_eq!(
        code(
            prepare_compose(
                t.state(),
                account,
                ComposeKindDto::Reply,
                None,
                String::new()
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );

    draft.subject = "Bonjour".into();
    draft.html = "<p>Salut</p>".into();
    let saved = save_draft(t.state(), draft.clone())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(saved.revision, 1);
    draft.id = Some(saved.id);
    // Sans destinataire : refus du domaine.
    assert_eq!(
        code(send_draft(t.state(), draft.clone()).await).0,
        ErrorCodeDto::NoRecipient
    );
    draft.to = vec![RecipientDto {
        name: "Bob".into(),
        address: "bob@example.com".into(),
    }];
    let queued = send_draft(t.state(), draft.clone())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let items = outbox(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, queued);
    assert!(matches!(items[0].state, OutboxStateDto::Queued { .. }));
    // Pas en échec : rien à relancer ; annulation possible.
    assert_eq!(
        code(retry_send(t.state(), account, queued).await).0,
        ErrorCodeDto::OutboxBusy
    );
    cancel_send(t.state(), account, queued)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        outbox(t.state(), account)
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .is_empty()
    );
    assert_eq!(
        code(cancel_send(t.state(), account, queued).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Outbox))
    );

    // Brouillon abandonné.
    let other = save_draft(
        t.state(),
        crate::ipc::DraftDto {
            id: None,
            ..draft.clone()
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    discard_draft(t.state(), other.id)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(discard_draft(t.state(), 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Draft))
    );
}

#[tokio::test]
async fn contacts_come_from_received_messages() {
    let t = test_app().await;
    let account = id32(t.account.get());
    let found = suggest_contacts(t.state(), account, "e1@".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        found.iter().map(|r| r.address.as_str()).collect::<Vec<_>>(),
        ["e1@example.com"]
    );
    assert_eq!(
        code(suggest_contacts(t.state(), 0, "e".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
    assert!(!t.messages.is_empty());
}

#[test]
fn typed_recipients_are_read_by_the_domain() {
    use crate::compose::parse_recipient;
    let read = |raw: &str| parse_recipient(raw.into()).map(|r| (r.name, r.address));
    assert_eq!(
        read(" \"Dupont, Bob\" <bob@example.com> ").ok(),
        Some(("Dupont, Bob".into(), "bob@example.com".into()))
    );
    // Nom qui imite une adresse : seule l'adresse réelle est gardée.
    assert_eq!(
        read("Banque <support@banque.fr> <pirate@exemple.net>").ok(),
        Some((String::new(), "pirate@exemple.net".into()))
    );
    assert_eq!(
        code(read("pas une adresse")),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Address))
    );
}

#[tokio::test]
async fn suggestions_name_contacts_from_the_book_first() {
    use crate::contacts::create_contact;
    let t = test_app().await;
    let account = id32(t.account.get());
    let eve = create_contact(t.state(), card("Ève", "Un", &["E1@example.com"]))
        .await
        .unwrap_or_else(fail);
    let found = suggest_contacts(t.state(), account, "e1@".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        found,
        [crate::ipc::RecipientSuggestionDto {
            name: "Ève Un".into(),
            address: "E1@example.com".into(),
            contact: Some(eve.id),
        }],
        "adresse du carnet et adresse collectée : une seule suggestion, celle du carnet"
    );
    // Recherche par nom du carnet, absent des messages.
    let by_name = suggest_contacts(t.state(), account, "ève".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(by_name.first().and_then(|s| s.contact), Some(eve.id));
}

#[tokio::test]
async fn cancelling_the_oauth_sign_in_forgets_the_kept_one() {
    use crate::commands::cancel_oauth_sign_in;
    use norelly_domain::address::EmailAddress;
    use norelly_domain::credentials::Secret;
    use norelly_domain::oauth::OAuthProvider;
    use norelly_domain::ports::OAuthGrant;
    let t = test_app().await;
    let address = EmailAddress::parse("bob@outlook.com").unwrap_or_else(|_| panic!("adresse"));
    let grant = OAuthGrant {
        access_token: Secret::new("acc".to_owned()),
        expires_in: 3_600,
        refresh_token: Some(Secret::new("r1".to_owned())),
        identity: None,
        granted_scopes: None,
    };
    let tokens = &t.state().tokens;
    let cancelled = tokens.sign_in_cancellation();
    tokens.keep_pending(
        OAuthProvider::Microsoft,
        &address,
        grant,
        tokens.now(),
        &cancelled,
    );
    cancel_oauth_sign_in(t.state());
    assert!(
        tokens.take_pending(&address).is_none(),
        "connexion gardée oubliée"
    );
}

#[tokio::test]
async fn accounts_are_listed_and_removed() {
    use crate::commands::{list_accounts, remove_account, trust_certificate};
    let t = test_app().await;
    let accounts = list_accounts(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].address, "alice@example.com");
    // Certificat jamais présenté à l'utilisateur : pas de confiance possible.
    assert_eq!(
        code(trust_certificate(t.state(), "imap.example.com".into(), "AA:BB".into()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Certificate))
    );
    assert_eq!(
        code(remove_account(t.state(), 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
    remove_account(t.state(), id32(t.account.get()))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        list_accounts(t.state())
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .is_empty()
    );
}

#[tokio::test]
async fn reading_commands_revalidate_and_answer() {
    use crate::reading::{
        allow_remote_images, conversation_messages, open_attachment, open_external, open_message,
        reading_preferences, set_prefer_plain_text, sync_account,
    };
    let t = test_app().await;
    let account = id32(t.account.get());
    let message = id32(t.messages[0].get());

    // Message ouvert (corps absent : vue sans contenu, pas d'erreur).
    let view = open_message(t.state(), message)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(view.id, message);
    assert_eq!(
        code(open_message(t.state(), 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    assert_eq!(
        code(open_message(t.state(), 999_999).await).0,
        ErrorCodeDto::NotFound
    );

    // Conversation du message.
    let folders = list_folders(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let inbox = folders
        .iter()
        .find(|f| f.role == "inbox")
        .map(|f| f.id)
        .unwrap_or_else(|| panic!("INBOX"));
    let page = list_conversations(t.state(), ScopeDto::Mailbox { id: inbox }, None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let messages = conversation_messages(t.state(), page.items[0].id)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(messages.len(), 1);
    assert_eq!(
        code(conversation_messages(t.state(), 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Conversation))
    );

    // Préférences de lecture.
    set_prefer_plain_text(t.state(), true)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        reading_preferences(t.state())
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .prefer_plain_text
    );
    allow_remote_images(t.state(), message)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));

    // Liens : seuls http, https et mailto (aucune ouverture tentée ici).
    for bad in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,x",
    ] {
        assert_eq!(
            code(open_external(bad.into()).await).0,
            ErrorCodeDto::LinkRefused,
            "{bad}"
        );
    }
    // Pièce jointe introuvable, partie invalide.
    assert_eq!(
        code(open_attachment(t.state(), message, "pas-une-partie".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Part))
    );
    assert_eq!(
        code(open_attachment(t.state(), message, "1.9".into()).await).0,
        ErrorCodeDto::NotFound
    );
    // Compte inconnu ou invalide.
    assert_eq!(
        code(sync_account(t.state(), 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
}

fn plain(segments: &[crate::ipc::SegmentDto]) -> String {
    segments.iter().map(|s| s.text.as_str()).collect()
}

fn hits(segments: &[crate::ipc::SegmentDto]) -> Vec<&str> {
    segments
        .iter()
        .filter(|s| s.hit)
        .map(|s| s.text.as_str())
        .collect()
}

#[tokio::test]
async fn search_finds_messages_with_highlighted_segments() {
    use crate::ipc::SearchScopeDto;
    use crate::search::search_messages;
    let t = test_app().await;
    let account = id32(t.account.get());
    let page = search_messages(t.state(), "sujet".into(), SearchScopeDto::All, 60, 0, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.next, None);
    let subjects: Vec<String> = page.items.iter().map(|h| plain(&h.subject)).collect();
    assert_eq!(
        subjects,
        ["Sujet 2", "Sujet 1"],
        "à pertinence égale : le plus récent"
    );
    let first = &page.items[0];
    assert_eq!(hits(&first.subject), ["Sujet"]);
    assert_eq!(first.account, account);
    assert!(first.conversation.is_some());
    assert!(first.unread && !first.flagged);
    assert_eq!(
        first.from.as_ref().map(|f| f.address.as_str()),
        Some("e2@example.com")
    );

    let one = search_messages(t.state(), "from:e1".into(), SearchScopeDto::All, 0, 0, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        one.items
            .iter()
            .map(|h| plain(&h.subject))
            .collect::<Vec<_>>(),
        ["Sujet 1"]
    );
    assert!(
        hits(&one.items[0].subject).is_empty(),
        "terme de l'expéditeur : sujet non surligné"
    );

    let scoped = search_messages(
        t.state(),
        "sujet".into(),
        SearchScopeDto::Account { id: account },
        0,
        1,
        1,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(scoped.items.len(), 1);
    assert_eq!(scoped.next, None, "dernière page");

    let empty = search_messages(t.state(), "  ".into(), SearchScopeDto::All, 0, 0, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(empty.items.is_empty());
}

#[tokio::test]
async fn search_inputs_are_revalidated() {
    use crate::ipc::SearchScopeDto;
    use crate::search::search_messages;
    let t = test_app().await;
    let long = "a".repeat(norelly_domain::search::MAX_QUERY_CHARS + 1);
    assert_eq!(
        code(search_messages(t.state(), long, SearchScopeDto::All, 0, 0, 50).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Query))
    );
    let many = vec!["a"; norelly_domain::search::MAX_CLAUSES + 1].join(" ");
    assert_eq!(
        code(search_messages(t.state(), many, SearchScopeDto::All, 0, 0, 50).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Query))
    );
    assert_eq!(
        code(search_messages(t.state(), "a".into(), SearchScopeDto::All, 15 * 60, 0, 50).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Query))
    );
    assert_eq!(
        code(
            search_messages(
                t.state(),
                "a".into(),
                SearchScopeDto::Account { id: 0 },
                0,
                0,
                50
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
    assert_eq!(
        code(
            search_messages(
                t.state(),
                "a".into(),
                SearchScopeDto::Mailbox { id: 0 },
                0,
                0,
                50
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Mailbox))
    );
}

#[tokio::test]
async fn settings_round_trip_and_are_revalidated() {
    use crate::ipc::{LanguageDto, SettingsDto, UpdateCheckDto};
    use crate::settings::{get_settings, save_settings};
    let t = test_app().await;
    let first = get_settings(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(first.language, LanguageDto::System);
    assert_eq!(
        first.update_check,
        UpdateCheckDto::NotAsked,
        "question pas encore posée"
    );
    assert!(first.notifications && !first.notification_privacy);
    assert_eq!(first.mark_seen_delay_secs, Some(5));
    assert_eq!(first.default_reminder_minutes, Some(10));
    let chosen = SettingsDto {
        language: LanguageDto::En,
        update_check: UpdateCheckDto::Enabled,
        notifications: true,
        notification_privacy: true,
        attachment_threshold: 4 * 1024 * 1024,
        mark_seen_delay_secs: Some(20),
        default_reminder_minutes: Some(1440),
    };
    save_settings(t.state(), chosen)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        get_settings(t.state())
            .await
            .unwrap_or_else(|e| panic!("{e:?}")),
        chosen
    );
    let invalid = SettingsDto {
        attachment_threshold: 1,
        ..chosen
    };
    assert_eq!(
        code(save_settings(t.state(), invalid).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Settings))
    );
    let never = SettingsDto {
        mark_seen_delay_secs: None,
        ..chosen
    };
    save_settings(t.state(), never)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        get_settings(t.state())
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .mark_seen_delay_secs,
        None,
        "jamais de marquage automatique"
    );
    let invalid = SettingsDto {
        mark_seen_delay_secs: Some(61),
        ..chosen
    };
    assert_eq!(
        code(save_settings(t.state(), invalid).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Settings))
    );
    let no_reminder = SettingsDto {
        default_reminder_minutes: None,
        ..chosen
    };
    save_settings(t.state(), no_reminder)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        get_settings(t.state())
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .default_reminder_minutes,
        None,
        "aucun rappel par défaut"
    );
    let invalid = SettingsDto {
        default_reminder_minutes: Some(28 * 24 * 60 + 1),
        ..chosen
    };
    assert_eq!(
        code(save_settings(t.state(), invalid).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Settings))
    );
}

#[tokio::test]
async fn drafts_are_listed_reopened_scheduled_and_taken_back() {
    use crate::compose::{list_drafts, open_draft, schedule_draft, unschedule_send};
    let t = test_app().await;
    let account = id32(t.account.get());
    let mut draft = prepare_compose(t.state(), account, ComposeKindDto::New, None, String::new())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    draft.subject = "Programmé".into();
    draft.html = "<p>Plus tard</p>".into();
    draft.to = vec![RecipientDto {
        name: "Bob".into(),
        address: "bob@example.com".into(),
    }];
    let saved = save_draft(t.state(), draft.clone())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    draft.id = Some(saved.id);
    let listed = list_drafts(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .local;
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].id, listed[0].subject.as_str()),
        (saved.id, "Programmé")
    );
    assert_eq!(listed[0].to, ["bob@example.com"]);
    let reopened = open_draft(t.state(), saved.id)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(reopened.subject, "Programmé");
    assert_eq!(reopened.id, Some(saved.id));
    assert_eq!(
        code(open_draft(t.state(), 9999).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Draft))
    );

    let in_an_hour =
        u32::try_from(norelly_application::account_actor::unix_now() + 3600).unwrap_or(u32::MAX);
    let queued = schedule_draft(t.state(), draft.clone(), in_an_hour)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        list_drafts(t.state(), account)
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .local
            .is_empty()
    );
    let items = outbox(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(matches!(
        items.iter().find(|i| i.id == queued).map(|i| &i.state),
        Some(OutboxStateDto::Queued { not_before }) if *not_before == in_an_hour
    ));
    let back = unschedule_send(t.state(), account, queued)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(back.subject, "Programmé");
    assert!(back.id.is_some());
    assert!(
        outbox(t.state(), account)
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .is_empty()
    );
    assert_eq!(
        code(unschedule_send(t.state(), account, queued).await).0,
        ErrorCodeDto::NotFound,
        "déjà repris : plus dans la file"
    );
    let far = u32::MAX;
    assert_eq!(
        code(schedule_draft(t.state(), back, far).await).0,
        ErrorCodeDto::ScheduleTooFar
    );
}

#[tokio::test]
async fn drafts_from_another_client_are_listed_and_resumed() {
    use crate::compose::list_drafts;
    use norelly_domain::mailbox::{MailboxName, MailboxRole, RemoteMailbox};
    use norelly_domain::ports::{BlobStore, MailStore, StoredBody, SyncBatch};
    let t = test_app().await;
    let account = id32(t.account.get());
    let store = &t.state().mail.store;
    let mailbox = |name: &str, role| RemoteMailbox {
        name: MailboxName::parse(name).unwrap_or_else(|_| panic!("{name}")),
        delimiter: Some('/'),
        role,
        selectable: true,
    };
    let boxes = store
        .replace_mailboxes(
            t.account,
            &[
                mailbox("INBOX", MailboxRole::Inbox),
                mailbox("Corbeille", MailboxRole::Trash),
                mailbox("Envoyés", MailboxRole::Sent),
                mailbox("Brouillons", MailboxRole::Drafts),
            ],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let drafts_box = boxes
        .iter()
        .find(|m| m.mailbox.role == MailboxRole::Drafts)
        .map(|m| m.id)
        .unwrap_or_else(|| panic!("Brouillons"));
    let mut foreign = norelly_test_support::mail_contracts::sample_message(1, 5_000, true);
    foreign.meta.headers.subject = "Pas fini".into();
    let raw = b"To: bob@example.com\r\nSubject: Pas fini\r\n\r\nTexte en cours\r\n".to_vec();
    foreign.body = StoredBody::Full(
        t.state()
            .mail
            .blobs
            .put(t.account, raw)
            .await
            .unwrap_or_else(|e| panic!("{e}")),
    );
    store
        .apply_sync(
            drafts_box,
            &SyncBatch {
                new: vec![foreign],
                ..SyncBatch::default()
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let drafts = list_drafts(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(drafts.remote.len(), 1);
    assert_eq!(drafts.remote[0].subject, "Pas fini");
    let resumed = prepare_compose(
        t.state(),
        account,
        ComposeKindDto::Resume,
        Some(drafts.remote[0].message),
        String::new(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(resumed.subject, "Pas fini");
    assert_eq!(
        resumed.to.first().map(|r| r.address.as_str()),
        Some("bob@example.com")
    );
    assert!(resumed.html.contains("Texte en cours"));
}

/// « Reprendre » ne vise qu'un message du
/// dossier « Brouillons » du compte, vérifié en Rust avant tout
/// téléchargement.
#[tokio::test]
async fn only_drafts_folder_messages_can_be_resumed() {
    let t = test_app().await;
    let account = id32(t.account.get());
    let inbox_message = id32(t.messages[0].get());
    assert_eq!(
        code(
            prepare_compose(
                t.state(),
                account,
                ComposeKindDto::Resume,
                Some(inbox_message),
                String::new()
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
}

#[tokio::test]
async fn created_or_moved_folder_id_is_looked_up_in_its_own_account_only() {
    use crate::folders::local_id;
    use crate::reading::list_folders;
    use norelly_domain::mailbox::{MailboxName, MailboxRole, RemoteMailbox};
    use norelly_domain::ports::{AccountRepository, MailStore};

    let t = test_app().await;
    let account = t.account;
    let inbox = list_folders(t.state(), id32(account.get()))
        .await
        .unwrap_or_else(fail)
        .into_iter()
        .find(|f| f.name == "INBOX")
        .map(|f| f.id)
        .unwrap_or_else(|| panic!("boîte de réception"));
    let factures = MailboxName::parse("Factures").unwrap_or_else(|e| panic!("{e}"));
    // « Factures » n'existe que dans le compte de Bob.
    let other = t
        .state()
        .accounts
        .insert(&norelly_test_support::contracts::sample_account(
            "bob@example.com",
            false,
        ))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id();
    let bob = t
        .state()
        .mail
        .store
        .replace_mailboxes(
            other,
            &[RemoteMailbox {
                name: factures.clone(),
                delimiter: Some('/'),
                role: MailboxRole::Normal,
                selectable: true,
            }],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let bob_factures = bob
        .first()
        .map(|m| id32(m.id.get()))
        .unwrap_or_else(|| panic!("dossier de bob"));

    // Dossier du compte : son identifiant local.
    assert_eq!(
        local_id(&t.state(), account, &MailboxName::inbox())
            .await
            .unwrap_or_else(fail),
        Some(inbox)
    );
    // Même nom dans un autre compte : jamais renvoyé.
    assert_eq!(
        local_id(&t.state(), account, &factures)
            .await
            .unwrap_or_else(fail),
        None
    );
    assert_eq!(
        local_id(&t.state(), other, &factures)
            .await
            .unwrap_or_else(fail),
        Some(bob_factures)
    );
}

#[tokio::test]
async fn folder_creation_revalidates_its_inputs() {
    use crate::folders::create_folder;
    use norelly_domain::ports::{AccountRepository, MailStore};

    let t = test_app().await;
    let account = id32(t.account.get());
    assert_eq!(
        code(create_folder(t.state(), 0, "Factures".into(), None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
    assert_eq!(
        code(create_folder(t.state(), account, "Factures".into(), Some(0)).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Mailbox))
    );
    // Parent inconnu : refusé avant tout envoi.
    assert_eq!(
        code(create_folder(t.state(), account, "Factures".into(), Some(999_999)).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Mailbox))
    );
    // Parent qui existe, mais dans un autre compte : refusé aussi.
    let other = t
        .state()
        .accounts
        .insert(&norelly_test_support::contracts::sample_account(
            "bob@example.com",
            false,
        ))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id();
    let others = t
        .state()
        .mail
        .store
        .replace_mailboxes(
            other,
            &[norelly_domain::mailbox::RemoteMailbox {
                name: norelly_domain::mailbox::MailboxName::inbox(),
                delimiter: Some('/'),
                role: norelly_domain::mailbox::MailboxRole::Inbox,
                selectable: true,
            }],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let foreign = others
        .first()
        .map(|m| id32(m.id.get()))
        .unwrap_or_else(|| panic!("dossier de bob"));
    assert_eq!(
        code(create_folder(t.state(), account, "Factures".into(), Some(foreign)).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Mailbox))
    );
    // Nom démesuré : refusé sans passer par le serveur.
    assert_eq!(
        code(create_folder(t.state(), account, "x".repeat(10_000), None).await).0,
        ErrorCodeDto::FolderNameTooLong
    );
    // Compte sans connexion en cours : échec explicite.
    assert_eq!(
        code(create_folder(t.state(), account, "Factures".into(), None).await).0,
        ErrorCodeDto::FolderCreateFailed
    );
}

#[tokio::test]
async fn folders_carry_the_indent_and_label_decided_by_the_domain() {
    use norelly_domain::mailbox::{MailboxName, MailboxRole, RemoteMailbox};
    use norelly_domain::ports::MailStore;
    let t = test_app().await;
    let account = id32(t.account.get());
    let mailbox = |name: &str, role| RemoteMailbox {
        name: MailboxName::parse(name).unwrap_or_else(|e| panic!("{e}")),
        delimiter: Some('/'),
        role,
        selectable: true,
    };
    t.state()
        .mail
        .store
        .replace_mailboxes(
            t.account,
            &[
                mailbox("INBOX", MailboxRole::Inbox),
                mailbox("INBOX/Perso/Banque", MailboxRole::Normal),
                mailbox("[Gmail]", MailboxRole::Normal),
                mailbox("[Gmail]/Sent Mail", MailboxRole::Sent),
            ],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let folders = list_folders(t.state(), account).await.unwrap_or_else(fail);
    let shown: Vec<(&str, u32, u32, &str, &str)> = folders
        .iter()
        .map(|f| {
            (
                f.name.as_str(),
                f.depth,
                f.indent,
                f.leaf.as_str(),
                f.label.as_str(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("INBOX", 0, 0, "INBOX", "INBOX"),
            ("INBOX/Perso/Banque", 2, 1, "Banque", "Perso/Banque"),
            ("[Gmail]/Sent Mail", 1, 0, "Sent Mail", "Sent Mail"),
            ("[Gmail]", 0, 0, "[Gmail]", "[Gmail]"),
        ]
    );
}

#[tokio::test]
async fn folder_rename_and_delete_revalidate_their_inputs() {
    use crate::folders::{delete_folder, move_folder, rename_folder};
    use norelly_domain::mailbox::{MailboxName, MailboxRole, RemoteMailbox};
    use norelly_domain::ports::{AccountRepository, MailStore};

    let t = test_app().await;
    let account = id32(t.account.get());
    let mailbox = |name: &str, role| RemoteMailbox {
        name: MailboxName::parse(name).unwrap_or_else(|e| panic!("{e}")),
        delimiter: Some('/'),
        role,
        selectable: true,
    };
    let mine = t
        .state()
        .mail
        .store
        .replace_mailboxes(
            t.account,
            &[
                mailbox("INBOX", MailboxRole::Inbox),
                mailbox("Projets", MailboxRole::Normal),
            ],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let projets = mine
        .iter()
        .find(|m| m.mailbox.name.as_str() == "Projets")
        .map(|m| id32(m.id.get()))
        .unwrap_or_else(|| panic!("Projets"));
    let other = t
        .state()
        .accounts
        .insert(&norelly_test_support::contracts::sample_account(
            "bob@example.com",
            false,
        ))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id();
    let foreign = t
        .state()
        .mail
        .store
        .replace_mailboxes(other, &[mailbox("Projets", MailboxRole::Normal)])
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .first()
        .map(|m| id32(m.id.get()))
        .unwrap_or_else(|| panic!("dossier de bob"));

    for (account, mailbox, field) in [
        (0, projets, FieldDto::Account),
        (account, 0, FieldDto::Mailbox),
        // Inconnu, ou dossier d'un autre compte : refusé avant tout envoi.
        (account, 999_999, FieldDto::Mailbox),
        (account, foreign, FieldDto::Mailbox),
    ] {
        assert_eq!(
            code(rename_folder(t.state(), account, mailbox, "Chantiers".into()).await),
            (ErrorCodeDto::InvalidInput, Some(field)),
            "renommer {account}/{mailbox}"
        );
        assert_eq!(
            code(delete_folder(t.state(), account, mailbox).await),
            (ErrorCodeDto::InvalidInput, Some(field)),
            "supprimer {account}/{mailbox}"
        );
        assert_eq!(
            code(move_folder(t.state(), account, mailbox, None).await),
            (ErrorCodeDto::InvalidInput, Some(field)),
            "déplacer {account}/{mailbox}"
        );
    }
    // Destination nulle, inconnue ou d'un autre compte : refusée avant tout
    // envoi.
    for parent in [0, 999_999, foreign] {
        assert_eq!(
            code(move_folder(t.state(), account, projets, Some(parent)).await),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Mailbox)),
            "déplacer sous {parent}"
        );
    }
    // Nom démesuré : refusé sans passer par le serveur.
    assert_eq!(
        code(rename_folder(t.state(), account, projets, "x".repeat(10_000)).await).0,
        ErrorCodeDto::FolderNameTooLong
    );
    // Compte sans connexion en cours : échec explicite, propre à l'opération.
    assert_eq!(
        code(rename_folder(t.state(), account, projets, "Chantiers".into()).await).0,
        ErrorCodeDto::FolderRenameFailed
    );
    assert_eq!(
        code(delete_folder(t.state(), account, projets).await).0,
        ErrorCodeDto::FolderDeleteFailed
    );
    assert_eq!(
        code(move_folder(t.state(), account, projets, None).await).0,
        ErrorCodeDto::FolderMoveFailed
    );
}

fn fail<T>(e: IpcError) -> T {
    panic!("{e:?}")
}

fn email(address: &str) -> crate::ipc::ContactEmailDto {
    crate::ipc::ContactEmailDto {
        address: address.to_owned(),
        ..crate::ipc::ContactEmailDto::default()
    }
}

fn card(given: &str, family: &str, addresses: &[&str]) -> crate::ipc::ContactFieldsDto {
    crate::ipc::ContactFieldsDto {
        given_name: given.to_owned(),
        family_name: family.to_owned(),
        emails: addresses.iter().map(|a| email(a)).collect(),
        ..crate::ipc::ContactFieldsDto::default()
    }
}

#[tokio::test]
async fn contacts_are_created_listed_updated_and_deleted() {
    use crate::contacts::{
        create_contact, delete_contacts, get_contact, list_contacts, update_contact,
    };
    let t = test_app().await;
    let zoe = create_contact(t.state(), card(" Zoé ", "Martin", &["zoe@example.com"]))
        .await
        .unwrap_or_else(fail);
    assert_eq!(zoe.name, "Zoé Martin");
    assert_eq!(zoe.fields.given_name, "Zoé", "relue après validation");
    assert!(zoe.fields.emails[0].preferred, "seule adresse : préférée");
    let mut fields = card("Bob", "", &["bob@example.com", "b@work.example"]);
    fields.organization = "ACME".into();
    let bob = create_contact(t.state(), fields).await.unwrap_or_else(fail);

    // Liste triée par nom, paginée par curseur.
    let first = list_contacts(t.state(), String::new(), false, None, 1)
        .await
        .unwrap_or_else(fail);
    assert_eq!(first.items.len(), 1);
    assert_eq!(first.items[0].name, "Bob");
    assert_eq!(first.items[0].address, "bob@example.com");
    assert_eq!(first.items[0].organization.as_deref(), Some("ACME"));
    let rest = list_contacts(t.state(), String::new(), false, first.next, 10)
        .await
        .unwrap_or_else(fail);
    assert_eq!(
        rest.items.iter().map(|i| i.id).collect::<Vec<_>>(),
        vec![zoe.id]
    );
    assert!(rest.next.is_none());
    let found = list_contacts(t.state(), "WORK".into(), false, None, 10)
        .await
        .unwrap_or_else(fail);
    assert_eq!(
        found.items.iter().map(|i| i.id).collect::<Vec<_>>(),
        vec![bob.id]
    );

    // Modification : fiche relue, favoris filtrés.
    let mut edit = get_contact(t.state(), zoe.id)
        .await
        .unwrap_or_else(fail)
        .fields;
    edit.favorite = true;
    edit.display_name = "Zoé M.".into();
    let edited = update_contact(t.state(), zoe.id, edit)
        .await
        .unwrap_or_else(fail);
    assert_eq!(edited.name, "Zoé M.");
    let favorites = list_contacts(t.state(), String::new(), true, None, 10)
        .await
        .unwrap_or_else(fail);
    assert_eq!(
        favorites.items.iter().map(|i| i.id).collect::<Vec<_>>(),
        vec![zoe.id]
    );

    // Adresse déjà portée par un autre contact, à la casse près.
    let taken = create_contact(t.state(), card("Autre", "", &["ZOE@example.com"])).await;
    let e = taken.err().unwrap_or_else(|| panic!("refus attendu"));
    assert_eq!(
        (e.code, e.detail.as_deref()),
        (
            ErrorCodeDto::ContactDuplicateAddress,
            Some("ZOE@example.com")
        )
    );

    // Suppression (doublons d'identifiants comptés une fois).
    let deleted = delete_contacts(t.state(), vec![bob.id, bob.id, zoe.id])
        .await
        .unwrap_or_else(fail);
    assert_eq!(deleted, 2);
    assert_eq!(
        code(get_contact(t.state(), zoe.id).await),
        (ErrorCodeDto::ContactNotFound, None)
    );
    assert_eq!(
        code(update_contact(t.state(), zoe.id, card("Z", "", &["z@example.com"])).await),
        (ErrorCodeDto::ContactNotFound, None)
    );
}

#[tokio::test]
async fn contact_inputs_are_revalidated() {
    use crate::contacts::{create_contact, delete_contacts, get_contact, list_contacts};
    use crate::ipc::ContactCursorDto;
    let t = test_app().await;
    assert_eq!(
        code(create_contact(t.state(), card("Sans", "Adresse", &[])).await),
        (ErrorCodeDto::ContactNoAddress, None)
    );
    let bad = create_contact(t.state(), card("A", "", &["pas une adresse"])).await;
    let e = bad.err().unwrap_or_else(|| panic!("refus attendu"));
    assert_eq!(
        (e.code, e.field, e.detail.as_deref()),
        (
            ErrorCodeDto::ContactInvalid,
            Some(FieldDto::ContactEmail),
            Some("pas une adresse")
        )
    );
    let repeated = create_contact(
        t.state(),
        card("A", "", &["a@example.com", "A@example.com"]),
    )
    .await;
    let e = repeated.err().unwrap_or_else(|| panic!("refus attendu"));
    assert_eq!(
        (e.code, e.detail.as_deref()),
        (ErrorCodeDto::ContactRepeatedAddress, Some("A@example.com"))
    );
    let mut long = card("A", "", &["a@example.com"]);
    long.nickname = "x".repeat(10_000);
    assert_eq!(
        code(create_contact(t.state(), long).await),
        (ErrorCodeDto::ContactTooLong, Some(FieldDto::Nickname))
    );
    assert_eq!(
        code(get_contact(t.state(), 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Contact))
    );
    assert_eq!(
        code(delete_contacts(t.state(), vec![1, 0]).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Contact))
    );
    assert_eq!(
        code(delete_contacts(t.state(), (1..=1001).collect()).await),
        (ErrorCodeDto::ContactSelectionTooMany, None)
    );
    let cursor = ContactCursorDto {
        sort_key: "a".repeat(100_000),
        id: 1,
    };
    assert_eq!(
        code(list_contacts(t.state(), String::new(), false, Some(cursor), 10).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Cursor))
    );
    let cursor = ContactCursorDto {
        sort_key: "a".into(),
        id: 0,
    };
    assert_eq!(
        code(list_contacts(t.state(), String::new(), false, Some(cursor), 10).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Cursor))
    );
    // Aucune fiche n'a été écrite.
    let page = list_contacts(t.state(), String::new(), false, None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(page.items.is_empty());
}

/// Conversation restée ouverte : seuls les messages affichés non lus à
/// l'ouverture sont marqués ; un message d'une autre conversation est
/// ignoré.
#[tokio::test]
async fn opened_conversation_marks_only_the_shown_messages() {
    use crate::reading::conversation_messages;
    let t = test_app().await;
    let scope = ScopeDto::Unified {
        role: "inbox".into(),
    };
    let page = list_conversations(t.state(), scope.clone(), None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(page.items.len(), 2);
    assert!(page.items.iter().all(|c| c.unread == 1));
    let (opened, other) = (page.items[0].id, page.items[1].id);
    let shown = conversation_messages(t.state(), opened)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let (mine, known) = (shown[0].id, shown[0].newest_copy);
    let foreign = conversation_messages(t.state(), other)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))[0]
        .id;

    let result = mark_opened_seen(t.state(), opened, vec![mine, foreign], known.max(foreign))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(result.messages, 1);
    assert_eq!(result.ops.len(), 1);
    let after = list_conversations(t.state(), scope.clone(), None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let unread = |id| after.items.iter().find(|c| c.id == id).map(|c| c.unread);
    assert_eq!(unread(opened), Some(0));
    assert_eq!(unread(other), Some(1), "autre conversation intacte");

    // « Jamais » : Rust refuse le marquage automatique, rien ne change.
    let mut settings = crate::settings::get_settings(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    settings.mark_seen_delay_secs = None;
    crate::settings::save_settings(t.state(), settings)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let never = mark_opened_seen(t.state(), other, vec![foreign], known.max(foreign))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!((never.messages, never.ops.len()), (0, 0));
    let after = list_conversations(t.state(), scope, None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        after.items.iter().find(|c| c.id == other).map(|c| c.unread),
        Some(1),
        "« jamais » : reste non lue"
    );

    // Entrées refusées.
    assert_eq!(
        code(mark_opened_seen(t.state(), 0, vec![mine], known).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Conversation))
    );
    assert_eq!(
        code(mark_opened_seen(t.state(), opened, vec![0], known).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    assert_eq!(
        code(mark_opened_seen(t.state(), opened, vec![mine], 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    assert_eq!(
        code(mark_opened_seen(t.state(), opened, vec![mine; 1001], known).await).0,
        ErrorCodeDto::TooManyMessages
    );
}

/// Un message forgé qui reprend le `Message-ID` du message affiché et
/// arrive pendant le délai n'est ni marqué lu, ni affiché à la place de
/// l'original.
#[tokio::test]
async fn a_forged_copy_arrived_after_the_opening_stays_unread() {
    use crate::reading::conversation_messages;
    use norelly_domain::mailbox::MailboxId;
    use norelly_domain::ports::{MailStore, SyncBatch};
    let t = test_app().await;
    let scope = ScopeDto::Unified {
        role: "inbox".into(),
    };
    let opened = list_conversations(t.state(), scope.clone(), None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .items[0]
        .id;
    let shown = conversation_messages(t.state(), opened)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(shown.len(), 1);
    let (original, known) = (shown[0].id, shown[0].newest_copy);
    let inbox = MailboxId::new(i64::from(shown[0].mailbox)).unwrap_or_else(|| panic!("boîte"));

    // Message forgé, plus récent, avec le Message-ID de l'original
    // (`m2@example.com`, message le plus récent de la boîte factice).
    let mut forged = norelly_test_support::mail_contracts::sample_message(3, 3_000, false);
    forged.meta.headers.message_id = Some("m2@example.com".into());
    t.state()
        .mail
        .store
        .apply_sync(
            inbox,
            &SyncBatch {
                new: vec![forged],
                // État de la boîte factice conservé (UIDVALIDITY 7).
                state: norelly_domain::sync::MailboxSyncState {
                    uid_validity: norelly_domain::mailbox::UidValidity::new(7),
                    uid_next: norelly_domain::mailbox::Uid::new(4),
                    ..norelly_domain::sync::MailboxSyncState::default()
                },
                ..SyncBatch::default()
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    let result = mark_opened_seen(t.state(), opened, vec![original], known)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(result.messages, 1, "seul l'original est marqué lu");
    assert_eq!(result.ops.len(), 1);
    let after = list_conversations(t.state(), scope, None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let unread = after
        .items
        .iter()
        .find(|c| c.id == opened)
        .map(|c| c.unread);
    assert_eq!(unread, Some(1), "le message forgé reste non lu");
    let shown = conversation_messages(t.state(), opened)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    // L'original reste affiché, à lire tant que l'exemplaire forgé ne l'est
    // pas : la prochaine ouverture le marquera, cette fois en connaissance
    // de cause.
    assert_eq!(
        shown.iter().map(|m| (m.id, m.unread)).collect::<Vec<_>>(),
        [(original, true)],
        "l'original reste affiché"
    );
}

#[tokio::test]
async fn senders_in_the_book_are_named_from_their_card() {
    use crate::contacts::create_contact;
    use crate::ipc::SearchScopeDto;
    use crate::reading::conversation_messages;
    use crate::search::search_messages;
    let t = test_app().await;
    let account = id32(t.account.get());
    let emilie = create_contact(t.state(), card("Émilie", "Durand", &["E1@example.com"]))
        .await
        .unwrap_or_else(fail);
    let folders = list_folders(t.state(), account).await.unwrap_or_else(fail);
    let inbox = folders
        .iter()
        .find(|f| f.role == "inbox")
        .map(|f| f.id)
        .unwrap_or_else(|| panic!("INBOX"));
    let page = list_conversations(t.state(), ScopeDto::Mailbox { id: inbox }, None, 10)
        .await
        .unwrap_or_else(fail);
    let senders: Vec<(&str, &str, Option<u32>)> = page
        .items
        .iter()
        .flat_map(|c| &c.senders)
        .map(|s| (s.name.as_str(), s.address.as_str(), s.contact))
        .collect();
    assert_eq!(
        senders,
        [
            ("Expéditeur 2", "e2@example.com", None),
            ("Émilie Durand", "e1@example.com", Some(emilie.id)),
        ]
    );

    let known = page
        .items
        .iter()
        .find(|c| c.senders.iter().any(|s| s.contact.is_some()))
        .map(|c| c.id)
        .unwrap_or_else(|| panic!("conversation d'Émilie"));
    let messages = conversation_messages(t.state(), known)
        .await
        .unwrap_or_else(fail);
    let from = messages[0]
        .from
        .as_ref()
        .unwrap_or_else(|| panic!("expéditeur"));
    assert_eq!(
        (from.name.as_str(), from.contact),
        ("Émilie Durand", Some(emilie.id))
    );

    let found = search_messages(t.state(), "from:e1".into(), SearchScopeDto::All, 0, 0, 50)
        .await
        .unwrap_or_else(fail);
    let from = found.items[0]
        .from
        .as_ref()
        .unwrap_or_else(|| panic!("expéditeur"));
    assert_eq!(
        (from.name.as_str(), from.contact),
        ("Émilie Durand", Some(emilie.id))
    );
}

fn list_fields(name: &str, members: &[u32], bcc: bool) -> crate::ipc::ContactListFieldsDto {
    crate::ipc::ContactListFieldsDto {
        name: name.to_owned(),
        description: String::new(),
        members: members.to_vec(),
        bcc,
    }
}

#[tokio::test]
async fn contact_lists_are_managed_suggested_and_expanded() {
    use crate::contact_lists::{
        add_to_contact_list, create_contact_list, delete_contact_list, expand_contact_list,
        get_contact_list, list_contact_lists, suggest_contact_lists, update_contact_list,
    };
    use crate::contacts::{create_contact, delete_contacts};
    let t = test_app().await;
    let ana = create_contact(t.state(), card("Ana", "Lima", &["ana@example.com"]))
        .await
        .unwrap_or_else(fail);
    let bo = create_contact(t.state(), card("Bo", "", &["bo@example.net"]))
        .await
        .unwrap_or_else(fail);

    // Création revalidée (nom rogné), membres relus avec leur fiche.
    let club = create_contact_list(t.state(), list_fields(" Club ", &[bo.id, ana.id], true))
        .await
        .unwrap_or_else(fail);
    assert_eq!(club.fields.name, "Club");
    assert_eq!(club.fields.members, [bo.id, ana.id]);
    assert_eq!(
        club.members
            .iter()
            .map(|m| (m.name.as_str(), m.address.as_str()))
            .collect::<Vec<_>>(),
        [("Bo", "bo@example.net"), ("Ana Lima", "ana@example.com")]
    );
    assert_eq!(
        get_contact_list(t.state(), club.id)
            .await
            .unwrap_or_else(fail),
        club
    );

    // Refus : nom pris (casse ignorée), nom vide, membre inconnu,
    // identifiants invalides.
    let refused = create_contact_list(t.state(), list_fields("CLUB", &[], false)).await;
    let Err(e) = refused else {
        panic!("nom en double accepté");
    };
    assert_eq!(
        (e.code, e.detail.as_deref()),
        (ErrorCodeDto::ContactListDuplicateName, Some("CLUB"))
    );
    assert_eq!(
        code(create_contact_list(t.state(), list_fields("  ", &[], false)).await),
        (ErrorCodeDto::ContactListNoName, Some(FieldDto::ListName))
    );
    assert_eq!(
        code(create_contact_list(t.state(), list_fields("X", &[999], false)).await),
        (ErrorCodeDto::ContactNotFound, None)
    );
    assert_eq!(
        code(create_contact_list(t.state(), list_fields("X", &[0], false)).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Contact))
    );
    assert_eq!(
        code(get_contact_list(t.state(), 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::ContactList))
    );
    assert_eq!(
        code(get_contact_list(t.state(), 777).await),
        (ErrorCodeDto::ContactListNotFound, None)
    );
    assert_eq!(
        code(add_to_contact_list(t.state(), club.id, vec![0]).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Contact))
    );
    assert_eq!(
        code(add_to_contact_list(t.state(), club.id, (1..=1001).collect()).await),
        (ErrorCodeDto::ContactSelectionTooMany, None)
    );

    // Liste, suggestions (listes vides écartées), expansion en Cci.
    let empty = create_contact_list(t.state(), list_fields("Clubbers", &[], false))
        .await
        .unwrap_or_else(fail);
    let page = list_contact_lists(t.state(), "club".into(), None, 10)
        .await
        .unwrap_or_else(fail);
    assert_eq!(
        page.items
            .iter()
            .map(|i| (i.name.as_str(), i.members))
            .collect::<Vec<_>>(),
        [("Club", 2), ("Clubbers", 0)]
    );
    let found = suggest_contact_lists(t.state(), "CLU".into())
        .await
        .unwrap_or_else(fail);
    assert_eq!(found.iter().map(|l| l.id).collect::<Vec<_>>(), [club.id]);
    let expanded = expand_contact_list(t.state(), club.id, crate::ipc::RecipientFieldDto::To)
        .await
        .unwrap_or_else(fail);
    assert_eq!(
        expanded.field,
        crate::ipc::RecipientFieldDto::Bcc,
        "liste en Cci"
    );
    assert_eq!(
        expanded.recipients,
        [
            RecipientDto {
                name: "Bo".into(),
                address: "bo@example.net".into()
            },
            RecipientDto {
                name: "Ana Lima".into(),
                address: "ana@example.com".into()
            }
        ]
    );
    assert_eq!(
        code(expand_contact_list(t.state(), empty.id, crate::ipc::RecipientFieldDto::Cc).await),
        (ErrorCodeDto::ContactListEmpty, None)
    );

    // Ajout depuis une fiche, modification, contact supprimé retiré.
    let added = add_to_contact_list(t.state(), empty.id, vec![ana.id, ana.id])
        .await
        .unwrap_or_else(fail);
    assert_eq!(added.fields.members, [ana.id]);
    let renamed = update_contact_list(
        t.state(),
        club.id,
        list_fields("Club lecture", &[ana.id], false),
    )
    .await
    .unwrap_or_else(fail);
    assert_eq!(renamed.fields.name, "Club lecture");
    delete_contacts(t.state(), vec![ana.id])
        .await
        .unwrap_or_else(fail);
    let after = get_contact_list(t.state(), club.id)
        .await
        .unwrap_or_else(fail);
    assert!(after.members.is_empty());

    // Suppression : la liste disparaît, ses contacts restent.
    assert!(
        delete_contact_list(t.state(), club.id)
            .await
            .unwrap_or_else(fail)
    );
    assert!(
        !delete_contact_list(t.state(), club.id)
            .await
            .unwrap_or_else(fail)
    );
    assert!(crate::contacts::get_contact(t.state(), bo.id).await.is_ok());
}

#[tokio::test]
async fn duplicates_are_found_and_merged_with_their_lists() {
    use crate::contact_duplicates::{
        find_contact_duplicates, merge_contacts, preview_contact_merge,
    };
    use crate::contact_lists::{create_contact_list, get_contact_list};
    use crate::contacts::{create_contact, get_contact};
    use crate::ipc::{ContactListFieldsDto, DuplicateReasonDto};
    let t = test_app().await;
    let first = create_contact(t.state(), card("Alice", "Martin", &["a1@example.com"]))
        .await
        .unwrap_or_else(fail);
    let mut fields = card("martin", "alice", &["a2@example.com"]);
    fields.notes = "Rencontrée à Lyon".into();
    let second = create_contact(t.state(), fields).await.unwrap_or_else(fail);
    create_contact(t.state(), card("Bob", "", &["bob@example.com"]))
        .await
        .unwrap_or_else(fail);
    let list = create_contact_list(
        t.state(),
        ContactListFieldsDto {
            name: "Club".into(),
            members: vec![second.id],
            ..ContactListFieldsDto::default()
        },
    )
    .await
    .unwrap_or_else(fail);

    let groups = find_contact_duplicates(t.state())
        .await
        .unwrap_or_else(fail);
    assert_eq!(groups.len(), 1);
    // La plus complète d'abord (notes).
    let ids: Vec<u32> = groups[0].contacts.iter().map(|c| c.id).collect();
    assert_eq!(ids, [second.id, first.id]);
    assert_eq!(groups[0].reasons, [DuplicateReasonDto::SameName]);
    assert!(!groups[0].truncated);
    // Seuls les champs affichés : nom, adresses (préférée signalée),
    // téléphones, organisation.
    let shown = &groups[0].contacts[1];
    assert_eq!(shown.name, "Alice Martin");
    assert_eq!(shown.emails[0].address, "a1@example.com");
    assert!(shown.emails[0].preferred);

    // Aperçu : nom et adresse préférée que garderait la fiche, sans rien
    // écrire.
    let preview = preview_contact_merge(t.state(), first.id, vec![second.id])
        .await
        .unwrap_or_else(fail);
    assert_eq!(
        (preview.name.as_str(), preview.preferred_address.as_str()),
        ("Alice Martin", "a1@example.com")
    );
    assert_eq!(
        find_contact_duplicates(t.state())
            .await
            .unwrap_or_else(fail)
            .len(),
        1
    );

    // Fusion recalculée en Rust ; la fiche absorbée disparaît et sa place
    // dans la liste revient à la fiche gardée.
    let kept = merge_contacts(t.state(), first.id, vec![second.id])
        .await
        .unwrap_or_else(fail);
    assert_eq!(kept.id, first.id);
    let addresses: Vec<&str> = kept
        .fields
        .emails
        .iter()
        .map(|e| e.address.as_str())
        .collect();
    assert_eq!(addresses, ["a1@example.com", "a2@example.com"]);
    assert_eq!(kept.fields.notes, "Rencontrée à Lyon");
    assert_eq!(
        code(get_contact(t.state(), second.id).await),
        (ErrorCodeDto::ContactNotFound, None)
    );
    let members = get_contact_list(t.state(), list.id)
        .await
        .unwrap_or_else(fail)
        .fields
        .members;
    assert_eq!(members, [first.id]);
    assert!(
        find_contact_duplicates(t.state())
            .await
            .unwrap_or_else(fail)
            .is_empty()
    );
}

#[tokio::test]
async fn merge_requests_are_revalidated() {
    use crate::contact_duplicates::merge_contacts;
    use crate::contacts::create_contact;
    let t = test_app().await;
    let alice = create_contact(t.state(), card("Alice", "", &["a@example.com"]))
        .await
        .unwrap_or_else(fail);
    let invalid = (ErrorCodeDto::InvalidInput, Some(FieldDto::Contact));
    assert_eq!(
        code(merge_contacts(t.state(), 0, vec![alice.id]).await),
        invalid
    );
    assert_eq!(
        code(merge_contacts(t.state(), alice.id, vec![]).await),
        invalid
    );
    assert_eq!(
        code(merge_contacts(t.state(), alice.id, vec![alice.id]).await),
        invalid
    );
    assert_eq!(
        code(merge_contacts(t.state(), alice.id, (100..140).collect()).await),
        invalid
    );
    assert_eq!(
        code(merge_contacts(t.state(), alice.id, vec![999]).await),
        (ErrorCodeDto::ContactNotFound, None)
    );
}

#[tokio::test]
async fn labels_are_created_set_shown_searched_renamed_and_deleted() {
    use crate::ipc::{LabelNameDto, SearchScopeDto};
    use crate::labels::{
        create_label, delete_label, label_menu, list_labels, rename_label, set_label_color,
    };
    use crate::reading::conversation_messages;
    use crate::search::search_messages;
    let t = test_app().await;
    let account = id32(t.account.get());
    let folders = list_folders(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let inbox = folders
        .iter()
        .find(|f| f.role == "inbox")
        .map(|f| f.id)
        .unwrap_or_else(|| panic!("INBOX"));
    let scope = ScopeDto::Mailbox { id: inbox };
    let page = list_conversations(t.state(), scope.clone(), None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let first = page.items[0].id;

    // --- Création, revalidée par le domaine ---
    let label = create_label(
        t.state(),
        account,
        " À faire ".into(),
        Some("#1565C0".into()),
        false,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(label.keyword, "&AMAAIA-faire");
    assert!(matches!(&label.name, LabelNameDto::Named { name } if name == "À faire"));
    let colors = label
        .color
        .as_ref()
        .map(|c| (c.background.as_str(), c.text.as_str()));
    assert_eq!(colors, Some(("#1565c0", "#ffffff")));
    assert_eq!(
        code(create_label(t.state(), account, "   ".into(), None, false).await),
        (ErrorCodeDto::LabelNameInvalid, Some(FieldDto::LabelName))
    );
    assert_eq!(
        code(create_label(t.state(), account, "x".repeat(41), None, false).await),
        (ErrorCodeDto::LabelNameTooLong, Some(FieldDto::LabelName))
    );
    assert_eq!(
        code(
            create_label(
                t.state(),
                account,
                "Client".into(),
                Some("red".into()),
                false
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::LabelColor))
    );
    assert_eq!(
        code(create_label(t.state(), account, "à faire".into(), None, false).await).0,
        ErrorCodeDto::LabelExists
    );
    assert_eq!(
        code(create_label(t.state(), 0, "Client".into(), None, false).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
    assert_eq!(
        code(create_label(t.state(), account, "Junk".into(), None, false).await),
        (ErrorCodeDto::LabelNameReserved, Some(FieldDto::LabelName))
    );
    // Depuis le menu « Étiqueter… » : l'étiquette du même nom est reprise.
    let reused = create_label(t.state(), account, "à faire".into(), None, true)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(reused.keyword, label.keyword);

    // --- Menu « Étiqueter… », pose ---
    let menu = label_menu(t.state(), vec![first], scope.clone())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(menu.available && menu.can_create);
    assert_eq!(menu.accounts, [account]);
    assert_eq!(
        menu.choices
            .iter()
            .map(|c| (c.label.keyword.as_str(), c.checked, c.allowed))
            .collect::<Vec<_>>(),
        [("&AMAAIA-faire", false, true)]
    );
    perform_action(
        t.state(),
        vec![first],
        scope.clone(),
        ActionDto::SetLabel {
            keyword: label.keyword.clone(),
            value: true,
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(
            perform_action(
                t.state(),
                vec![first],
                scope.clone(),
                ActionDto::SetLabel {
                    keyword: "a b".into(),
                    value: true,
                },
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Label))
    );
    assert_eq!(
        code(
            perform_action(
                t.state(),
                vec![first],
                scope.clone(),
                ActionDto::SetLabel {
                    keyword: "$Junk".into(),
                    value: true,
                },
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Label)),
        "mot-clé de protocole"
    );
    let menu = label_menu(t.state(), vec![first], scope.clone())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(menu.choices.iter().all(|c| c.checked), "cochée");

    // --- Affichage : ligne, volet de lecture, recherche ---
    let row = |page: crate::ipc::ConversationPageDto| {
        page.items
            .into_iter()
            .find(|c| c.id == first)
            .map(|c| c.labels)
            .unwrap_or_default()
    };
    let listed = list_conversations(t.state(), scope.clone(), None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(row(listed), ["&AMAAIA-faire"]);
    let messages = conversation_messages(t.state(), first)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        messages
            .iter()
            .any(|m| m.labels == ["&AMAAIA-faire".to_owned()])
    );
    let found = search_messages(
        t.state(),
        "étiquette:\"à faire\"".into(),
        SearchScopeDto::All,
        0,
        0,
        50,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(found.items.len(), 1);
    assert_eq!(found.items[0].labels, ["&AMAAIA-faire"]);

    // --- Couleur, renommage ---
    set_label_color(t.state(), account, label.keyword.clone(), None)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(set_label_color(t.state(), account, "a b".into(), None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Label))
    );
    let renamed = rename_label(t.state(), account, label.keyword.clone(), "Urgent".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(renamed.keyword, "Urgent");
    let keywords: Vec<String> = list_labels(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .into_iter()
        .map(|l| l.keyword)
        .collect();
    assert_eq!(keywords, ["Urgent"]);
    let listed = list_conversations(t.state(), scope.clone(), None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(row(listed), ["Urgent"], "renommée tout de suite");

    // --- Suppression de la liste seulement : plus affichée ---
    delete_label(t.state(), account, "Urgent".into(), false)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let listed = list_conversations(t.state(), scope.clone(), None, 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(row(listed).is_empty());
    assert_eq!(
        code(delete_label(t.state(), account, "Absent".into(), false).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Label))
    );

    // --- Serveur qui refuse les étiquettes : action désactivée ---
    assert!(folders.iter().all(|f| !f.labels_refused));
    {
        use norelly_domain::labels::KeywordPermission;
        use norelly_domain::ports::LabelStore;
        let name =
            norelly_domain::mailbox::MailboxName::parse("INBOX").unwrap_or_else(|e| panic!("{e}"));
        t.state()
            .mail
            .store
            .set_keyword_permission(
                t.account,
                &name,
                &KeywordPermission::from_tokens(["\\Seen"]),
            )
            .await
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let refused = list_folders(t.state(), account)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(refused.iter().any(|f| f.id == inbox && f.labels_refused));
    let menu = label_menu(t.state(), vec![first], scope.clone())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!menu.available && !menu.can_create);
    assert_eq!(
        code(
            perform_action(
                t.state(),
                vec![first],
                scope,
                ActionDto::SetLabel {
                    keyword: "Client".into(),
                    value: true,
                },
            )
            .await
        )
        .0,
        ErrorCodeDto::LabelRefused
    );
}

#[tokio::test]
async fn startup_waits_for_a_server_change_and_starts_the_saved_servers() {
    use norelly_domain::ports::AccountRepository;
    let t = test_app().await;
    let state = t.state();
    let state = state.inner();
    let account = state
        .accounts
        .get(t.account)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| panic!("compte"));
    let moved = norelly_test_support::contracts::sample_account("alice@example.net", false);
    let changed = account
        .with_servers(
            moved.imap().clone(),
            moved.smtp().clone(),
            &norelly_domain::security::PlaintextPolicy::deny_all(),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    // Changement de serveurs en cours (verrou du compte tenu) quand le
    // démarrage de l'application arrive à ce compte.
    let held = state.account_locks.lock(t.account).await;
    let started = std::sync::Mutex::new(Vec::new());
    let starting = crate::state::start_each_account(state, |account| {
        started
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(account);
        async { Ok(()) }
    });
    let changing = async {
        tokio::task::yield_now().await;
        let saved = state.accounts.update_servers(&changed).await;
        drop(held);
        saved
    };
    let ((), saved) = tokio::join!(starting, changing);
    assert_eq!(saved.ok(), Some(true));
    // Démarré une fois, sur les serveurs enregistrés après le changement.
    assert_eq!(
        started
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        [changed]
    );
}

#[tokio::test]
async fn startup_skips_an_account_removed_meanwhile() {
    use norelly_domain::ports::AccountRepository;
    let t = test_app().await;
    let state = t.state();
    let state = state.inner();
    let held = state.account_locks.lock(t.account).await;
    let started = std::sync::Mutex::new(Vec::new());
    let starting = crate::state::start_each_account(state, |account| {
        started
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(account.id());
        async { Ok(()) }
    });
    let removing = async {
        tokio::task::yield_now().await;
        let removed = state.accounts.delete(t.account).await;
        drop(held);
        removed
    };
    let ((), removed) = tokio::join!(starting, removing);
    assert_eq!(removed.ok(), Some(true));
    assert!(
        started
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    );
}
