//! Suites de contrat de [`DraftStore`] et [`OutboxStore`], exécutées
//! contre le faux en mémoire ([`InMemoryComposeStore`]) et contre SQLite.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::compose::Threading;
use norelly_domain::compose::draft::{Draft, DraftAttachment, DraftSync, Recipient, RemoteCopy};
use norelly_domain::compose::outbox::{OutboxEntry, OutboxState, SendFailure};
use norelly_domain::mailbox::{Correspondent, MailboxRole};
use norelly_domain::mailbox::{MailboxName, Uid, UidValidity};
use norelly_domain::ports::{
    BlobId, ContactQuery, DraftId, DraftStore, MAX_CONTACT_SUGGESTIONS, MailStore, OutboxId,
    OutboxItem, OutboxStore, OutgoingMessage, StoreError, StoredDraft, StoredMessage, SyncBatch,
};

use crate::mail_contracts::{mailbox, sample_message, state};

fn fail(what: &str) -> StoreError {
    StoreError(format!("contrat : {what}"))
}

fn address(raw: &str) -> Result<EmailAddress, StoreError> {
    EmailAddress::parse(raw).map_err(|_| fail(raw))
}

/// Brouillon complet (tous les champs renseignés) d'un compte.
pub fn sample_draft(account: AccountId) -> Result<Draft, StoreError> {
    let mut d = Draft::empty(account);
    d.to = vec![Recipient::new(
        "Bob « l'éponge »",
        address("bob@example.com")?,
    )];
    d.cc = vec![Recipient::new("", address("carole@example.com")?)];
    d.bcc = vec![Recipient::new("Caché", address("cache@example.com")?)];
    d.subject = "Re: Réunion'); DROP TABLE drafts; --".into();
    d.text = "Bonjour\n> cité".into();
    d.html = Some("<p>Bonjour</p><blockquote><p>cité</p></blockquote>".into());
    d.threading = Threading {
        in_reply_to: Some("m3@example.com".into()),
        references: vec!["m1@example.com".into(), "m3@example.com".into()],
    };
    d.attachments = vec![DraftAttachment {
        blob: BlobId::parse(&"ab".repeat(32)).ok_or_else(|| fail("blob"))?,
        file_name: "notes été.pdf".into(),
        content_type: "application/pdf".into(),
        size: 1234,
    }];
    Ok(d)
}

fn copy(validity: u32, uid: u32) -> Result<RemoteCopy, StoreError> {
    copy_in("Brouillons", validity, uid)
}

fn copy_in(mailbox: &str, validity: u32, uid: u32) -> Result<RemoteCopy, StoreError> {
    Ok(RemoteCopy {
        mailbox: MailboxName::parse(mailbox).map_err(|_| fail("boîte"))?,
        validity: UidValidity::new(validity).ok_or_else(|| fail("validité"))?,
        uid: Uid::new(uid).ok_or_else(|| fail("uid"))?,
    })
}

/// Contrat de [`DraftStore`] : `account` et `other` existent.
pub async fn draft_store_contract<S: DraftStore>(
    store: &S,
    account: AccountId,
    other: AccountId,
) -> Result<(), StoreError> {
    // --- Création, relecture à l'identique ---
    let draft = sample_draft(account)?;
    let first = store.save_draft(None, &draft, 100).await?;
    assert_eq!(first.draft, draft, "relu à l'identique");
    assert_eq!(first.sync.revision, 1);
    assert_eq!(first.updated_at, 100);
    assert_eq!(store.draft(first.id).await?, Some(first.clone()));

    // --- Enregistrement suivant : révision incrémentée ---
    let mut edited = draft.clone();
    edited.subject = "Autre sujet".into();
    edited.html = None;
    edited.attachments.clear();
    let second = store.save_draft(Some(first.id), &edited, 200).await?;
    assert_eq!(second.id, first.id);
    assert_eq!(second.sync.revision, 2);
    assert_eq!(second.draft, edited);

    // --- Isolation, liste du plus récent au plus ancien ---
    let empty = Draft::empty(account);
    let newer = store.save_draft(None, &empty, 300).await?;
    let ids: Vec<DraftId> = store.drafts(account).await?.iter().map(|d| d.id).collect();
    assert_eq!(ids, [newer.id, first.id]);
    assert!(store.drafts(other).await?.is_empty());
    let mut foreign = draft.clone();
    foreign.account = other;
    assert!(
        store
            .save_draft(Some(first.id), &foreign, 400)
            .await
            .is_err(),
        "brouillon d'un autre compte"
    );
    let ghost = DraftId::new(999_999).ok_or_else(|| fail("id"))?;
    assert!(store.save_draft(Some(ghost), &draft, 400).await.is_err());
    assert_eq!(store.draft(ghost).await?, None);

    // --- Copie distante : seul l'état distant est écrit ---
    let (synced, old) = second.sync.remote_saved(2, Some(copy(7, 10)?), 250);
    assert_eq!(old, None);
    assert!(store.set_remote(account, first.id, synced, None).await?);
    // Enregistrement concurrent pendant la copie suivante.
    let third = store.save_draft(Some(first.id), &edited, 260).await?;
    assert_eq!(third.sync.revision, 3);
    let (synced, old) = third.sync.remote_saved(2, Some(copy(7, 11)?), 270);
    assert_eq!(old, Some(copy(7, 10)?));
    let stale = DraftSync {
        revision: 1,
        ..synced.clone()
    };
    assert!(store.set_remote(account, first.id, stale, old).await?);
    let reread = store
        .draft(first.id)
        .await?
        .ok_or_else(|| fail("brouillon"))?;
    assert_eq!(reread.sync.revision, 3, "révision locale jamais réécrite");
    assert_eq!(reread.sync.remote_revision, Some(2));
    assert_eq!(reread.sync.remote, Some(copy(7, 11)?));
    assert_eq!(reread.sync.last_remote_save, Some(270));
    assert_eq!(store.remote_trash(account).await?, [copy(7, 10)?]);

    // --- Suppression : la copie distante rejoint la corbeille ---
    let removed = store.delete_draft(first.id).await?;
    assert_eq!(removed.map(|d| d.id), Some(first.id));
    assert_eq!(store.delete_draft(first.id).await?, None);
    assert_eq!(store.draft(first.id).await?, None);
    let mut trash = store.remote_trash(account).await?;
    trash.sort_by_key(|c| c.uid);
    assert_eq!(trash, [copy(7, 10)?, copy(7, 11)?]);
    assert!(store.remote_trash(other).await?.is_empty());
    // Copie faite pour un brouillon supprimé entre-temps : à supprimer.
    let late = DraftSync {
        remote: Some(copy(7, 12)?),
        ..synced.clone()
    };
    assert!(
        !store.set_remote(account, first.id, late, None).await?,
        "brouillon disparu"
    );
    assert!(
        !store
            .set_remote(account, first.id, synced.clone(), None)
            .await?
    );
    let mut trash = store.remote_trash(account).await?;
    trash.sort_by_key(|c| c.uid);
    assert_eq!(
        trash,
        [copy(7, 10)?, copy(7, 11)?, copy(7, 12)?],
        "ensemble, sans doublon"
    );
    // Même UIDVALIDITY et même UID dans une autre boîte : une autre copie,
    // dont la boîte est conservée.
    let elsewhere = DraftSync {
        remote: Some(copy_in("Anciens brouillons", 7, 10)?),
        ..synced
    };
    assert!(!store.set_remote(account, first.id, elsewhere, None).await?);
    let trash = store.remote_trash(account).await?;
    assert_eq!(trash.len(), 4);
    assert!(trash.contains(&copy_in("Anciens brouillons", 7, 10)?));
    store
        .forget_remote(account, copy_in("Anciens brouillons", 7, 10)?)
        .await?;
    store.forget_remote(other, copy(7, 10)?).await?;
    assert_eq!(store.remote_trash(account).await?.len(), 3, "autre compte");
    for uid in [10, 11, 12] {
        store.forget_remote(account, copy(7, uid)?).await?;
    }
    assert!(store.remote_trash(account).await?.is_empty());
    store.delete_draft(newer.id).await?;
    assert!(store.drafts(account).await?.is_empty());
    Ok(())
}

/// Contrat de [`DraftStore::forget_remote_copies`] : `account` et `other`
/// existent, sans brouillon.
pub async fn forget_remote_copies_contract<S: DraftStore>(
    store: &S,
    account: AccountId,
    other: AccountId,
) -> Result<(), StoreError> {
    let mut kept = Vec::new();
    for (owner, uid) in [(account, 10), (other, 20)] {
        let saved = store.save_draft(None, &sample_draft(owner)?, 100).await?;
        let (synced, _) = saved.sync.remote_saved(1, Some(copy(7, uid)?), 150);
        assert!(store.set_remote(owner, saved.id, synced, None).await?);
        // Copie remplacée : à supprimer du serveur.
        let again = store
            .save_draft(Some(saved.id), &sample_draft(owner)?, 160)
            .await?;
        let (synced, old) = again.sync.remote_saved(2, Some(copy(7, uid + 1)?), 170);
        assert!(store.set_remote(owner, saved.id, synced, old).await?);
        kept.push(saved.id);
    }

    store.forget_remote_copies(account).await?;

    let [mine, theirs] = kept[..] else {
        return Err(fail("deux brouillons"));
    };
    let draft = store.draft(mine).await?.ok_or_else(|| fail("brouillon"))?;
    assert_eq!(draft.draft, sample_draft(account)?, "contenu gardé");
    assert_eq!(draft.sync.revision, 2, "révision locale gardée");
    assert_eq!(draft.sync.remote, None);
    assert_eq!(draft.sync.remote_revision, None, "à copier à nouveau");
    assert_eq!(draft.sync.last_remote_save, None);
    assert!(store.remote_trash(account).await?.is_empty());
    // L'autre compte est intact.
    let other_draft = store
        .draft(theirs)
        .await?
        .ok_or_else(|| fail("brouillon"))?;
    assert_eq!(other_draft.sync.remote, Some(copy(7, 21)?));
    assert_eq!(store.remote_trash(other).await?, [copy(7, 20)?]);
    Ok(())
}

fn message(n: u32) -> OutgoingMessage {
    OutgoingMessage {
        from: "moi@example.com".into(),
        recipients: vec![format!("dest{n}@example.com"), "cache@example.com".into()],
        raw: format!("Subject: {n}\r\n\r\n\0corps\r\n").into_bytes(),
    }
}

/// Contrat de [`OutboxStore`] (et de son lien avec [`DraftStore`]).
pub async fn outbox_store_contract<S: OutboxStore + DraftStore>(
    store: &S,
    account: AccountId,
    other: AccountId,
) -> Result<(), StoreError> {
    // --- Envoi programmé : brouillon gardé, récupérable avant l'échéance ---
    let content = sample_draft(account)?;
    let saved = store.save_draft(None, &content, 10).await?;
    let at = OutboxEntry::queued(5_000);
    let scheduled = store
        .schedule(
            account,
            &message(9),
            b"copie 9",
            "Programmé",
            Some(saved.id),
            &content,
            at,
            20,
        )
        .await?;
    assert_eq!(
        store.draft(saved.id).await?,
        None,
        "brouillon d'origine retiré"
    );
    let item = store
        .outbox(account)
        .await?
        .into_iter()
        .find(|i| i.id == scheduled)
        .ok_or_else(|| fail("programmé absent"))?;
    assert_eq!(item.entry, at);
    let back = store
        .unschedule(scheduled, 30)
        .await?
        .ok_or_else(|| fail("brouillon non recréé"))?;
    assert_eq!(back.draft, content);
    assert_eq!(back.updated_at, 30);
    assert!(store.draft(back.id).await?.is_some());
    assert!(
        store
            .outbox(account)
            .await?
            .iter()
            .all(|i| i.id != scheduled),
        "retiré de la file"
    );
    assert_eq!(store.unschedule(scheduled, 31).await?, None, "déjà retiré");
    // Envoi en cours : plus modifiable.
    let busy = store
        .schedule(
            account,
            &message(8),
            b"copie 8",
            "Occupé",
            None,
            &content,
            at,
            40,
        )
        .await?;
    assert!(
        store
            .transition(busy, at, at.start().map_err(|e| fail(&e.to_string()))?)
            .await?
    );
    assert_eq!(store.unschedule(busy, 41).await?, None);
    assert!(store.outbox(account).await?.iter().any(|i| i.id == busy));
    store.remove(busy).await?;
    store.delete_draft(back.id).await?;

    // --- Mise en file : le brouillon disparaît dans la même transaction ---
    let draft = store.save_draft(None, &sample_draft(account)?, 10).await?;
    let (synced, _) = draft.sync.remote_saved(1, Some(copy(3, 5)?), 11);
    store.set_remote(account, draft.id, synced, None).await?;
    let first = store
        .enqueue(
            account,
            &message(1),
            b"copie 1",
            "Sujet 1",
            Some(draft.id),
            100,
        )
        .await?;
    assert_eq!(store.draft(draft.id).await?, None, "brouillon retiré");
    assert_eq!(store.remote_trash(account).await?, [copy(3, 5)?]);
    store.forget_remote(account, copy(3, 5)?).await?;
    let second = store
        .enqueue(account, &message(2), b"copie 2", "Sujet 2", None, 200)
        .await?;
    store
        .enqueue(other, &message(3), b"copie 3", "Sujet 3", None, 300)
        .await?;

    let items = store.outbox(account).await?;
    let ids: Vec<OutboxId> = items.iter().map(|i| i.id).collect();
    assert_eq!(ids, [first, second], "ordre de mise en file");
    let item: &OutboxItem = items.first().ok_or_else(|| fail("message"))?;
    assert_eq!(item.account, account);
    assert_eq!(
        item.message,
        message(1),
        "relu à l'identique (octet nul compris)"
    );
    assert_eq!(item.sent_copy, b"copie 1");
    assert_eq!(item.subject, "Sujet 1");
    assert_eq!(item.entry, OutboxEntry::queued(100));
    assert_eq!(item.queued_at, 100);
    assert_eq!(store.outbox(other).await?.len(), 1);

    // --- Adresses illisibles : ce seul message est rendu sans adresses,
    // dans son état réel, que les transitions reconnaissent ---
    let hostile = OutgoingMessage {
        recipients: vec!["dest@example.com".into(), "a@b.fr>\r\nDATA".into()],
        ..message(4)
    };
    let trapped = store
        .enqueue(account, &hostile, b"copie 4", "Sujet 4", None, 250)
        .await?;
    let items = store.outbox(account).await?;
    assert_eq!(
        items.iter().map(|i| i.readable).collect::<Vec<_>>(),
        [true, true, false]
    );
    let item = items.last().ok_or_else(|| fail("message"))?;
    assert_eq!((item.id, item.message.from.as_str()), (trapped, ""));
    assert!(item.message.recipients.is_empty());
    assert_eq!(item.message.raw, hostile.raw);
    assert_eq!(item.subject, "Sujet 4");
    assert_eq!(item.entry, OutboxEntry::queued(250));
    let started = item.entry.start().map_err(|e| fail(&e.to_string()))?;
    assert!(store.transition(trapped, item.entry, started).await?);
    assert!(store.remove(trapped).await?);

    // --- Transitions conditionnelles ---
    let queued = OutboxEntry::queued(100);
    let sending = queued.start().map_err(|e| fail(&e.to_string()))?;
    assert!(store.transition(first, queued, sending).await?);
    assert!(
        !store.transition(first, queued, sending).await?,
        "déjà réservé : refusé"
    );
    let failed = sending
        .failed(SendFailure::Temporary, 150)
        .map_err(|e| fail(&e.to_string()))?;
    assert!(store.transition(first, sending, failed).await?);
    let reread = store.outbox(account).await?;
    assert_eq!(reread.first().map(|i| i.entry), Some(failed));
    assert!(matches!(failed.state, OutboxState::Queued { not_before } if not_before > 150));
    // Tous les états sont relus à l'identique.
    for state in [
        OutboxState::Sent,
        OutboxState::Failed(SendFailure::Uncertain),
        OutboxState::Failed(SendFailure::Security),
        OutboxState::Failed(SendFailure::TooManyAttempts),
        OutboxState::Failed(SendFailure::EncryptionInterrupted),
        OutboxState::Failed(SendFailure::AuthenticationInterrupted),
        OutboxState::Failed(SendFailure::Unresponsive),
        OutboxState::Failed(SendFailure::MicrosoftSmtpDisabled),
        OutboxState::Sending,
    ] {
        let current = store
            .outbox(account)
            .await?
            .first()
            .map(|i| i.entry)
            .ok_or_else(|| fail("message"))?;
        let next = OutboxEntry {
            state,
            attempts: current.attempts + 1,
        };
        assert!(store.transition(first, current, next).await?);
        assert_eq!(
            store.outbox(account).await?.first().map(|i| i.entry),
            Some(next)
        );
    }
    let ghost = OutboxId::new(999_999).ok_or_else(|| fail("id"))?;
    assert!(!store.transition(ghost, queued, sending).await?);

    // --- Retrait ---
    let current = store
        .outbox(account)
        .await?
        .first()
        .map(|i| i.entry)
        .ok_or_else(|| fail("message"))?;
    assert!(
        !store.remove_if(first, queued).await?,
        "état changé entre-temps : gardé"
    );
    assert_eq!(store.outbox(account).await?.len(), 2);
    let third = store
        .enqueue(account, &message(5), b"copie 5", "Sujet 5", None, 400)
        .await?;
    assert!(store.remove_if(third, OutboxEntry::queued(400)).await?);
    assert!(!store.remove_if(third, OutboxEntry::queued(400)).await?);
    assert_ne!(current, queued);
    assert!(store.remove(first).await?);
    assert!(!store.remove(first).await?);
    let ids: Vec<OutboxId> = store.outbox(account).await?.iter().map(|i| i.id).collect();
    assert_eq!(ids, [second]);
    assert!(store.remove(second).await?);
    Ok(())
}

fn received(n: u32, from: (&str, &str), to: &[(&str, &str)]) -> StoredMessage {
    let mut m = sample_message(n, 1_000 + i64::from(n), true);
    m.meta.headers.from = vec![Correspondent::new(from.0, from.1)];
    m.meta.headers.to = to.iter().map(|(n, a)| Correspondent::new(n, a)).collect();
    m
}

/// Contrat de [`ContactQuery`] : `account` et `other` existent, sans
/// boîte.
pub async fn contact_query_contract<S: ContactQuery + MailStore>(
    store: &S,
    account: AccountId,
    other: AccountId,
) -> Result<(), StoreError> {
    let boxes = store
        .replace_mailboxes(
            account,
            &[
                mailbox("INBOX", MailboxRole::Inbox, true),
                mailbox("Envoyés", MailboxRole::Sent, true),
                mailbox("Indésirables", MailboxRole::Junk, true),
                mailbox("Corbeille", MailboxRole::Trash, true),
            ],
        )
        .await?;
    let id_of = |name: &str| {
        boxes
            .iter()
            .find(|m| m.mailbox.name.as_str() == name)
            .map(|m| m.id)
            .ok_or_else(|| fail(name))
    };
    let alice = ("Alice Martin", "alice@example.com");
    store
        .apply_sync(
            id_of("INBOX")?,
            &SyncBatch {
                new: vec![
                    received(1, alice, &[("Dave", "dave@example.com")]),
                    received(2, ("ALICE", "Alice@Example.com"), &[]),
                    received(3, ("Bob", "bob@example.com"), &[]),
                    received(4, ("Pourcent", "100%x@example.com"), &[]),
                ],
                state: state(1, 10, 5),
                ..SyncBatch::default()
            },
        )
        .await?;
    let mut sent = received(
        1,
        ("Moi", "moi@example.com"),
        &[("Carole", "carole@example.com")],
    );
    sent.meta.headers.cc = vec![Correspondent::new("Alice", "alice@example.com")];
    store
        .apply_sync(
            id_of("Envoyés")?,
            &SyncBatch {
                new: vec![sent],
                state: state(2, 10, 2),
                ..SyncBatch::default()
            },
        )
        .await?;
    // Indésirables et Corbeille : un inconnu ne peut pas s'y inviter dans
    // les suggestions.
    for (name, validity) in [("Indésirables", 4), ("Corbeille", 5)] {
        store
            .apply_sync(
                id_of(name)?,
                &SyncBatch {
                    new: (1..=5)
                        .map(|n| {
                            received(
                                n,
                                ("Alice Martin <alice@example.com>", "alice@evil.example"),
                                &[],
                            )
                        })
                        .collect(),
                    state: state(validity, 10, 6),
                    ..SyncBatch::default()
                },
            )
            .await?;
    }
    let others = store
        .replace_mailboxes(other, &[mailbox("INBOX", MailboxRole::Inbox, true)])
        .await?;
    let other_inbox = others.first().map(|m| m.id).ok_or_else(|| fail("INBOX"))?;
    store
        .apply_sync(
            other_inbox,
            &SyncBatch {
                new: vec![received(1, ("Alice autre", "alice.autre@example.com"), &[])],
                state: state(3, 10, 2),
                ..SyncBatch::default()
            },
        )
        .await?;

    let addresses = |list: Vec<Correspondent>| -> Vec<String> {
        list.into_iter().map(|c| c.address.to_lowercase()).collect()
    };
    // Une seule fois par adresse (casse ignorée), la plus fréquente
    // d'abord ; autre compte exclu.
    assert_eq!(
        addresses(store.suggest(account, "ali", 10).await?),
        ["alice@example.com"]
    );
    let all = addresses(store.suggest(account, "EXAMPLE", 10).await?);
    assert_eq!(all.first().map(String::as_str), Some("alice@example.com"));
    assert!(all.contains(&"bob@example.com".to_owned()));
    assert!(
        all.contains(&"carole@example.com".to_owned()),
        "destinataire envoyé"
    );
    assert!(
        !all.contains(&"dave@example.com".to_owned()),
        "destinataires des messages reçus exclus"
    );
    assert!(!all.iter().any(|a| a.contains("autre")), "autre compte");
    assert!(
        !all.iter().any(|a| a.contains("evil")),
        "indésirables et corbeille exclus"
    );
    // Recherche dans le nom.
    assert_eq!(
        addresses(store.suggest(account, "martin", 10).await?),
        ["alice@example.com"]
    );
    // Jokers LIKE pris littéralement.
    assert_eq!(
        addresses(store.suggest(account, "%x", 10).await?),
        ["100%x@example.com"]
    );
    assert!(store.suggest(account, "_lice", 10).await?.is_empty());
    assert!(store.suggest(account, "", 10).await?.is_empty());
    // Limites.
    assert_eq!(store.suggest(account, "example", 1).await?.len(), 1);
    assert!(store.suggest(account, "example", 0).await?.is_empty());
    assert!(store.suggest(account, "e", usize::MAX).await?.len() <= MAX_CONTACT_SUGGESTIONS);
    Ok(())
}

/// Faux en mémoire des brouillons et de la file d'envoi.
#[derive(Debug, Default)]
pub struct InMemoryComposeStore {
    state: Mutex<ComposeState>,
}

#[derive(Debug, Default)]
struct ComposeState {
    next: i64,
    drafts: BTreeMap<DraftId, StoredDraft>,
    trash: Vec<(AccountId, RemoteCopy)>,
    outbox: BTreeMap<OutboxId, OutboxItem>,
    /// Brouillons gardés des messages programmés.
    kept: BTreeMap<OutboxId, Draft>,
}

fn lock(m: &Mutex<ComposeState>) -> MutexGuard<'_, ComposeState> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ComposeState {
    fn next_id(&mut self) -> i64 {
        self.next += 1;
        self.next
    }

    fn delete_draft(&mut self, id: DraftId) -> Option<StoredDraft> {
        let removed = self.drafts.remove(&id)?;
        if let Some(copy) = removed.sync.remote.clone() {
            self.trash_insert(removed.draft.account, copy);
        }
        Some(removed)
    }

    fn trash_insert(&mut self, account: AccountId, copy: RemoteCopy) {
        let entry = (account, copy);
        if !self.trash.contains(&entry) {
            self.trash.push(entry);
        }
    }
}

impl DraftStore for InMemoryComposeStore {
    async fn save_draft(
        &self,
        id: Option<DraftId>,
        draft: &Draft,
        now: i64,
    ) -> Result<StoredDraft, StoreError> {
        let mut s = lock(&self.state);
        let (id, sync) = match id {
            None => {
                let raw = s.next_id();
                (
                    DraftId::new(raw).ok_or_else(|| fail("identifiant"))?,
                    DraftSync::default(),
                )
            }
            Some(id) => {
                let existing = s.drafts.get(&id).ok_or_else(|| fail("brouillon inconnu"))?;
                if existing.draft.account != draft.account {
                    return Err(fail("brouillon d'un autre compte"));
                }
                (id, existing.sync.clone())
            }
        };
        let stored = StoredDraft {
            id,
            draft: draft.clone(),
            sync: sync.edited(),
            updated_at: now,
        };
        s.drafts.insert(id, stored.clone());
        Ok(stored)
    }

    async fn draft(&self, id: DraftId) -> Result<Option<StoredDraft>, StoreError> {
        Ok(lock(&self.state).drafts.get(&id).cloned())
    }

    async fn drafts(&self, account: AccountId) -> Result<Vec<StoredDraft>, StoreError> {
        let mut list: Vec<StoredDraft> = lock(&self.state)
            .drafts
            .values()
            .filter(|d| d.draft.account == account)
            .cloned()
            .collect();
        list.sort_by_key(|d| std::cmp::Reverse((d.updated_at, d.id)));
        Ok(list)
    }

    async fn set_remote(
        &self,
        account: AccountId,
        id: DraftId,
        sync: DraftSync,
        replaced: Option<RemoteCopy>,
    ) -> Result<bool, StoreError> {
        let mut s = lock(&self.state);
        let exists = s
            .drafts
            .get(&id)
            .is_some_and(|d| d.draft.account == account);
        if !exists {
            // Brouillon disparu : sa nouvelle copie est à supprimer.
            for copy in sync.remote.into_iter().chain(replaced) {
                s.trash_insert(account, copy);
            }
            return Ok(false);
        }
        if let Some(stored) = s.drafts.get_mut(&id) {
            stored.sync.remote_revision = sync.remote_revision;
            stored.sync.remote = sync.remote;
            stored.sync.last_remote_save = sync.last_remote_save;
        }
        if let Some(old) = replaced {
            s.trash_insert(account, old);
        }
        Ok(true)
    }

    async fn delete_draft(&self, id: DraftId) -> Result<Option<StoredDraft>, StoreError> {
        Ok(lock(&self.state).delete_draft(id))
    }

    async fn remote_trash(&self, account: AccountId) -> Result<Vec<RemoteCopy>, StoreError> {
        Ok(lock(&self.state)
            .trash
            .iter()
            .filter(|(a, _)| *a == account)
            .map(|(_, c)| c.clone())
            .collect())
    }

    async fn forget_remote(&self, account: AccountId, copy: RemoteCopy) -> Result<(), StoreError> {
        lock(&self.state)
            .trash
            .retain(|(a, c)| !(*a == account && *c == copy));
        Ok(())
    }

    async fn forget_remote_copies(&self, account: AccountId) -> Result<(), StoreError> {
        let mut s = lock(&self.state);
        for draft in s.drafts.values_mut() {
            if draft.draft.account == account {
                draft.sync.remote = None;
                draft.sync.remote_revision = None;
                draft.sync.last_remote_save = None;
            }
        }
        s.trash.retain(|(a, _)| *a != account);
        Ok(())
    }
}

impl OutboxStore for InMemoryComposeStore {
    async fn enqueue(
        &self,
        account: AccountId,
        message: &OutgoingMessage,
        sent_copy: &[u8],
        subject: &str,
        draft: Option<DraftId>,
        now: i64,
    ) -> Result<OutboxId, StoreError> {
        let mut s = lock(&self.state);
        if let Some(draft) = draft {
            s.delete_draft(draft);
        }
        let id = OutboxId::new(s.next_id()).ok_or_else(|| fail("identifiant"))?;
        s.outbox.insert(
            id,
            OutboxItem {
                id,
                account,
                message: message.clone(),
                readable: true,
                sent_copy: sent_copy.to_vec(),
                subject: subject.to_owned(),
                entry: OutboxEntry::queued(now),
                queued_at: now,
            },
        );
        Ok(id)
    }

    async fn schedule(
        &self,
        account: AccountId,
        message: &OutgoingMessage,
        sent_copy: &[u8],
        subject: &str,
        draft: Option<DraftId>,
        content: &Draft,
        entry: OutboxEntry,
        now: i64,
    ) -> Result<OutboxId, StoreError> {
        let id = self
            .enqueue(account, message, sent_copy, subject, draft, now)
            .await?;
        let mut s = lock(&self.state);
        if let Some(item) = s.outbox.get_mut(&id) {
            item.entry = entry;
        }
        s.kept.insert(id, content.clone());
        Ok(id)
    }

    async fn unschedule(&self, id: OutboxId, now: i64) -> Result<Option<StoredDraft>, StoreError> {
        let mut s = lock(&self.state);
        let waiting = s
            .outbox
            .get(&id)
            .is_some_and(|i| matches!(i.entry.state, OutboxState::Queued { .. }));
        if !waiting || !s.kept.contains_key(&id) {
            return Ok(None);
        }
        s.outbox.remove(&id);
        let Some(draft) = s.kept.remove(&id) else {
            return Ok(None);
        };
        let raw = s.next_id();
        let draft_id = DraftId::new(raw).ok_or_else(|| fail("identifiant"))?;
        let stored = StoredDraft {
            id: draft_id,
            draft,
            sync: DraftSync::default().edited(),
            updated_at: now,
        };
        s.drafts.insert(draft_id, stored.clone());
        Ok(Some(stored))
    }

    async fn outbox(&self, account: AccountId) -> Result<Vec<OutboxItem>, StoreError> {
        Ok(lock(&self.state)
            .outbox
            .values()
            .filter(|i| i.account == account)
            .cloned()
            .map(|item| {
                let m = item.message;
                let (message, readable) =
                    OutgoingMessage::reread(Some(&m.from), Some(&m.recipients), Some(m.raw));
                OutboxItem {
                    message,
                    readable,
                    ..item
                }
            })
            .collect())
    }

    async fn transition(
        &self,
        id: OutboxId,
        from: OutboxEntry,
        to: OutboxEntry,
    ) -> Result<bool, StoreError> {
        let mut s = lock(&self.state);
        match s.outbox.get_mut(&id) {
            Some(item) if item.entry == from => {
                item.entry = to;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn remove(&self, id: OutboxId) -> Result<bool, StoreError> {
        Ok(lock(&self.state).outbox.remove(&id).is_some())
    }

    async fn remove_if(&self, id: OutboxId, entry: OutboxEntry) -> Result<bool, StoreError> {
        let mut s = lock(&self.state);
        if s.outbox.get(&id).is_none_or(|i| i.entry != entry) {
            return Ok(false);
        }
        Ok(s.outbox.remove(&id).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accounts() -> Result<(AccountId, AccountId), StoreError> {
        Ok((
            AccountId::new(1).map_err(|e| StoreError(e.to_string()))?,
            AccountId::new(2).map_err(|e| StoreError(e.to_string()))?,
        ))
    }

    #[tokio::test]
    async fn in_memory_store_passes_draft_contract() -> Result<(), StoreError> {
        let (a, b) = accounts()?;
        draft_store_contract(&InMemoryComposeStore::default(), a, b).await
    }

    #[tokio::test]
    async fn in_memory_store_forgets_remote_copies() -> Result<(), StoreError> {
        let (a, b) = accounts()?;
        forget_remote_copies_contract(&InMemoryComposeStore::default(), a, b).await
    }

    #[tokio::test]
    async fn in_memory_mail_store_passes_contact_contract() -> Result<(), StoreError> {
        let (a, b) = accounts()?;
        contact_query_contract(&crate::mail_contracts::InMemoryMailStore::default(), a, b).await
    }

    #[tokio::test]
    async fn in_memory_store_passes_outbox_contract() -> Result<(), StoreError> {
        let (a, b) = accounts()?;
        outbox_store_contract(&InMemoryComposeStore::default(), a, b).await
    }
}
