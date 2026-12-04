use norelly_domain::account::AccountId;
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::mailbox::{Flags, MailboxRole, MessageHeaders, MessageMeta, Uid};
use norelly_domain::ports::{MailStore, StoredMessage, SyncBatch};
use norelly_domain::sync::MailboxSyncState;
use norelly_render::compose::MimeComposer;
use norelly_test_support::mail_contracts::{InMemoryBlobStore, InMemoryMailStore, mailbox};

use super::*;

const HEADER: &str = "From: Alice <alice@example.com>\r\n\
To: Moi <moi@example.com>\r\n\
Subject: Re: TR: Déjeuner jeudi\r\n\
Message-ID: <dej.1@example.com>\r\n\
Date: Mon, 2 Jun 2025 10:00:00 +0200\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n";

const TEXT: &str = "Bonjour,\r\n\r\nOn se retrouve jeudi midi ?\r\n";

fn account() -> AccountId {
    AccountId::new(1).unwrap_or_else(|_| panic!("compte"))
}

pub(crate) struct World {
    pub(crate) mail: InMemoryMailStore,
    pub(crate) blobs: InMemoryBlobStore,
}

impl World {
    async fn blob(&self, bytes: &str) -> norelly_domain::ports::BlobId {
        self.blobs
            .put(account(), bytes.as_bytes().to_vec())
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }
}

/// Le message rangé dans la boîte de réception, avec pour corps local le
/// message complet (`Some(true)`), ses en-têtes seuls (`Some(false)`) ou
/// rien (`None` : pas encore téléchargé).
pub(crate) async fn world(full_body: Option<bool>) -> (World, MessageId) {
    let w = World {
        mail: InMemoryMailStore::default(),
        blobs: InMemoryBlobStore::default(),
    };
    let boxes = w
        .mail
        .replace_mailboxes(account(), &[mailbox("INBOX", MailboxRole::Inbox, true)])
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let body = match full_body {
        Some(true) => StoredBody::Full(w.blob(&format!("{HEADER}{TEXT}")).await),
        Some(false) => StoredBody::Partial {
            header: w.blob(HEADER).await,
            parts: vec![],
            deferred: vec![],
        },
        None => StoredBody::Missing,
    };
    let message = StoredMessage {
        meta: MessageMeta {
            uid: Uid::new(1).unwrap_or_else(|| panic!("uid")),
            flags: Flags::default(),
            modseq: None,
            internal_date: 100,
            size: 300,
            headers: MessageHeaders {
                subject: "Re: TR: Déjeuner jeudi".to_owned(),
                message_id: Some("dej.1@example.com".to_owned()),
                ..MessageHeaders::default()
            },
            structure: None,
            gmail_id: None,
        },
        body,
    };
    w.mail
        .apply_sync(
            boxes[0].id,
            &SyncBatch {
                reset: false,
                removed: vec![],
                flag_changes: vec![],
                new: vec![message],
                state: MailboxSyncState::default(),
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let id = w
        .mail
        .find_message(account(), "dej.1@example.com")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("message rangé"))
        .id;
    (w, id)
}

async fn prepare(w: &World, message: MessageId) -> Result<MailEventPrefill, FromMailFailure> {
    PrepareEventFromMail {
        locator: &w.mail,
        blobs: &w.blobs,
        composer: &MimeComposer,
    }
    .execute(message, "De Alice, le 2 juin :")
    .await
}

#[tokio::test]
async fn prerempli_d_apres_le_message_complet() {
    let (w, message) = world(Some(true)).await;
    let prefill = prepare(&w, message).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(prefill.title, "Déjeuner jeudi");
    assert_eq!(
        prefill.description,
        "De Alice, le 2 juin :\n> Bonjour,\n>\n> On se retrouve jeudi midi ?"
    );
    assert_eq!(
        prefill.link,
        Some(MailLink::new(account(), "dej.1@example.com").unwrap_or_else(|e| panic!("{e}")))
    );
}

#[tokio::test]
async fn corps_partiel_sans_citation() {
    let (w, message) = world(Some(false)).await;
    let prefill = prepare(&w, message).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(prefill.title, "Déjeuner jeudi");
    assert_eq!(prefill.description, "De Alice, le 2 juin :");
    assert!(prefill.link.is_some());
}

#[tokio::test]
async fn message_absent_ou_pas_encore_telecharge() {
    let (w, message) = world(None).await;
    assert_eq!(prepare(&w, message).await, Err(FromMailFailure::NotFound));
    let unknown = MessageId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(prepare(&w, unknown).await, Err(FromMailFailure::NotFound));
}
