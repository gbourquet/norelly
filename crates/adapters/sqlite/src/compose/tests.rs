use norelly_domain::ports::AccountRepository;
use norelly_test_support::compose_contracts::{
    contact_query_contract, draft_store_contract, forget_remote_copies_contract,
    outbox_store_contract,
};
use norelly_test_support::contracts::sample_account;

use super::*;
use crate::SqliteAccountRepository;

async fn setup() -> Result<(SqliteComposeStore, Database, AccountId, AccountId), StoreError> {
    let db = Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
        .map_err(|e| StoreError(e.to_string()))?;
    let repo = SqliteAccountRepository::new(db.clone());
    let a = repo
        .insert(&sample_account("alice@example.com", false))
        .await
        .map_err(|e| StoreError(e.to_string()))?;
    let b = repo
        .insert(&sample_account("bob@example.com", false))
        .await
        .map_err(|e| StoreError(e.to_string()))?;
    Ok((SqliteComposeStore::new(db.clone()), db, a.id(), b.id()))
}

#[tokio::test]
async fn drafts_pass_contract() -> Result<(), StoreError> {
    let (store, db, a, b) = setup().await?;
    draft_store_contract(&store, a, b).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn forgetting_remote_copies_passes_contract() -> Result<(), StoreError> {
    let (store, db, a, b) = setup().await?;
    forget_remote_copies_contract(&store, a, b).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn outbox_passes_contract() -> Result<(), StoreError> {
    let (store, db, a, b) = setup().await?;
    outbox_store_contract(&store, a, b).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn contacts_pass_contract() -> Result<(), StoreError> {
    let (_, db, a, b) = setup().await?;
    contact_query_contract(&SqliteMailStore::new(db), a, b).await
}

/// Brouillon modifié à la main dans la base (sujet avec un saut de ligne,
/// injection d'en-tête) : relu comme une donnée corrompue, jamais accepté.
#[tokio::test]
async fn hand_modified_draft_is_revalidated_on_read() -> Result<(), StoreError> {
    let (store, db, a, _) = setup().await?;
    let mut draft = Draft::empty(a);
    draft.subject = "Bonjour".into();
    let stored = store.save_draft(None, &draft, 100).await?;
    assert!(store.draft(stored.id).await?.is_some());
    db.write_for_tests(
        "UPDATE drafts SET content = json_set(content, '$.subject', 'a' || char(13, 10) || 'Bcc: x@y')",
    )
    .await?;
    assert!(
        store.draft(stored.id).await.is_err(),
        "brouillon relu sans revalidation"
    );
    assert!(store.drafts(a).await.is_err());
    Ok(())
}

fn outgoing(from: &str, recipients: &[&str]) -> OutgoingMessage {
    OutgoingMessage {
        from: from.into(),
        recipients: recipients.iter().map(|r| (*r).to_owned()).collect(),
        raw: b"Subject: x\r\n\r\ncorps".to_vec(),
    }
}

/// Adresses de la file d'envoi modifiées à la main dans la base (saut de
/// ligne qui injecterait une commande SMTP, caractère de mise en forme,
/// JSON rompu, texte qui n'est pas de l'UTF-8) : jamais transmises au
/// transport. Le message est relu sans adresses, dans son état réel, et peut
/// être retiré ; les autres messages du compte restent à envoyer.
#[tokio::test]
async fn hand_modified_outbox_addresses_only_affect_their_message() -> Result<(), StoreError> {
    let tampered = [
        "UPDATE outbox SET recipients = json_array('a@b.fr>' || char(13, 10) || 'RCPT TO:<x@y.fr') WHERE id = 1",
        "UPDATE outbox SET recipients = json_array('bob@example.com', 'a' || char(0) || '@b.fr') WHERE id = 1",
        "UPDATE outbox SET recipients = '[\"bob@example.com' WHERE id = 1",
        "UPDATE outbox SET envelope_from = 'a@b.fr' || char(10) || 'DATA' WHERE id = 1",
        "UPDATE outbox SET envelope_from = 'a' || char(8238) || 'b@b.fr' WHERE id = 1",
        "UPDATE outbox SET envelope_from = x'ff' WHERE id = 1",
        "UPDATE outbox SET envelope_from = CAST(x'61ff40622e6672' AS TEXT) WHERE id = 1",
        "UPDATE outbox SET recipients = x'ff' WHERE id = 1",
        "UPDATE outbox SET recipients = '[]' WHERE id = 1",
        "UPDATE outbox SET raw = 'texte' WHERE id = 1",
        "UPDATE outbox SET raw = x'' WHERE id = 1",
    ];
    for update in tampered {
        let (store, db, a, _) = setup().await?;
        let message = outgoing("alice@example.com", &["bob@example.com"]);
        let trapped = store
            .enqueue(a, &message, b"copie", "Piégé", None, 100)
            .await?;
        let healthy = store
            .enqueue(a, &message, b"copie", "Sain", None, 100)
            .await?;
        assert_eq!(trapped.get(), 1);
        db.write_for_tests(update).await?;

        let items = store.outbox(a).await.unwrap_or_default();
        assert_eq!(
            items.iter().map(|i| i.id).collect::<Vec<_>>(),
            [trapped, healthy],
            "file bloquée : {update}"
        );
        assert!(!items[0].readable, "{update}");
        assert_eq!(items[0].entry, OutboxEntry::queued(100), "état réel");
        assert_eq!(items[0].message.from, "");
        assert!(items[0].message.recipients.is_empty());
        assert_eq!(items[0].subject, "Piégé");
        assert!(items[1].readable);
        assert_eq!(items[1].message, message);
        assert_eq!(items[1].entry, OutboxEntry::queued(100));

        assert!(store.remove(trapped).await?);
        assert_eq!(store.outbox(a).await?.len(), 1);
    }
    Ok(())
}

/// Sujet, copie ou date de mise en file altérés : le message reste lisible et
/// n'empêche pas de lire les autres.
#[tokio::test]
async fn hand_modified_outbox_details_do_not_block_the_queue() -> Result<(), StoreError> {
    let (store, db, a, _) = setup().await?;
    let message = outgoing("alice@example.com", &["bob@example.com"]);
    for subject in ["Altéré", "Sain"] {
        store
            .enqueue(a, &message, b"copie", subject, None, 100)
            .await?;
    }
    db.write_for_tests(
        "UPDATE outbox SET subject = x'ff', sent_copy = 'texte', queued_at = 'hier' WHERE id = 1",
    )
    .await?;
    let items = store.outbox(a).await.unwrap_or_default();
    assert_eq!(items.len(), 2, "file bloquée");
    assert!(items[0].readable);
    assert_eq!(items[0].message, message);
    assert_eq!((items[0].subject.as_str(), items[0].queued_at), ("", 0));
    assert!(items[0].sent_copy.is_empty());
    assert_eq!(items[1].subject, "Sain");
    Ok(())
}

/// Les adresses sont stockées telles quelles, comme des données liées :
/// une charge d'injection SQL ne change ni les colonnes ni la base.
#[tokio::test]
async fn hostile_outbox_addresses_are_stored_as_plain_data() -> Result<(), StoreError> {
    let payloads = [
        "'); DROP TABLE messages; --",
        "\" OR 1=1 --",
        "x' || (SELECT group_concat(sql) FROM sqlite_schema) || '",
        "'; ATTACH DATABASE '/tmp/pwn.db' AS pwn; CREATE TABLE pwn.t(x); --",
        "Robert'); DELETE FROM accounts; UPDATE mailboxes SET role='inbox'; --",
        "'; PRAGMA writable_schema = 1; --",
        "\\'; SELECT load_extension('evil'); --",
        "\"},{\"name\":\"injecté\",\"address\":\"pirate@example.com\"}]",
    ];
    let (store, db, a, _) = setup().await?;
    let schema = db.schema().await?;
    store
        .enqueue(
            a,
            &outgoing(payloads[0], &payloads),
            b"copie",
            "x",
            None,
            100,
        )
        .await?;
    let (from, recipients) = db
        .read_for_tests(|c| {
            c.query_row("SELECT envelope_from, recipients FROM outbox", [], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(store_error)
        })
        .await?;
    assert_eq!(from, payloads[0]);
    assert_eq!(db.schema().await?, schema);
    let recipients: Vec<String> =
        serde_json::from_str(&recipients).map_err(|e| StoreError(e.to_string()))?;
    assert_eq!(recipients, payloads);
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}
