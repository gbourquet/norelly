//! Suite de contrat de [`PendingOpStore`] (file d'opérations et effets
//! locaux), exécutée contre le faux en mémoire et contre SQLite.

use norelly_domain::account::AccountId;
use norelly_domain::actions::{
    ActionFlag, Effect, FlagChange, LocalMessage, MessageAction, OpKind, PendingOp, QueueChange,
    resolve,
};
use norelly_domain::conversation::ConversationScope;
use norelly_domain::labels::{LabelRewrite, StoredLabel};
use norelly_domain::mailbox::{Flags, Keyword, MailboxRole};
use norelly_domain::ports::{
    ConversationQuery, FolderTreeQuery, LabelStore, MailStore, MessageId, MessageListQuery,
    PendingOpStore, StoreError, SyncBatch,
};
use norelly_domain::sender_auth::SenderAuth;
use norelly_domain::sync::FlagUpdate;

use crate::mail_contracts::{mailbox, sample_message, state, uid};

fn fail(what: &str) -> StoreError {
    StoreError(format!("contrat : {what}"))
}

async fn visible_ids<S: MessageListQuery>(
    store: &S,
    mailbox: norelly_domain::mailbox::MailboxId,
) -> Result<Vec<MessageId>, StoreError> {
    Ok(store
        .page(mailbox, None, 100)
        .await?
        .items
        .into_iter()
        .map(|i| i.id)
        .collect())
}

async fn flags_of<S: MessageListQuery>(
    store: &S,
    mailbox: norelly_domain::mailbox::MailboxId,
    id: MessageId,
) -> Result<Flags, StoreError> {
    store
        .page(mailbox, None, 100)
        .await?
        .items
        .into_iter()
        .find(|i| i.id == id)
        .map(|i| i.flags)
        .ok_or_else(|| fail("message absent de la liste"))
}

async fn target<S: PendingOpStore>(store: &S, id: MessageId) -> Result<LocalMessage, StoreError> {
    store
        .action_target(id)
        .await?
        .ok_or_else(|| fail("message visé introuvable"))
}

/// Enfile une seule opération.
async fn record_one<S: PendingOpStore>(
    store: &S,
    op: &PendingOp,
) -> Result<norelly_domain::ports::PendingOpId, StoreError> {
    match store.record_all(&[QueueChange::Push(op.clone())]).await?[..] {
        [id] => Ok(id),
        _ => Err(fail("une opération enfilée attendue")),
    }
}

fn mailbox_name(raw: &str) -> norelly_domain::mailbox::MailboxName {
    norelly_domain::mailbox::MailboxName::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

/// Contrat de [`PendingOpStore`] pour `account` (qui doit exister et
/// n'avoir aucune boîte) ; `other` : second compte (isolation).
pub async fn pending_op_store_contract<S>(
    store: &S,
    account: AccountId,
    other: AccountId,
) -> Result<(), StoreError>
where
    S: PendingOpStore + MailStore + MessageListQuery + FolderTreeQuery + ConversationQuery,
{
    let boxes = store
        .replace_mailboxes(
            account,
            &[
                mailbox("INBOX", MailboxRole::Inbox, true),
                mailbox("Corbeille", MailboxRole::Trash, true),
                mailbox("Projets", MailboxRole::Normal, true),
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
    let (inbox, trash, projets) = (id_of("INBOX")?, id_of("Corbeille")?, id_of("Projets")?);
    store
        .apply_sync(
            inbox,
            &SyncBatch {
                new: vec![sample_message(1, 1_000, false), {
                    let mut authenticated = sample_message(2, 2_000, false);
                    authenticated.meta.headers.sender_auth = SenderAuth::Pass;
                    authenticated
                }],
                state: state(7, 50, 3),
                ..SyncBatch::default()
            },
        )
        .await?;
    let ids = visible_ids(store, inbox).await?;
    let (m2, m1) = match ids.as_slice() {
        [a, b] => (*a, *b),
        _ => return Err(fail("deux messages attendus")),
    };

    // --- Message visé et dossiers ---
    let t1 = target(store, m1).await?;
    assert_eq!(t1.account, account);
    assert_eq!(t1.mailbox.id, inbox);
    assert_eq!(t1.mailbox.role, MailboxRole::Inbox);
    assert_eq!(t1.uid, uid(1));
    assert_eq!(t1.uid_validity.map(|v| v.get()), Some(7));
    assert_eq!(t1.highest_modseq.map(|m| m.get()), Some(50));
    assert!(!t1.flags.seen);
    let folders = store.action_folders(account).await?;
    assert_eq!(folders.len(), 3);
    assert!(store.action_folders(other).await?.is_empty());
    assert_eq!(
        store
            .action_target(MessageId::new(999_999).ok_or_else(|| fail("id"))?)
            .await?,
        None
    );

    // --- Drapeau : application optimiste ---
    let seen = Effect::SetFlag(FlagChange {
        flag: ActionFlag::Seen,
        value: true,
    });
    let op1 = PendingOp::new(&seen, &t1, 100).ok_or_else(|| fail("opération"))?;
    let id1 = record_one(store, &op1).await?;
    assert!(flags_of(store, inbox, m1).await?.seen, "lu tout de suite");
    let unread = |nodes: Vec<norelly_domain::ports::FolderNode>| {
        nodes
            .iter()
            .find(|n| n.id == inbox)
            .map(|n| (n.total, n.unread))
    };
    assert_eq!(unread(store.tree(account).await?), Some((2, 1)));

    // --- Déplacement vers la Corbeille : message masqué ---
    let t2 = target(store, m2).await?;
    let delete = resolve(&MessageAction::Delete, &t2.mailbox, &folders, None)
        .map_err(|e| fail(&e.to_string()))?;
    assert!(matches!(&delete, Effect::MoveTo(f) if f.id == trash));
    let op2 = PendingOp::new(&delete, &t2, 100).ok_or_else(|| fail("opération"))?;
    let id2 = record_one(store, &op2).await?;
    assert_eq!(visible_ids(store, inbox).await?, [m1], "masqué");
    assert_eq!(
        store.action_target(m2).await?,
        None,
        "plus visible pour une action"
    );
    assert_eq!(unread(store.tree(account).await?), Some((1, 0)));
    // Toujours connu de la synchronisation.
    assert_eq!(store.local_mailbox(inbox).await?.messages.len(), 2);
    // Copie provisoire visible tout de suite dans la Corbeille (liste,
    // compteurs), mais ignorée par la synchronisation et par les actions.
    let trash_page = store.page(trash, None, 10).await?;
    assert_eq!(
        trash_page.items.len(),
        1,
        "copie provisoire dans la destination"
    );
    assert_eq!(
        trash_page.items.first().map(|i| i.subject.as_str()),
        Some("Sujet 2")
    );
    let copy = trash_page
        .items
        .first()
        .map(|i| i.id)
        .ok_or_else(|| fail("copie"))?;
    // La copie garde le verdict d'authentification de son expéditeur.
    let copied = store
        .conversations(ConversationScope::Mailbox(trash), None, 10)
        .await?
        .items
        .first()
        .map(|c| c.id)
        .ok_or_else(|| fail("conversation de la copie"))?;
    let shown: Vec<SenderAuth> = store
        .conversation_messages(copied)
        .await?
        .iter()
        .map(|m| m.sender_auth)
        .collect();
    assert_eq!(shown, [SenderAuth::Pass], "verdict recopié");
    let trash_node = |nodes: Vec<norelly_domain::ports::FolderNode>| {
        nodes
            .iter()
            .find(|n| n.id == trash)
            .map(|n| (n.total, n.unread))
    };
    assert_eq!(trash_node(store.tree(account).await?), Some((1, 1)));
    assert!(
        store.local_mailbox(trash).await?.messages.is_empty(),
        "inconnue de la synchronisation"
    );
    assert!(store.missing_bodies(trash, 10).await?.is_empty());
    assert_eq!(
        store.action_target(copy).await?,
        None,
        "pas d'action sur une copie"
    );

    // --- File durable, dans l'ordre ---
    let pending = store.pending(account).await?;
    assert_eq!(
        pending.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [id1, id2]
    );
    assert_eq!(pending.first().map(|(_, op)| op), Some(&op1));
    assert_eq!(pending.get(1).map(|(_, op)| op), Some(&op2));
    assert!(matches!(
        pending.get(1).map(|(_, op)| &op.kind),
        Some(OpKind::Move { to }) if to.as_str() == "Corbeille"
    ));
    assert!(store.pending(other).await?.is_empty());

    // --- Écritures du rejeu au nom d'un autre compte : sans effet ---
    let before = store.pending(account).await?;
    assert_eq!(
        store.claim(other, id2).await?,
        None,
        "autre compte : pas de réservation"
    );
    assert!(
        !store.revert(other, id2).await?,
        "autre compte : pas d'abandon"
    );
    assert!(
        !store.complete(other, id1).await?,
        "autre compte : pas de retrait"
    );
    assert_eq!(store.pending(account).await?, before, "file intacte");
    assert_eq!(visible_ids(store, inbox).await?, [m1], "effet local intact");

    // --- La synchronisation rapporte l'état du serveur, puis réapplication ---
    store
        .apply_sync(
            inbox,
            &SyncBatch {
                flag_changes: vec![FlagUpdate {
                    uid: uid(1),
                    flags: Flags::default(),
                    modseq: None,
                }],
                state: state(7, 51, 3),
                ..SyncBatch::default()
            },
        )
        .await?;
    assert!(!flags_of(store, inbox, m1).await?.seen);
    // Limité à un dossier : seules les actions sur ses messages.
    store.reapply_mailbox(account, projets).await?;
    assert!(
        !flags_of(store, inbox, m1).await?.seen,
        "message d'un autre dossier non touché"
    );
    store.reapply_mailbox(account, inbox).await?;
    assert!(
        flags_of(store, inbox, m1).await?.seen,
        "effet réappliqué dans le dossier"
    );
    store
        .apply_sync(
            inbox,
            &SyncBatch {
                flag_changes: vec![FlagUpdate {
                    uid: uid(1),
                    flags: Flags::default(),
                    modseq: None,
                }],
                state: state(7, 51, 3),
                ..SyncBatch::default()
            },
        )
        .await?;
    store.reapply_mailbox(other, inbox).await?;
    assert!(
        !flags_of(store, inbox, m1).await?.seen,
        "actions d'un autre compte non touchées"
    );
    store.reapply(account).await?;
    assert!(flags_of(store, inbox, m1).await?.seen, "effet réappliqué");
    assert_eq!(visible_ids(store, inbox).await?, [m1], "toujours masqué");

    // --- Réservation par le rejeu : plus annulable par l'utilisateur ---
    assert_eq!(store.claim(account, id2).await?, Some(1));
    assert_eq!(
        store.claim(account, id2).await?,
        Some(2),
        "chaque essai compté"
    );
    assert!(
        !store.cancel(id2).await?,
        "réservée : trop tard pour annuler"
    );
    assert_eq!(visible_ids(store, inbox).await?, [m1], "toujours masqué");
    assert_eq!(
        store
            .claim(
                account,
                norelly_domain::ports::PendingOpId::new(999_999).ok_or_else(|| fail("id"))?
            )
            .await?,
        None
    );

    // --- Abandon par le rejeu : effet inversé, même réservée ---
    assert!(store.revert(account, id2).await?);
    assert!(!store.revert(account, id2).await?, "déjà retirée");
    assert_eq!(
        visible_ids(store, inbox).await?,
        [m2, m1],
        "de nouveau visible"
    );
    assert!(visible_ids(store, trash).await?.is_empty(), "copie retirée");

    // --- Rejeu réussi d'un déplacement : la copie reste jusqu'à la
    // synchronisation de la destination, puis la purge la retire ---
    let t2 = target(store, m2).await?;
    let op3 = PendingOp::new(&delete, &t2, 100).ok_or_else(|| fail("opération"))?;
    let id3 = record_one(store, &op3).await?;
    assert_eq!(visible_ids(store, trash).await?.len(), 1);
    assert_eq!(
        store.purge_placeholders(account, None).await?,
        0,
        "opération en file"
    );
    assert!(store.complete(account, id3).await?);
    assert_eq!(
        visible_ids(store, trash).await?.len(),
        1,
        "pas de trou avant la synchronisation"
    );
    store
        .apply_sync(
            trash,
            &SyncBatch {
                new: vec![sample_message(1, 2_000, false)],
                state: state(11, 3, 2),
                ..SyncBatch::default()
            },
        )
        .await?;
    assert_eq!(
        store.purge_placeholders(other, None).await?,
        0,
        "autre compte"
    );
    assert_eq!(
        store.purge_placeholders(account, Some(inbox)).await?,
        0,
        "autre dossier"
    );
    assert_eq!(store.purge_placeholders(account, Some(trash)).await?, 1);
    assert_eq!(
        visible_ids(store, trash).await?.len(),
        1,
        "le vrai message, sans doublon"
    );
    // Corbeille vidée pour la suite du contrat.
    store
        .apply_sync(
            trash,
            &SyncBatch {
                reset: true,
                state: state(11, 4, 2),
                ..SyncBatch::default()
            },
        )
        .await?;

    // --- Rejeu réussi : retirée, effet conservé ---
    assert!(store.complete(account, id1).await?);
    assert!(!store.complete(account, id1).await?);
    assert!(store.pending(account).await?.is_empty());
    assert!(flags_of(store, inbox, m1).await?.seen);

    // --- Membres d'une conversation : exemplaires compris, masqués exclus ---
    // Copie du message 1 dans « Projets » (même Message-ID).
    store
        .apply_sync(
            projets,
            &SyncBatch {
                new: vec![sample_message(1, 1_000, true)],
                state: state(9, 5, 2),
                ..SyncBatch::default()
            },
        )
        .await?;
    let conversation = store
        .conversations(ConversationScope::Mailbox(inbox), None, 10)
        .await?
        .items
        .into_iter()
        .find(|c| c.subject == "Sujet 1")
        .map(|c| c.id)
        .ok_or_else(|| fail("conversation du message 1"))?;
    let members = store.conversation_members(conversation).await?;
    assert_eq!(
        members.iter().map(|m| m.mailbox).collect::<Vec<_>>().len(),
        2,
        "les deux exemplaires : {members:?}"
    );
    assert!(
        members
            .iter()
            .any(|m| m.mailbox == projets && m.role == MailboxRole::Normal)
    );
    assert!(members.iter().any(|m| m.id == m1 && m.flags.seen));
    assert!(
        members
            .iter()
            .all(|m| m.message_id.as_deref() == Some("m1@example.com")),
        "Message-ID des exemplaires : {members:?}"
    );
    let t1 = target(store, m1).await?;
    let hide = Effect::MoveTo(norelly_domain::actions::FolderRef {
        id: trash,
        name: norelly_domain::mailbox::MailboxName::parse("Corbeille").map_err(|_| fail("nom"))?,
        role: MailboxRole::Trash,
        selectable: true,
        keywords: norelly_domain::labels::KeywordPermission::Unknown,
    });
    let op = PendingOp::new(&hide, &t1, 100).ok_or_else(|| fail("opération"))?;
    let hidden = record_one(store, &op).await?;
    assert_eq!(
        store.conversation_members(conversation).await?.len(),
        1,
        "masqué exclu"
    );
    assert!(store.cancel(hidden).await?, "non réservée : annulable");
    assert!(!store.cancel(hidden).await?, "déjà annulée");
    assert_eq!(
        store.conversation_members(conversation).await?.len(),
        2,
        "de nouveau visible"
    );

    // --- Lot de changements : fusion et ajout en une seule transaction ---
    let unseen = Effect::SetFlag(FlagChange {
        flag: ActionFlag::Seen,
        value: false,
    });
    let op_a =
        PendingOp::new(&unseen, &target(store, m1).await?, 100).ok_or_else(|| fail("opération"))?;
    let id_a = record_one(store, &op_a).await?;
    assert!(!flags_of(store, inbox, m1).await?.seen);
    let op_b =
        PendingOp::new(&seen, &target(store, m1).await?, 100).ok_or_else(|| fail("opération"))?;
    let op_c =
        PendingOp::new(&delete, &target(store, m1).await?, 100).ok_or_else(|| fail("opération"))?;
    let ids = store
        .record_all(&[
            QueueChange::CancelOrPush {
                existing: id_a,
                op: op_b,
            },
            QueueChange::Push(op_c.clone()),
        ])
        .await?;
    let [id_c] = ids[..] else {
        return Err(fail("seul le déplacement est enfilé"));
    };
    assert_eq!(store.pending(account).await?, vec![(id_c, op_c)]);
    assert!(
        visible_ids(store, inbox).await?.is_empty(),
        "déplacement appliqué"
    );
    assert!(store.revert(account, id_c).await?);
    assert!(flags_of(store, inbox, m1).await?.seen, "fusion : annulée");
    // Opération réservée par le rejeu : trop tard, la nouvelle est enfilée.
    let op_d =
        PendingOp::new(&unseen, &target(store, m1).await?, 100).ok_or_else(|| fail("opération"))?;
    let id_d = record_one(store, &op_d).await?;
    assert_eq!(store.claim(account, id_d).await?, Some(1));
    let op_e =
        PendingOp::new(&seen, &target(store, m1).await?, 100).ok_or_else(|| fail("opération"))?;
    let ids = store
        .record_all(&[QueueChange::CancelOrPush {
            existing: id_d,
            op: op_e.clone(),
        }])
        .await?;
    let [id_e] = ids[..] else {
        return Err(fail("réservée : la nouvelle est enfilée"));
    };
    assert_eq!(
        store.pending(account).await?,
        vec![(id_d, op_d), (id_e, op_e)]
    );
    assert!(flags_of(store, inbox, m1).await?.seen);
    assert!(store.record_all(&[]).await?.is_empty());
    assert!(store.revert(account, id_e).await? && store.revert(account, id_d).await?);
    assert!(store.pending(account).await?.is_empty());

    // --- Dossier renommé sur le serveur : boîtes et file suivent d'un bloc ---
    let renamed = store
        .replace_mailboxes(
            account,
            &[
                mailbox("INBOX", MailboxRole::Inbox, true),
                mailbox("Corbeille", MailboxRole::Trash, true),
                mailbox("Projets", MailboxRole::Normal, true),
                mailbox("Projets/Sous", MailboxRole::Normal, true),
                // Périmée : le serveur va attribuer ce nom à « Projets ».
                mailbox("Chantiers", MailboxRole::Normal, true),
            ],
        )
        .await?;
    let sous = renamed
        .iter()
        .find(|m| m.mailbox.name.as_str() == "Projets/Sous")
        .map(|m| m.id)
        .ok_or_else(|| fail("Projets/Sous"))?;
    let folders = store.action_folders(account).await?;
    let to_sous = Effect::MoveTo(
        folders
            .iter()
            .find(|f| f.id == sous)
            .cloned()
            .ok_or_else(|| fail("dossier Projets/Sous"))?,
    );
    let in_projets = *visible_ids(store, projets)
        .await?
        .first()
        .ok_or_else(|| fail("message de Projets"))?;
    let to_trash = Effect::MoveTo(
        folders
            .iter()
            .find(|f| f.id == trash)
            .cloned()
            .ok_or_else(|| fail("dossier Corbeille"))?,
    );
    // Second compte : un dossier homonyme et une opération qui le vise.
    let other_boxes = store
        .replace_mailboxes(other, &[mailbox("Projets", MailboxRole::Normal, true)])
        .await?;
    let other_projets = other_boxes
        .first()
        .map(|m| m.id)
        .ok_or_else(|| fail("Projets de l'autre compte"))?;
    store
        .apply_sync(
            other_projets,
            &SyncBatch {
                new: vec![sample_message(1, 1_000, false)],
                state: state(3, 2, 2),
                ..SyncBatch::default()
            },
        )
        .await?;
    let foreign = *visible_ids(store, other_projets)
        .await?
        .first()
        .ok_or_else(|| fail("message de l'autre compte"))?;
    let op_foreign = PendingOp::new(&seen, &target(store, foreign).await?, 100)
        .ok_or_else(|| fail("opération"))?;
    let id_foreign = record_one(store, &op_foreign).await?;
    // Fusion avec l'opération d'un autre compte : refusée, la nouvelle est
    // enfilée et l'autre compte n'est pas touché.
    let op_unseen = PendingOp::new(&unseen, &target(store, in_projets).await?, 100)
        .ok_or_else(|| fail("opération"))?;
    let merged = store
        .record_all(&[QueueChange::CancelOrPush {
            existing: id_foreign,
            op: op_unseen,
        }])
        .await?;
    let [id_unseen] = merged[..] else {
        return Err(fail("autre compte : la nouvelle opération est enfilée"));
    };
    assert_eq!(
        store.pending(other).await?,
        vec![(id_foreign, op_foreign.clone())],
        "opération de l'autre compte non annulée"
    );
    assert!(store.revert(account, id_unseen).await?);

    // Destination renommée (depuis INBOX), et source renommée (vers la
    // Corbeille, destination inchangée).
    let op_into = PendingOp::new(&to_sous, &target(store, m1).await?, 100)
        .ok_or_else(|| fail("opération"))?;
    let op_out = PendingOp::new(&to_trash, &target(store, in_projets).await?, 100)
        .ok_or_else(|| fail("opération"))?;
    let id_into = record_one(store, &op_into).await?;
    let id_out = record_one(store, &op_out).await?;
    // Action sur un message de la boîte périmée : abandonnée au renommage,
    // elle ne vise pas la boîte qui prend ce nom.
    let stale = renamed
        .iter()
        .find(|m| m.mailbox.name.as_str() == "Chantiers")
        .map(|m| m.id)
        .ok_or_else(|| fail("Chantiers"))?;
    store
        .apply_sync(
            stale,
            &SyncBatch {
                new: vec![sample_message(1, 1_000, false)],
                state: state(77, 2, 2),
                ..SyncBatch::default()
            },
        )
        .await?;
    let in_stale = *visible_ids(store, stale)
        .await?
        .first()
        .ok_or_else(|| fail("message périmé"))?;
    let op_stale = PendingOp::new(&seen, &target(store, in_stale).await?, 100)
        .ok_or_else(|| fail("opération"))?;
    record_one(store, &op_stale).await?;
    assert_eq!(
        store
            .rename_mailboxes(
                account,
                &mailbox_name("Projets"),
                &mailbox_name("Chantiers")
            )
            .await?,
        2
    );
    assert_eq!(
        store
            .pending(account)
            .await?
            .iter()
            .map(|(id, op)| (*id, op.mailbox.as_str(), op.kind.clone()))
            .collect::<Vec<_>>(),
        [
            (
                id_into,
                "INBOX",
                OpKind::Move {
                    to: mailbox_name("Chantiers/Sous")
                }
            ),
            (
                id_out,
                "Chantiers",
                OpKind::Move {
                    to: mailbox_name("Corbeille")
                }
            ),
        ],
        "source et destination suivent le nouveau nom, et seulement elles"
    );
    assert_eq!(
        store.pending(other).await?,
        vec![(id_foreign, op_foreign)],
        "file de l'autre compte intacte"
    );
    assert_eq!(
        visible_ids(store, sous).await?.len(),
        1,
        "copie provisoire toujours visible dans la destination renommée"
    );
    assert!(
        store
            .action_folders(account)
            .await?
            .iter()
            .any(|f| f.id == projets && f.name.as_str() == "Chantiers"),
        "une nouvelle action vise le nouveau nom"
    );
    for id in [id_out, id_into] {
        assert!(store.revert(account, id).await?);
    }
    assert!(store.revert(other, id_foreign).await?);
    assert_eq!(
        target(store, in_projets).await?.mailbox.name.as_str(),
        "Chantiers",
        "message de nouveau visible, sous le nouveau nom"
    );

    // --- Dossier de repli d'« archiver » ---
    assert_eq!(store.archive_fallback(account).await?, None);
    store.set_archive_fallback(account, Some(projets)).await?;
    assert_eq!(store.archive_fallback(account).await?, Some(projets));
    assert!(
        store
            .set_archive_fallback(other, Some(projets))
            .await
            .is_err(),
        "dossier d'un autre compte refusé"
    );
    store.set_archive_fallback(account, None).await?;
    assert_eq!(store.archive_fallback(account).await?, None);
    Ok(())
}

/// Contrat de [`MailStore::forget_account_mail`] pour `account` (qui doit
/// exister et n'avoir aucune boîte) ; `other` : second compte, intact.
pub async fn forget_account_mail_contract<S>(
    store: &S,
    account: AccountId,
    other: AccountId,
) -> Result<(), StoreError>
where
    S: PendingOpStore
        + MailStore
        + LabelStore
        + MessageListQuery
        + FolderTreeQuery
        + ConversationQuery,
{
    let keyword = |raw: &str| Keyword::parse(raw).ok_or_else(|| fail("mot-clé"));
    let mut inboxes = Vec::new();
    for owner in [account, other] {
        let boxes = store
            .replace_mailboxes(
                owner,
                &[
                    mailbox("INBOX", MailboxRole::Inbox, true),
                    mailbox("Archives", MailboxRole::Archive, true),
                ],
            )
            .await?;
        let inbox = boxes
            .iter()
            .find(|m| m.mailbox.name.as_str() == "INBOX")
            .map(|m| m.id)
            .ok_or_else(|| fail("INBOX"))?;
        let archives = boxes
            .iter()
            .find(|m| m.mailbox.name.as_str() == "Archives")
            .map(|m| m.id)
            .ok_or_else(|| fail("Archives"))?;
        store
            .apply_sync(
                inbox,
                &SyncBatch {
                    new: vec![
                        sample_message(1, 1_000, false),
                        sample_message(2, 2_000, false),
                    ],
                    state: state(7, 50, 3),
                    ..SyncBatch::default()
                },
            )
            .await?;
        store.set_archive_fallback(owner, Some(archives)).await?;
        let message = visible_ids(store, inbox)
            .await?
            .first()
            .copied()
            .ok_or_else(|| fail("message"))?;
        let seen = Effect::SetFlag(FlagChange {
            flag: ActionFlag::Seen,
            value: true,
        });
        let op = PendingOp::new(&seen, &target(store, message).await?, 100)
            .ok_or_else(|| fail("opération"))?;
        record_one(store, &op).await?;
        store
            .save_label(
                owner,
                &StoredLabel {
                    keyword: keyword("Projet")?,
                    color: None,
                    hidden: false,
                },
            )
            .await?;
        store
            .record_rewrite(
                owner,
                &LabelRewrite {
                    from: keyword("Vieux")?,
                    to: None,
                },
            )
            .await?;
        inboxes.push(inbox);
    }

    // Action préparée avant l'oubli (message lu), enregistrée après.
    let first_inbox = inboxes.first().copied().ok_or_else(|| fail("INBOX"))?;
    let late_target = target(
        store,
        visible_ids(store, first_inbox)
            .await?
            .first()
            .copied()
            .ok_or_else(|| fail("message"))?,
    )
    .await?;
    let late = PendingOp::new(
        &Effect::SetFlag(FlagChange {
            flag: ActionFlag::Flagged,
            value: true,
        }),
        &late_target,
        100,
    )
    .ok_or_else(|| fail("opération"))?;

    store.forget_account_mail(account).await?;

    // Son message n'existe plus : elle est ignorée, jamais rejouée sur une
    // autre boîte.
    assert!(
        store
            .record_all(&[QueueChange::Push(late)])
            .await?
            .is_empty()
    );

    // Le compte n'a plus ni dossier, ni message, ni conversation, ni
    // opération en attente : la synchronisation suivante repart de zéro.
    assert!(store.tree(account).await?.is_empty());
    assert!(store.action_folders(account).await?.is_empty());
    assert!(store.pending(account).await?.is_empty());
    assert!(store.label_rewrites(account).await?.is_empty());
    assert_eq!(store.archive_fallback(account).await?, None);
    let inbox = inboxes.first().copied().ok_or_else(|| fail("INBOX"))?;
    assert!(store.local_mailbox(inbox).await?.messages.is_empty());
    assert!(
        store
            .conversations(ConversationScope::Unified(MailboxRole::Inbox), None, 10)
            .await?
            .items
            .iter()
            .all(|c| c.account != account),
        "conversations du compte oubliées"
    );
    // Les étiquettes (nom, couleur) sont des réglages : gardées.
    assert_eq!(store.stored_labels(account).await?.len(), 1);

    // L'autre compte est intact.
    let other_inbox = inboxes.get(1).copied().ok_or_else(|| fail("INBOX"))?;
    assert_eq!(store.tree(other).await?.len(), 2);
    assert_eq!(store.local_mailbox(other_inbox).await?.messages.len(), 2);
    assert_eq!(store.pending(other).await?.len(), 1);
    assert_eq!(store.label_rewrites(other).await?.len(), 1);
    assert!(store.archive_fallback(other).await?.is_some());
    assert!(
        store
            .conversations(ConversationScope::Unified(MailboxRole::Inbox), None, 10)
            .await?
            .items
            .iter()
            .any(|c| c.account == other)
    );

    // Les boîtes reviennent comme au premier jour.
    let again = store
        .replace_mailboxes(account, &[mailbox("INBOX", MailboxRole::Inbox, true)])
        .await?;
    let fresh = again.first().map(|m| m.id).ok_or_else(|| fail("INBOX"))?;
    assert_eq!(store.local_mailbox(fresh).await?, Default::default());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail_contracts::InMemoryMailStore;

    #[tokio::test]
    async fn in_memory_store_passes_pending_op_contract() -> Result<(), StoreError> {
        let (a, b) = (
            AccountId::new(1).map_err(|e| StoreError(e.to_string()))?,
            AccountId::new(2).map_err(|e| StoreError(e.to_string()))?,
        );
        pending_op_store_contract(&InMemoryMailStore::default(), a, b).await
    }

    #[tokio::test]
    async fn in_memory_store_forgets_the_mail_of_an_account() -> Result<(), StoreError> {
        let (a, b) = (
            AccountId::new(1).map_err(|e| StoreError(e.to_string()))?,
            AccountId::new(2).map_err(|e| StoreError(e.to_string()))?,
        );
        forget_account_mail_contract(&InMemoryMailStore::default(), a, b).await
    }
}
