use std::time::Duration;

use norelly_domain::credentials::{Credentials, Secret, Username};
use norelly_domain::endpoint::{Host, Security, ServerEndpoint};
use norelly_domain::mailbox::{Flags, FolderChangeError, MailboxId};
use norelly_domain::ports::{FolderTreeQuery, LabelStore, MailStore, MessageId};
use norelly_domain::security::PlaintextPolicy;
use norelly_test_support::fake_imap::FakeImap;
use norelly_test_support::fakes::FakeMailServers;
use norelly_test_support::mail_contracts::{InMemoryBlobStore, InMemoryMailStore};

use super::*;

fn account() -> AccountId {
    AccountId::new(1).unwrap_or_else(|_| panic!("id"))
}

fn request() -> ConnectRequest {
    ConnectRequest {
        endpoint: ServerEndpoint::new(
            Host::parse("imap.example.com").unwrap_or_else(|_| panic!("hôte")),
            993,
            Security::Tls,
        )
        .unwrap_or_else(|_| panic!("serveur")),
        credentials: Credentials::new(
            Username::parse("alice").unwrap_or_else(|_| panic!("utilisateur")),
            Secret::new("secret".into()),
        )
        .unwrap_or_else(|_| panic!("identifiants")),
        certificate_exceptions: vec![],
        plaintext: PlaintextPolicy::deny_all(),
    }
}

fn config() -> ActorConfig {
    ActorConfig {
        idle_renewal: Duration::from_millis(200),
        full_sync_every: Duration::from_secs(3600),
        backoff: Backoff::new(20, 200),
        policy: FetchPolicy::default(),
        invitations: None,
    }
}

struct Running {
    imap: FakeImap,
    store: Arc<InMemoryMailStore>,
    handle: AccountHandle,
    events: broadcast::Receiver<SyncEvent>,
}

fn start(imap: &FakeImap) -> Running {
    let store = Arc::new(InMemoryMailStore::default());
    let handle = spawn(
        account(),
        request(),
        Arc::new(FakeMailServers::with_imap(imap.clone())),
        Arc::clone(&store),
        Arc::new(InMemoryBlobStore::default()),
        Arc::new(norelly_render::search_text::MimeTextExtractor),
        config(),
    );
    let events = handle.subscribe();
    Running {
        imap: imap.clone(),
        store,
        handle,
        events,
    }
}

/// Attend un événement satisfaisant `pred`, au plus `within`.
async fn wait_for(
    events: &mut broadcast::Receiver<SyncEvent>,
    within: Duration,
    pred: impl Fn(&SyncEvent) -> bool,
) -> SyncEvent {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        match tokio::time::timeout_at(deadline, events.recv()).await {
            Ok(Ok(e)) if pred(&e) => return e,
            Ok(Ok(_) | Err(broadcast::error::RecvError::Lagged(_))) => {}
            Ok(Err(e)) => panic!("canal fermé : {e}"),
            Err(_) => panic!("aucun événement attendu dans {within:?}"),
        }
    }
}

fn online(e: &SyncEvent) -> bool {
    matches!(e, SyncEvent::Online { .. })
}

fn offline(e: &SyncEvent) -> bool {
    matches!(e, SyncEvent::Offline { .. })
}

fn folder_changed(e: &SyncEvent) -> bool {
    matches!(e, SyncEvent::FolderChanged { .. })
}

async fn inbox_count(r: &Running) -> usize {
    let tree = r
        .store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let Some(inbox) = tree.iter().find(|n| n.name.is_inbox()) else {
        return 0;
    };
    r.store
        .local_mailbox(inbox.id)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .messages
        .len()
}

async fn wait_inbox(r: &Running, expected: usize, within: Duration) {
    let deadline = tokio::time::Instant::now() + within;
    while inbox_count(r).await != expected {
        assert!(
            tokio::time::Instant::now() < deadline,
            "boîte de réception : {} messages au lieu de {expected}",
            inbox_count(r).await
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

const WAIT: Duration = Duration::from_secs(5);

#[tokio::test]
async fn initial_sync_then_idle_brings_new_messages() {
    let imap = FakeImap::new();
    imap.append("INBOX", b"Subject: un\r\n\r\nx", Flags::default(), 1);
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    wait_inbox(&r, 1, WAIT).await;

    // Message ajouté côté serveur : reçu par IDLE en moins de 5 s.
    let started = tokio::time::Instant::now();
    r.imap
        .append("INBOX", b"Subject: deux\r\n\r\ny", Flags::default(), 2);
    wait_for(&mut r.events, WAIT, folder_changed).await;
    wait_inbox(&r, 2, WAIT).await;
    assert!(started.elapsed() < WAIT);
    r.handle.shutdown().await;
}

#[tokio::test]
async fn idle_is_renewed_without_spurious_changes() {
    let imap = FakeImap::new();
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    // Laisse passer la synchronisation de rattrapage de la connexion IDLE.
    tokio::time::sleep(Duration::from_millis(100)).await;
    while r.events.try_recv().is_ok() {}
    // Plusieurs renouvellements (200 ms) sans changement : aucun
    // événement de dossier ni de coupure.
    tokio::time::sleep(Duration::from_millis(900)).await;
    while let Ok(e) = r.events.try_recv() {
        assert!(!folder_changed(&e) && !offline(&e), "{e:?}");
    }
    r.imap
        .append("INBOX", b"Subject: x\r\n\r\n", Flags::default(), 1);
    wait_inbox(&r, 1, WAIT).await;
    r.handle.shutdown().await;
}

#[tokio::test]
async fn reconnects_with_backoff_and_converges() {
    let imap = FakeImap::new();
    imap.set_offline(true);
    let mut r = start(&imap);
    // Hors ligne : tentatives espacées, plafonnées.
    let event = wait_for(&mut r.events, WAIT, offline).await;
    let SyncEvent::Offline { retry_in_ms, .. } = event else {
        panic!("{event:?}");
    };
    assert!(retry_in_ms.is_some_and(|delay| delay <= 200));
    // Changements pendant la panne, puis retour du serveur.
    r.imap
        .append("INBOX", b"Subject: a\r\n\r\n", Flags::default(), 1);
    r.imap.set_offline(false);
    wait_for(&mut r.events, WAIT, online).await;
    wait_inbox(&r, 1, WAIT).await;

    // Coupure des sessions ouvertes pendant le fonctionnement.
    r.imap.set_offline(true);
    wait_for(&mut r.events, WAIT, offline).await;
    r.imap
        .append("INBOX", b"Subject: b\r\n\r\n", Flags::default(), 2);
    r.imap.set_offline(false);
    wait_inbox(&r, 2, WAIT).await;
    r.handle.shutdown().await;
}

/// Identifiants refusés, ou coupure pendant leur vérification : la
/// reconnexion attend longtemps, sans renvoyer les identifiants toutes les
/// quelques secondes (blocage du compte après quelques échecs).
#[tokio::test]
async fn credentials_failure_waits_long_before_reconnecting() {
    use norelly_domain::auth::AuthError;
    use norelly_domain::sync::CREDENTIALS_RETRY_MS;
    for error in [
        ConnectionError::Authentication(AuthError::Interrupted),
        ConnectionError::Authentication(AuthError::Rejected {
            message: "x".into(),
        }),
    ] {
        let imap = FakeImap::new();
        imap.set_connect_error(Some(error.clone()));
        let mut r = start(&imap);
        let event = wait_for(&mut r.events, WAIT, offline).await;
        let SyncEvent::Offline { retry_in_ms, .. } = event else {
            panic!("{event:?}");
        };
        assert_eq!(retry_in_ms, Some(CREDENTIALS_RETRY_MS), "{error:?}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        let attempts = r.imap.connect_attempts();
        assert!(attempts <= 2, "{attempts} essais");
        r.handle.shutdown().await;
    }
}

#[tokio::test]
async fn provider_missing_from_this_version_stops_the_actor_without_retrying() {
    use norelly_domain::auth::AuthError;
    let imap = FakeImap::new();
    let refused = ConnectionError::Authentication(AuthError::ProviderNotConfigured);
    imap.set_connect_error(Some(refused.clone()));
    let mut r = start(&imap);
    let event = wait_for(&mut r.events, WAIT, offline).await;
    let SyncEvent::Offline {
        failure,
        retry_in_ms,
        ..
    } = event
    else {
        panic!("{event:?}");
    };
    assert_eq!(failure, SyncFailure::Connection(refused.clone()));
    assert_eq!(retry_in_ms, None, "aucun nouvel essai annoncé");
    // Un seul essai par connexion de l'acteur (commandes et surveillance),
    // puis plus rien : l'attente plafonnée à 200 ms en aurait fait d'autres.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let attempts = r.imap.connect_attempts();
    assert!(attempts <= 2, "{attempts} essais");
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(r.imap.connect_attempts(), attempts, "aucun nouvel essai");
    // Une demande adressée à l'acteur arrêté rend la cause, pas une coupure.
    let fetched = r
        .handle
        .fetch_body(
            MailboxName::inbox(),
            Uid::new(1).unwrap_or_else(|| panic!("uid")),
            BodyFetch::Full,
        )
        .await;
    assert_eq!(fetched.map(|_| ()), Err(refused));
    r.handle.shutdown().await;
}

/// Événements jusqu'à la fin du tour complet (progression `done == total`).
async fn until_synced(r: &mut Running) -> Vec<SyncEvent> {
    let mut seen = Vec::new();
    loop {
        let event = wait_for(&mut r.events, WAIT, |_| true).await;
        let end = matches!(event, SyncEvent::SyncProgress { done, total, .. } if done == total);
        seen.push(event);
        if end {
            return seen;
        }
    }
}

fn refresh(e: &SyncEvent) -> bool {
    matches!(
        e,
        SyncEvent::FoldersChanged { .. } | SyncEvent::FolderChanged { .. }
    )
}

#[tokio::test]
async fn first_sync_reports_progress_and_shows_folders_and_messages_before_the_end() {
    let imap = FakeImap::new();
    imap.create_mailbox("Archives", &[]);
    imap.append("INBOX", b"Subject: a\r\n\r\n", Flags::default(), 1);
    imap.append("Archives", b"Subject: b\r\n\r\n", Flags::default(), 2);
    let mut r = start(&imap);
    let seen = until_synced(&mut r).await;
    let position = |pred: &dyn Fn(&SyncEvent) -> bool| seen.iter().position(pred);
    let started = position(&|e| matches!(e, SyncEvent::SyncProgress { done: 0, .. }));
    let Some(started) = started else {
        panic!("progression non annoncée : {seen:?}");
    };
    assert!(
        seen[..started]
            .iter()
            .any(|e| matches!(e, SyncEvent::FoldersChanged { .. })),
        "dossiers affichés dès le début : {seen:?}"
    );
    let last = seen.len() - 1;
    let ends_of_mailboxes = position(&|e| matches!(e, SyncEvent::FolderChanged { .. }));
    assert!(
        seen[started + 1..last].iter().any(refresh),
        "messages affichés avant la fin : {seen:?}"
    );
    // La fin n'est annoncée qu'après la mise à jour finale des dossiers.
    assert!(
        ends_of_mailboxes.is_some_and(|c| c < last),
        "fin annoncée en dernier : {seen:?}"
    );
    assert_eq!(
        seen.last().map(|e| matches!(
            e,
            SyncEvent::SyncProgress {
                done: 2,
                total: 2,
                ..
            }
        )),
        Some(true)
    );
    // Rien ne suit la fin annoncée : l'écran est déjà à jour.
    let after = tokio::time::timeout(Duration::from_millis(300), async {
        loop {
            match r.events.recv().await {
                Ok(e) if refresh(&e) => return e,
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(e) => panic!("canal fermé : {e}"),
            }
        }
    })
    .await;
    assert!(
        after.is_err(),
        "mise à jour après la fin annoncée : {after:?}"
    );
    r.handle.shutdown().await;
}

// Horloge en pause : tout le tour se passe dans le même instant.
#[tokio::test(start_paused = true)]
async fn refreshes_during_the_sync_are_grouped() {
    let imap = FakeImap::new();
    // Trois lots d'en-têtes (500 par lot) dans la même boîte.
    for n in 1..=1_200_i64 {
        imap.append(
            "INBOX",
            format!("Subject: m{n}\r\n\r\n").as_bytes(),
            Flags::default(),
            n,
        );
    }
    let mut r = start(&imap);
    let seen = until_synced(&mut r).await;
    let started = seen
        .iter()
        .position(|e| matches!(e, SyncEvent::SyncProgress { done: 0, .. }))
        .unwrap_or_else(|| panic!("progression non annoncée : {seen:?}"));
    // Avant la rafale de fin (une mise à jour par boîte modifiée) : un seul
    // signal dans le même instant, pas un par lot.
    let during = seen[started..]
        .iter()
        .take_while(|e| !matches!(e, SyncEvent::FolderChanged { .. }))
        .filter(|e| refresh(e))
        .count();
    // Le premier lot, puis les lots regroupés signalés en fin de tour.
    assert_eq!(during, 2, "signaux pendant le tour : {seen:?}");
    r.handle.shutdown().await;
}

#[tokio::test]
async fn sync_now_and_shutdown() {
    let imap = FakeImap::new();
    imap.create_mailbox("Archives", &[]);
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    // Pas d'IDLE sur Archives : la synchronisation est demandée.
    r.imap
        .append("Archives", b"Subject: a\r\n\r\n", Flags::default(), 1);
    r.handle.sync_now();
    wait_for(&mut r.events, WAIT, folder_changed).await;
    // L'arrêt se termine rapidement, même en plein IDLE.
    tokio::time::timeout(Duration::from_secs(2), r.handle.shutdown())
        .await
        .unwrap_or_else(|_| panic!("arrêt trop long"));
}

#[tokio::test]
async fn shutdown_interrupts_a_long_sync() {
    let imap = FakeImap::new();
    for n in 0..300 {
        imap.append("INBOX", b"Subject: x\r\n\r\n", Flags::default(), n);
    }
    // 300 corps à 20 ms l'un : la première synchronisation dure ~6 s.
    imap.set_delay(Duration::from_millis(20));
    let r = start(&imap);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let started = tokio::time::Instant::now();
    r.handle.shutdown().await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "arrêt en {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn bodies_are_fetched_on_demand() {
    let imap = FakeImap::new();
    let raw = b"Subject: pj\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\n\
Content-Type: text/plain\r\n\r\ntexte\r\n--b\r\nContent-Type: application/pdf\r\n\r\nPDF\r\n--b--\r\n";
    let uid = imap
        .append("INBOX", raw, Flags::default(), 1)
        .unwrap_or_else(|| panic!("uid"));
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    let two =
        norelly_domain::fetch_policy::PartPath::parse("2").unwrap_or_else(|| panic!("chemin"));
    let fetched = tokio::time::timeout(
        WAIT,
        r.handle.fetch_body(
            MailboxName::inbox(),
            uid,
            BodyFetch::Partial {
                parts: vec![two.clone()],
                deferred: vec![],
            },
        ),
    )
    .await
    .unwrap_or_else(|_| panic!("délai"));
    let Ok(Some(FetchedBody::Partial { parts, .. })) = fetched else {
        panic!("partie attendue : {fetched:?}");
    };
    let entity = parts
        .into_iter()
        .find(|(p, _)| *p == two)
        .map(|(_, b)| b)
        .unwrap_or_default();
    assert!(entity.starts_with(b"Content-Type: application/pdf"));
    assert!(entity.ends_with(b"PDF"));
    // Message disparu : None.
    let gone = r
        .handle
        .fetch_body(
            MailboxName::inbox(),
            Uid::new(999).unwrap_or_else(|| panic!("uid")),
            BodyFetch::Full,
        )
        .await;
    assert_eq!(gone, Ok(None));
    r.handle.shutdown().await;
}

/// Attend que `cond` soit vrai, au plus `within`.
async fn eventually(within: Duration, what: &str, cond: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + within;
    while !cond() {
        assert!(tokio::time::Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn offline_actions_are_replayed_on_reconnection() {
    use crate::actions::PerformAction;
    use norelly_domain::actions::MessageAction;
    use norelly_domain::ports::{MessageListQuery, PendingOpStore};

    let imap = FakeImap::new();
    imap.create_mailbox("Corbeille", &["\\Trash"]);
    imap.append("INBOX", b"Subject: a\r\n\r\nx", Flags::default(), 1);
    imap.append("INBOX", b"Subject: b\r\n\r\ny", Flags::default(), 2);
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    wait_inbox(&r, 2, WAIT).await;

    // Hors ligne : action appliquée localement, enfilée.
    r.imap.set_offline(true);
    wait_for(&mut r.events, WAIT, offline).await;
    let tree = r
        .store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let inbox = tree
        .iter()
        .find(|n| n.name.is_inbox())
        .map(|n| n.id)
        .unwrap_or_else(|| panic!("INBOX"));
    let page = r
        .store
        .page(inbox, None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let ids: Vec<_> = page.items.iter().map(|i| i.id).collect();
    // Fenêtre d'annulation déjà écoulée : l'opération est due.
    let report = PerformAction { store: &*r.store }
        .execute(&ids, MessageAction::Delete, super::unix_now() - 60)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(report.recorded.len(), 2);
    r.handle.replay_soon();
    assert_eq!(r.imap.flags_of("INBOX").len(), 2, "rien n'est parti");

    // Retour du serveur : rejoué à la reconnexion.
    r.imap.set_offline(false);
    let imap = r.imap.clone();
    eventually(WAIT, "messages déplacés vers la Corbeille", || {
        imap.flags_of("INBOX").is_empty() && imap.flags_of("Corbeille").len() == 2
    })
    .await;
    let deadline = tokio::time::Instant::now() + WAIT;
    while !r
        .store
        .pending(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .is_empty()
    {
        assert!(tokio::time::Instant::now() < deadline, "file vidée");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    r.handle.shutdown().await;
}

#[tokio::test]
async fn actions_wait_for_the_undo_window_then_replay_without_request() {
    use crate::actions::PerformAction;
    use norelly_domain::actions::MessageAction;
    use norelly_domain::ports::MessageListQuery;

    let imap = FakeImap::new();
    imap.append("INBOX", b"Subject: a\r\n\r\nx", Flags::default(), 1);
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    wait_inbox(&r, 1, WAIT).await;
    let tree = r
        .store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let inbox = tree
        .iter()
        .find(|n| n.name.is_inbox())
        .map(|n| n.id)
        .unwrap_or_else(|| panic!("INBOX"));
    let id = r
        .store
        .page(inbox, None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .items
        .first()
        .map(|i| i.id)
        .unwrap_or_else(|| panic!("message"));
    // Due dans deux secondes (fenêtre d'annulation presque écoulée).
    let now = super::unix_now() - norelly_domain::actions::UNDO_WINDOW_SECS + 2;
    PerformAction { store: &*r.store }
        .execute(&[id], MessageAction::MarkSeen(true), now)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    r.handle.replay_soon();
    let uid1 = Uid::new(1).unwrap_or_else(|| panic!("uid"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !r.imap.flags_of("INBOX")[&uid1].seen,
        "pas avant l'échéance"
    );
    let imap = r.imap.clone();
    eventually(Duration::from_secs(5), "rejoué à l'échéance", || {
        imap.flags_of("INBOX")[&uid1].seen
    })
    .await;
    r.handle.shutdown().await;
}

/// Message déplacé vers un dossier, puis ce dossier déplacé avant que
/// l'action soit rejouée : le message arrive dans le dossier à sa nouvelle
/// place, il ne reste pas dans son dossier d'origine.
#[tokio::test]
async fn pending_move_follows_a_folder_moved_before_replay() {
    use crate::actions::PerformAction;
    use norelly_domain::actions::MessageAction;
    use norelly_domain::ports::MessageListQuery;

    let imap = FakeImap::new();
    imap.create_mailbox("Bla", &[]);
    imap.create_mailbox("Bli", &[]);
    imap.append("INBOX", b"Subject: a\r\n\r\nx", Flags::default(), 1);
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    wait_inbox(&r, 1, WAIT).await;
    let tree = r
        .store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let id_of = |name: &str| {
        tree.iter()
            .find(|n| n.name.as_str() == name)
            .map(|n| n.id)
            .unwrap_or_else(|| panic!("{name}"))
    };
    let (inbox, bli) = (id_of("INBOX"), id_of("Bli"));
    let id = r
        .store
        .page(inbox, None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .items
        .first()
        .map(|i| i.id)
        .unwrap_or_else(|| panic!("message"));
    // Vers « Bli », rejoué dans deux secondes (fenêtre d'annulation).
    let now = super::unix_now() - norelly_domain::actions::UNDO_WINDOW_SECS + 2;
    PerformAction { store: &*r.store }
        .execute(&[id], MessageAction::Move(bli), now)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // « Bli » rangé dans « Bla » avant l'échéance.
    let name = |raw: &str| MailboxName::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    let moved = tokio::time::timeout(
        WAIT,
        r.handle
            .client()
            .move_folder(name("Bli"), Some(name("Bla"))),
    )
    .await
    .unwrap_or_else(|_| panic!("délai"));
    assert_eq!(moved, Ok(name("Bla/Bli")));
    r.handle.replay_soon();
    let imap = r.imap.clone();
    eventually(
        Duration::from_secs(8),
        "message arrivé dans Bla/Bli",
        || imap.flags_of("Bla/Bli").len() == 1,
    )
    .await;
    assert!(r.imap.flags_of("INBOX").is_empty(), "plus dans INBOX");
    r.handle.shutdown().await;
}

/// Dossier renommé sur le serveur, mais réponse perdue (coupure) : à la
/// reconnexion, la liste montre le nouveau nom, et l'action en attente qui
/// visait l'ancien le suit au lieu d'être abandonnée.
#[tokio::test]
async fn pending_move_follows_a_folder_renamed_despite_a_lost_reply() {
    use crate::actions::PerformAction;
    use crate::folders::FolderFailure;
    use norelly_domain::actions::MessageAction;
    use norelly_domain::ports::MessageListQuery;

    let imap = FakeImap::new();
    imap.create_mailbox("Bli", &[]);
    imap.append("INBOX", b"Subject: a\r\n\r\nx", Flags::default(), 1);
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    wait_inbox(&r, 1, WAIT).await;
    let tree = r
        .store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let id_of = |name: &str| {
        tree.iter()
            .find(|n| n.name.as_str() == name)
            .map(|n| n.id)
            .unwrap_or_else(|| panic!("{name}"))
    };
    let (inbox, bli) = (id_of("INBOX"), id_of("Bli"));
    let id = r
        .store
        .page(inbox, None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .items
        .first()
        .map(|i| i.id)
        .unwrap_or_else(|| panic!("message"));
    // Vers « Bli », rejoué dans deux secondes (fenêtre d'annulation).
    let now = super::unix_now() - norelly_domain::actions::UNDO_WINDOW_SECS + 2;
    PerformAction { store: &*r.store }
        .execute(&[id], MessageAction::Move(bli), now)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let name = |raw: &str| MailboxName::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    imap.lose_next_rename_reply();
    let renamed = tokio::time::timeout(
        WAIT,
        r.handle.client().rename_folder(name("Bli"), "Blo".into()),
    )
    .await
    .unwrap_or_else(|_| panic!("délai"));
    assert!(
        matches!(renamed, Err(FolderFailure::Interrupted { .. })),
        "{renamed:?}"
    );
    r.handle.replay_soon();
    let imap = r.imap.clone();
    eventually(Duration::from_secs(8), "message arrivé dans Blo", || {
        imap.flags_of("Blo").len() == 1
    })
    .await;
    assert!(r.imap.flags_of("INBOX").is_empty(), "plus dans INBOX");
    // Boîte locale renommée, pas recréée : même identifiant (cache gardé).
    let renamed_id = r
        .store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|n| n.name.as_str() == "Blo")
        .map(|n| n.id);
    assert_eq!(renamed_id, Some(bli), "boîte locale renommée");
    r.handle.shutdown().await;
}

/// Compte avec un dossier « Bli » et un message de la boîte de réception
/// à y déplacer dans deux secondes (fenêtre d'annulation) ; renvoie
/// l'identifiant local de « Bli ».
async fn pending_move_into_bli(imap: &FakeImap) -> (Running, MailboxId) {
    use crate::actions::PerformAction;
    use norelly_domain::actions::MessageAction;
    use norelly_domain::ports::MessageListQuery;

    imap.create_mailbox("Bli", &[]);
    imap.append("INBOX", b"Subject: a\r\n\r\nx", Flags::default(), 1);
    let mut r = start(imap);
    wait_for(&mut r.events, WAIT, online).await;
    wait_inbox(&r, 1, WAIT).await;
    let tree = r
        .store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let id_of = |name: &str| {
        tree.iter()
            .find(|n| n.name.as_str() == name)
            .map(|n| n.id)
            .unwrap_or_else(|| panic!("{name}"))
    };
    let (inbox, bli) = (id_of("INBOX"), id_of("Bli"));
    let id = r
        .store
        .page(inbox, None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .items
        .first()
        .map(|i| i.id)
        .unwrap_or_else(|| panic!("message"));
    let now = super::unix_now() - norelly_domain::actions::UNDO_WINDOW_SECS + 2;
    PerformAction { store: &*r.store }
        .execute(&[id], MessageAction::Move(bli), now)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    (r, bli)
}

/// Identifiant local du dossier `raw`, s'il est connu.
async fn local_id(r: &Running, raw: &str) -> Option<MailboxId> {
    r.store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|n| n.name.as_str() == raw)
        .map(|n| n.id)
}

/// Renommage coupé avant d'atteindre le serveur (ancien nom toujours
/// listé) : rien n'est renommé localement, l'action en attente arrive dans
/// le dossier sous son ancien nom.
#[tokio::test]
async fn interrupted_rename_not_applied_leaves_the_local_folder_alone() {
    use crate::folders::FolderFailure;

    let imap = FakeImap::new();
    let (mut r, bli) = pending_move_into_bli(&imap).await;
    let name = |raw: &str| MailboxName::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    // La liste passe, le RENAME est coupé sans être appliqué.
    imap.cut_after(Some(1));
    let renamed = tokio::time::timeout(
        WAIT,
        r.handle.client().rename_folder(name("Bli"), "Blo".into()),
    )
    .await
    .unwrap_or_else(|_| panic!("délai"));
    assert!(
        matches!(renamed, Err(FolderFailure::Interrupted { .. })),
        "{renamed:?}"
    );
    imap.cut_after(None);
    wait_for(&mut r.events, WAIT, online).await;
    r.handle.replay_soon();
    let server = r.imap.clone();
    eventually(Duration::from_secs(8), "message arrivé dans Bli", || {
        server.flags_of("Bli").len() == 1
    })
    .await;
    assert_eq!(local_id(&r, "Bli").await, Some(bli), "boîte locale gardée");
    assert_eq!(local_id(&r, "Blo").await, None, "rien de renommé");
    r.handle.shutdown().await;
}

/// Ancien et nouveau noms listés tous les deux à la reconnexion (un autre
/// client a créé le nouveau) : le renommage n'est pas confirmé, rien n'est
/// renommé ni supprimé localement.
#[tokio::test]
async fn interrupted_rename_with_both_names_listed_is_not_confirmed() {
    use crate::folders::FolderFailure;

    let imap = FakeImap::new();
    let (mut r, bli) = pending_move_into_bli(&imap).await;
    let name = |raw: &str| MailboxName::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    imap.cut_after(Some(1));
    let renamed = tokio::time::timeout(
        WAIT,
        r.handle.client().rename_folder(name("Bli"), "Blo".into()),
    )
    .await
    .unwrap_or_else(|_| panic!("délai"));
    assert!(
        matches!(renamed, Err(FolderFailure::Interrupted { .. })),
        "{renamed:?}"
    );
    imap.create_mailbox("Blo", &[]);
    imap.cut_after(None);
    wait_for(&mut r.events, WAIT, online).await;
    r.handle.replay_soon();
    let server = r.imap.clone();
    eventually(Duration::from_secs(8), "message arrivé dans Bli", || {
        server.flags_of("Bli").len() == 1
    })
    .await;
    assert_eq!(local_id(&r, "Bli").await, Some(bli), "boîte locale gardée");
    assert!(server.flags_of("Blo").is_empty(), "rien rangé dans Blo");
    r.handle.shutdown().await;
}

/// Un message non lu arrivé par IDLE est signalé (notification),
/// pas ceux de la première synchronisation.
#[tokio::test]
async fn unread_arrivals_in_the_inbox_are_signalled() {
    let imap = FakeImap::new();
    imap.append("INBOX", b"Subject: ancien\r\n\r\nx", Flags::default(), 1);
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    wait_inbox(&r, 1, WAIT).await;
    r.imap.append(
        "INBOX",
        b"From: Bob <bob@example.com>\r\nSubject: nouveau\r\n\r\ny",
        Flags::default(),
        2,
    );
    let event = wait_for(&mut r.events, WAIT, |e| {
        matches!(e, SyncEvent::NewMail { .. })
    })
    .await;
    let SyncEvent::NewMail { mail, .. } = event else {
        panic!("{event:?}");
    };
    assert_eq!(mail.count, 1);
    assert_eq!(mail.latest.map(|l| l.subject), Some("nouveau".to_owned()));
    r.handle.shutdown().await;
}

#[tokio::test]
async fn folders_are_created_then_listed() {
    use crate::folders::FolderFailure;
    use norelly_domain::mailbox::NewFolderError;

    let imap = FakeImap::new();
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    let client = r.handle.client();
    let created = tokio::time::timeout(WAIT, client.create_folder("Factures".into(), None))
        .await
        .unwrap_or_else(|_| panic!("délai"));
    let factures = MailboxName::parse("Factures").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(created, Ok(factures.clone()));
    wait_for(&mut r.events, WAIT, |e| {
        matches!(e, SyncEvent::FoldersChanged { .. })
    })
    .await;
    let tree = r
        .store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        tree.iter().any(|n| n.name == factures),
        "dossier enregistré localement"
    );

    // Refus : l'acteur reste en ligne et sert la demande suivante.
    let again = client.create_folder("factures".into(), None).await;
    assert_eq!(
        again,
        Err(FolderFailure::Invalid(NewFolderError::AlreadyExists))
    );
    let child = client
        .create_folder("2027".into(), Some(factures.clone()))
        .await;
    assert_eq!(
        child,
        Ok(MailboxName::parse("Factures/2027").unwrap_or_else(|e| panic!("{e}")))
    );
    r.handle.shutdown().await;
}

#[tokio::test]
async fn folder_created_is_reported_even_if_the_list_cannot_be_reread() {
    let imap = FakeImap::new();
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    // LIST et CREATE passent, la relecture de la liste échoue.
    imap.cut_after(Some(2));
    let created = tokio::time::timeout(
        WAIT,
        r.handle.client().create_folder("Factures".into(), None),
    )
    .await
    .unwrap_or_else(|_| panic!("délai"));
    assert_eq!(
        created,
        Ok(MailboxName::parse("Factures").unwrap_or_else(|e| panic!("{e}")))
    );
    imap.cut_after(None);
    // Reconnexion, puis la liste est relue.
    wait_for(&mut r.events, WAIT, |e| {
        matches!(e, SyncEvent::FoldersChanged { .. })
    })
    .await;
    r.handle.shutdown().await;
}

#[tokio::test]
async fn abandoned_folder_request_is_not_sent() {
    let imap = FakeImap::new();
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    // Synchronisation lente : la demande attend son tour, puis l'appelant
    // abandonne (délai de l'interface dépassé).
    imap.set_delay(Duration::from_millis(100));
    r.handle.sync_now();
    // La synchronisation a commencé : la demande attend dans la file.
    tokio::time::sleep(Duration::from_millis(30)).await;
    let abandoned = tokio::time::timeout(
        Duration::from_millis(50),
        r.handle.client().create_folder("Factures".into(), None),
    )
    .await;
    assert!(abandoned.is_err(), "demande abandonnée");
    imap.set_delay(Duration::ZERO);
    // Une demande suivante est servie : la précédente a été écartée.
    let next = tokio::time::timeout(WAIT, r.handle.client().create_folder("Notes".into(), None))
        .await
        .unwrap_or_else(|_| panic!("délai"));
    assert!(next.is_ok(), "{next:?}");
    let mut session = imap.session().unwrap_or_else(|e| panic!("{e}"));
    let names: Vec<String> = session
        .list_mailboxes()
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|m| m.name.as_str().to_owned())
        .collect();
    assert!(!names.contains(&"Factures".to_owned()), "{names:?}");
    r.handle.shutdown().await;
}

/// Identifiant local du dossier `raw` et de ses messages, une fois ses
/// `total` messages synchronisés.
async fn local_cache(r: &Running, raw: &str, total: u32) -> (MailboxId, Vec<MessageId>) {
    use norelly_domain::ports::MessageListQuery;

    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let node = r
            .store
            .tree(account())
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .into_iter()
            .find(|n| n.name.as_str() == raw && n.total == total);
        if let Some(node) = node {
            let ids = r
                .store
                .page(node.id, None, 100)
                .await
                .unwrap_or_else(|e| panic!("{e}"))
                .items
                .into_iter()
                .map(|i| i.id)
                .collect();
            return (node.id, ids);
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "dossier {raw} synchronisé"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Attend la mise en ligne, annoncée après la synchronisation complète
/// initiale : la connexion de commandes est alors libre.
async fn wait_idle(r: &mut Running) {
    wait_for(&mut r.events, WAIT, online).await;
}

/// Noms des dossiers enregistrés localement.
async fn local_names(r: &Running) -> Vec<String> {
    r.store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|n| n.name.as_str().to_owned())
        .collect()
}

#[tokio::test]
async fn late_folder_change_already_started_has_an_unknown_outcome() {
    use crate::folders::FolderFailure;

    let imap = FakeImap::new();
    imap.create_mailbox("Projets", &[]);
    let mut r = start(&imap);
    wait_idle(&mut r).await;
    // Serveur lent (200 ms par commande) : la liste est lue, le RENAME
    // part à 200 ms et répond à 400 ms, après le délai de l'appelant.
    imap.set_delay(Duration::from_millis(200));
    let renamed = r
        .handle
        .client()
        .change_folder_within(
            FolderChange::Rename {
                folder: MailboxName::parse("Projets").unwrap_or_else(|e| panic!("{e}")),
                label: "Chantiers".into(),
            },
            Duration::from_millis(300),
        )
        .await;
    assert_eq!(renamed, Err(FolderFailure::OutcomeUnknown));
    imap.set_delay(Duration::ZERO);
    // Le renommage se poursuit ; la liste relue montre le nouveau nom.
    wait_for(&mut r.events, WAIT, |e| {
        matches!(e, SyncEvent::FoldersChanged { .. })
    })
    .await;
    let names = local_names(&r).await;
    assert!(names.contains(&"Chantiers".to_owned()), "{names:?}");
    assert!(!names.contains(&"Projets".to_owned()), "{names:?}");
    r.handle.shutdown().await;
}

#[tokio::test]
async fn folder_change_interrupted_reconnects_and_rereads_the_list() {
    use crate::folders::FolderFailure;

    let imap = FakeImap::new();
    imap.create_mailbox("Projets", &[]);
    let mut r = start(&imap);
    wait_idle(&mut r).await;
    // La liste passe, le renommage est coupé.
    imap.cut_after(Some(1));
    let renamed = tokio::time::timeout(
        WAIT,
        r.handle.client().rename_folder(
            MailboxName::parse("Projets").unwrap_or_else(|e| panic!("{e}")),
            "Chantiers".into(),
        ),
    )
    .await
    .unwrap_or_else(|_| panic!("délai"));
    assert_eq!(
        renamed,
        Err(FolderFailure::Interrupted {
            cause: ConnectionError::Closed,
            target: MailboxName::parse("Chantiers").unwrap_or_else(|e| panic!("{e}")),
        })
    );
    imap.cut_after(None);
    // Connexion rouverte : la liste est relue sur le serveur.
    wait_for(&mut r.events, WAIT, online).await;
    r.handle.shutdown().await;
}

#[tokio::test]
async fn folder_change_stopped_after_it_was_sent_has_an_unknown_outcome() {
    use crate::folders::FolderFailure;

    let imap = FakeImap::new();
    imap.create_mailbox("Projets", &[]);
    let mut r = start(&imap);
    wait_idle(&mut r).await;
    // Liste lue à 200 ms ; arrêt de l'acteur à 300 ms, pendant le RENAME.
    imap.set_delay(Duration::from_millis(200));
    let client = r.handle.client();
    let pending = tokio::spawn(async move {
        client
            .rename_folder(
                MailboxName::parse("Projets").unwrap_or_else(|e| panic!("{e}")),
                "Chantiers".into(),
            )
            .await
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    r.handle.shutdown().await;
    let renamed = tokio::time::timeout(WAIT, pending)
        .await
        .unwrap_or_else(|_| panic!("délai"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(renamed, Err(FolderFailure::OutcomeUnknown));
}

#[tokio::test]
async fn late_folder_change_not_yet_sent_is_dropped_with_an_ordinary_error() {
    use crate::folders::FolderFailure;
    use norelly_domain::connection::TimeoutStage;

    let imap = FakeImap::new();
    let mut r = start(&imap);
    wait_idle(&mut r).await;
    // Serveur lent : le délai expire pendant la lecture de la liste, avant
    // le CREATE.
    imap.set_delay(Duration::from_millis(200));
    let late = r
        .handle
        .client()
        .change_folder_within(
            FolderChange::Create {
                label: "Factures".into(),
                parent: None,
            },
            Duration::from_millis(100),
        )
        .await;
    assert_eq!(
        late,
        Err(FolderFailure::Connection(ConnectionError::Timeout(
            TimeoutStage::Response
        )))
    );
    imap.set_delay(Duration::ZERO);
    let next = tokio::time::timeout(WAIT, r.handle.client().create_folder("Notes".into(), None))
        .await
        .unwrap_or_else(|_| panic!("délai"));
    assert!(next.is_ok(), "{next:?}");
    let mut session = imap.session().unwrap_or_else(|e| panic!("{e}"));
    let names: Vec<String> = session
        .list_mailboxes()
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|m| m.name.as_str().to_owned())
        .collect();
    assert!(!names.contains(&"Factures".to_owned()), "{names:?}");
    r.handle.shutdown().await;
}

/// Total local du dossier `raw`, s'il est connu.
async fn local_total(r: &Running, raw: &str) -> Option<u32> {
    r.store
        .tree(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|n| n.name.as_str() == raw)
        .map(|n| n.total)
}

#[tokio::test]
async fn renamed_folder_is_listed_and_synchronised_at_once() {
    use crate::folders::FolderFailure;

    let imap = FakeImap::new();
    imap.create_mailbox("Projets", &[]);
    imap.create_mailbox("Projets/2026", &[]);
    imap.append("Projets", b"Subject: un\r\n\r\nx", Flags::default(), 1);
    imap.append(
        "Projets/2026",
        b"Subject: deux\r\n\r\ny",
        Flags::default(),
        2,
    );
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    let projets = local_cache(&r, "Projets", 1).await;
    let annee = local_cache(&r, "Projets/2026", 1).await;
    let client = r.handle.client();
    let renamed = tokio::time::timeout(
        WAIT,
        client.rename_folder(
            MailboxName::parse("Projets").unwrap_or_else(|e| panic!("{e}")),
            "Chantiers".into(),
        ),
    )
    .await
    .unwrap_or_else(|_| panic!("délai"));
    assert_eq!(
        renamed,
        Ok(MailboxName::parse("Chantiers").unwrap_or_else(|e| panic!("{e}")))
    );
    // Sans attendre la synchronisation complète (une heure) : le dossier
    // renommé et son sous-dossier sont relus aussitôt.
    let deadline = tokio::time::Instant::now() + WAIT;
    while (
        local_total(&r, "Chantiers").await,
        local_total(&r, "Chantiers/2026").await,
    ) != (Some(1), Some(1))
    {
        assert!(tokio::time::Instant::now() < deadline, "dossiers relus");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(local_total(&r, "Projets").await, None, "ancien nom libéré");
    // Cache local gardé sous le nouveau nom : mêmes boîtes, mêmes
    // messages, rien n'est téléchargé à nouveau.
    assert_eq!(local_cache(&r, "Chantiers", 1).await, projets);
    assert_eq!(local_cache(&r, "Chantiers/2026", 1).await, annee);

    // Refus du domaine : l'acteur reste en ligne et sert la suite.
    let inbox = client
        .rename_folder(MailboxName::inbox(), "Reçus".into())
        .await;
    assert_eq!(
        inbox,
        Err(FolderFailure::Change(FolderChangeError::Protected))
    );
    r.handle.shutdown().await;
}

#[tokio::test]
async fn moved_folder_is_listed_and_synchronised_at_once() {
    let imap = FakeImap::new();
    imap.create_mailbox("Bla", &[]);
    imap.create_mailbox("Bli", &[]);
    imap.create_mailbox("Bli/2026", &[]);
    imap.append("Bli", b"Subject: un\r\n\r\nx", Flags::default(), 1);
    imap.append("Bli/2026", b"Subject: deux\r\n\r\ny", Flags::default(), 2);
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    let bli = local_cache(&r, "Bli", 1).await;
    let annee = local_cache(&r, "Bli/2026", 1).await;
    let name = |raw: &str| MailboxName::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    let moved = tokio::time::timeout(
        WAIT,
        r.handle
            .client()
            .move_folder(name("Bli"), Some(name("Bla"))),
    )
    .await
    .unwrap_or_else(|_| panic!("délai"));
    assert_eq!(moved, Ok(name("Bla/Bli")));
    // Le dossier déplacé et son sous-dossier sont relus aussitôt.
    let deadline = tokio::time::Instant::now() + WAIT;
    while (
        local_total(&r, "Bla/Bli").await,
        local_total(&r, "Bla/Bli/2026").await,
    ) != (Some(1), Some(1))
    {
        assert!(tokio::time::Instant::now() < deadline, "dossiers relus");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(local_total(&r, "Bli").await, None, "ancien nom libéré");
    assert_eq!(
        local_cache(&r, "Bla/Bli", 1).await,
        bli,
        "cache local gardé"
    );
    assert_eq!(local_cache(&r, "Bla/Bli/2026", 1).await, annee);
    r.handle.shutdown().await;
}

#[tokio::test]
async fn deleted_folder_disappears_locally() {
    let imap = FakeImap::new();
    imap.create_mailbox("Projets", &[]);
    imap.append("Projets", b"Subject: un\r\n\r\nx", Flags::default(), 1);
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    let projets = MailboxName::parse("Projets").unwrap_or_else(|e| panic!("{e}"));
    let deadline = tokio::time::Instant::now() + WAIT;
    while local_total(&r, "Projets").await != Some(1) {
        assert!(tokio::time::Instant::now() < deadline, "synchronisé");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let deleted = tokio::time::timeout(WAIT, r.handle.client().delete_folder(projets.clone()))
        .await
        .unwrap_or_else(|_| panic!("délai"));
    assert_eq!(deleted, Ok(projets));
    wait_for(&mut r.events, WAIT, |e| {
        matches!(e, SyncEvent::FoldersChanged { .. })
    })
    .await;
    assert_eq!(local_total(&r, "Projets").await, None);
    r.handle.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_change_is_signalled_at_most_once_per_interval_then_caught_up() {
    let mut live = LiveRefresh::default();
    assert!(!live.flush_due(), "rien à signaler");
    live.note_change();
    assert!(live.flush_due(), "premier changement signalé");
    live.note_change();
    assert!(!live.flush_due(), "regroupé : intervalle pas écoulé");
    assert!(!live.flush_due(), "toujours en attente");
    tokio::time::advance(LIVE_REFRESH_INTERVAL).await;
    assert!(live.flush_due(), "rattrapé à l'étape suivante");
    assert!(!live.flush_due(), "plus rien en attente");
}

#[tokio::test(start_paused = true)]
async fn many_small_folders_do_not_burst_the_interface() {
    let imap = FakeImap::new();
    for n in 1..=50_i64 {
        let name = format!("Dossier {n}");
        imap.create_mailbox(&name, &[]);
        imap.append(&name, b"Subject: x\r\n\r\n", Flags::default(), n);
    }
    let mut r = start(&imap);
    let seen = until_synced(&mut r).await;
    let started = seen
        .iter()
        .position(|e| matches!(e, SyncEvent::SyncProgress { done: 0, .. }))
        .unwrap_or_else(|| panic!("progression non annoncée : {seen:?}"));
    let during = seen[started..]
        .iter()
        .take_while(|e| !matches!(e, SyncEvent::FolderChanged { .. }))
        .filter(|e| refresh(e))
        .count();
    assert!(during <= 2, "{during} signaux pendant le tour : {seen:?}");
    r.handle.shutdown().await;
}

#[tokio::test]
async fn a_renamed_label_is_rewritten_on_the_server_on_request() {
    use crate::labels::RenameLabel;
    use norelly_domain::labels::LabelName;
    use norelly_domain::mailbox::Keyword;

    let imap = FakeImap::new();
    imap.append(
        "INBOX",
        b"Subject: a\r\n\r\nx",
        Flags::from_tokens(["Vieux"]),
        1,
    );
    let mut r = start(&imap);
    wait_for(&mut r.events, WAIT, online).await;
    wait_inbox(&r, 1, WAIT).await;
    let vieux = Keyword::parse("Vieux").unwrap_or_else(|| panic!("mot-clé"));
    let neuf = LabelName::parse("Neuf").unwrap_or_else(|e| panic!("{e}"));
    RenameLabel { store: &*r.store }
        .execute(account(), &vieux, &neuf)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    r.handle.replay_soon();
    let imap = r.imap.clone();
    eventually(WAIT, "mot-clé réécrit sur le serveur", || {
        imap.flags_of("INBOX")
            .values()
            .all(|f| f.keywords().iter().map(Keyword::as_str).eq(["Neuf"]))
    })
    .await;
    let deadline = tokio::time::Instant::now() + WAIT;
    while !r
        .store
        .label_rewrites(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .is_empty()
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "réécriture terminée"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    r.handle.shutdown().await;
}
