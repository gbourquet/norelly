//! Message piégé contre la base : des charges d'injection SQL (et de
//! rupture du JSON stocké) dans tous les champs qu'un expéditeur ou un
//! serveur contrôle (sujet, expéditeur, destinataires, Message-ID,
//! références, mots-clés, nom de boîte, corps, nom de pièce jointe)
//! traversent toute la chaîne
//! réelle : faux serveur IMAP, `mail-parser`, domaine, SQLite sur disque,
//! fichiers ; puis dans tous les champs d'une fiche du carnet, comme filtre
//! et comme saisie d'un destinataire, et dans un fichier de contacts
//! importé (lecture, plan, import en une transaction, complément), dont les
//! étiquettes d'adresse et de téléphone d'un export Google, des adresses
//! dont la partie locale contient `'` et les listes de diffusion d'un vCard
//! (nom, description, membres désignés par identifiant et par `mailto:`,
//! complément, export puis relecture en vCard et LDIF) ; enfin du sujet,
//! du corps et du Message-ID d'un mail jusqu'à l'agenda (événement créé
//! depuis le mail, puis cherché), et des invitations reçues par mail
//! (`UID`, noms, commentaires et propriétés inconnues d'une invitation,
//! d'une réponse, d'une proposition d'horaire) jusqu'à l'agenda et à leur
//! carte, et d'un fichier d'agenda joint à un mail (`UID`, nom de fichier,
//! titres, textes, propriétés `X-`) importé dans un nouvel agenda puis
//! réimporté ; enfin d'un abonnement à un agenda par lien (lien, nom,
//! validateurs, causes d'échec, événements du flux), et d'un agenda en
//! ligne CalDAV (adresses des agendas et des objets, ETag, `getctag`,
//! jetons de synchronisation, `UID`, noms d'agenda, boîte de réception
//! d'agenda, `calendar-user-address-set`, agenda partagé accepté) ; enfin
//! des tâches : fichier de tâches importé (`UID`, titres, notes, parente,
//! propriétés `X-`, rappels, nom de liste) jusqu'aux rappels, au plan des
//! sous-tâches, à l'export et à la suppression, tâche créée depuis un mail,
//! et listes de tâches d'un agenda en ligne (adresses, ETag, `getctag`,
//! jetons, `UID`, noms de liste, tâches). Elles doivent être
//! stockées comme de
//! simples données : schéma inchangé, base intègre, aucune autre ligne touchée, valeurs relues à
//! l'identique (une fois assainies pour l'affichage).
//!
//! Sans Docker : exécuté avec les tests unitaires (`cargo nextest run`).

mod common;

use common::local;
use norelly_application::actions::{PerformAction, ReplayActions};
use norelly_application::compose::{PrepareReply, QueueMessage};
use norelly_application::sync::SyncAccount;
use norelly_domain::actions::{MessageAction, OpKind};
use norelly_domain::address::EmailAddress;
use norelly_domain::compose::ReplyKind;
use norelly_domain::compose::draft::{Draft, Recipient, RemoteCopy};
use norelly_domain::compose::outbox::OutboxEntry;
use norelly_domain::conversation::ConversationScope;
use norelly_domain::fetch_policy::FetchPolicy;
use norelly_domain::mailbox::{Flags, Keyword, header_text};
use norelly_domain::mailbox::{MailboxName, MailboxRole, RemoteMailbox, Uid, UidValidity};
use norelly_domain::ports::{
    AccountRepository, BlobStore, ConversationQuery, DraftStore, FolderTreeQuery, MailStore,
    MessageListQuery, OutboxStore, OutgoingMessage, PageSize, PendingOpStore, ReadingPreferences,
    RemoteMailboxSession, StoredBody,
};
use norelly_domain::ports::{SearchIndex, SearchRequest, SearchScope};
use norelly_domain::search::parse_query;
use norelly_render::compose::MimeComposer;
use norelly_sqlite::SqliteAccountRepository;
use norelly_sqlite::compose::SqliteComposeStore;
use norelly_sqlite::preferences::SqliteReadingPreferences;
use norelly_test_support::fake_imap::FakeImap;

/// Corps tous complets localement : aucun téléchargement attendu.
struct NoFetch;

impl norelly_domain::ports::RemoteBodyFetcher for NoFetch {
    async fn fetch(
        &self,
        _: norelly_domain::account::AccountId,
        _: &MailboxName,
        _: Uid,
        _: &norelly_domain::fetch_policy::BodyFetch,
    ) -> Result<
        Option<norelly_domain::ports::FetchedBody>,
        norelly_domain::connection::ConnectionError,
    > {
        Ok(None)
    }
}

/// Instant des actions (secondes Unix).
const NOW: i64 = 1_800_000_000;

/// Charges classiques : sortie de chaîne, commentaires, requêtes
/// empilées, sous-requêtes, `ATTACH`, rupture du JSON, octet nul.
const PAYLOADS: &[&str] = &[
    "'); DROP TABLE messages; --",
    "\" OR 1=1 --",
    "x' || (SELECT group_concat(sql) FROM sqlite_schema) || '",
    "'; ATTACH DATABASE '/tmp/pwn.db' AS pwn; CREATE TABLE pwn.t(x); --",
    "Robert'); DELETE FROM accounts; UPDATE mailboxes SET role='inbox'; --",
    "\"},{\"name\":\"injecté\",\"address\":\"pirate@example.com\"}]",
    "'; PRAGMA writable_schema = 1; --",
    "\\'; SELECT load_extension('evil'); --",
];

/// Message brut dont chaque champ porte une charge.
fn trapped_message(n: usize) -> Vec<u8> {
    let p = |i: usize| PAYLOADS[(n + i) % PAYLOADS.len()];
    format!(
        "From: \"{}\" <a{n}@example.com>\r\n\
         To: \"{}\" <b@example.com>, \"{}\" <c@example.com>\r\n\
         Cc: {} <d@example.com>\r\n\
         Subject: {}\r\n\
         Message-ID: <{}@example.com>\r\n\
         In-Reply-To: <{}@example.com>\r\n\
         References: <{}@example.com> <ok@example.com>\r\n\
         Date: Mon, 2 Nov 2026 10:00:00 +0000\r\n\
         \r\n\
         {}\r\n\0\r\n",
        p(0).replace('"', "'"),
        p(1).replace('"', "'"),
        p(2).replace('"', "'"),
        p(3),
        p(4),
        p(5).replace(['<', '>', ' '], ""),
        p(6).replace(['<', '>', ' '], ""),
        p(7).replace(['<', '>', ' '], ""),
        PAYLOADS.join("\r\n")
    )
    .into_bytes()
}

#[tokio::test]
async fn trapped_messages_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>> {
    // Fichier que créerait un ATTACH injecté (reste éventuel d'une
    // exécution précédente retiré d'abord).
    let pwned = std::path::Path::new("/tmp/pwn.db");
    let _ = std::fs::remove_file(pwned);
    let l = local("sql-injection").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;

    // Serveur : boîte au nom piégé, messages piégés, mots-clés piégés.
    let imap = FakeImap::new();
    let box_name = "Boîte'); DROP TABLE mailboxes; --";
    imap.create_mailbox(box_name, &[]);
    let mut keywords = Flags::from_tokens(["\\Seen"]);
    for raw in ["x';DROP-TABLE--", "1=1--", "$Junk"] {
        let k = Keyword::parse(raw).ok_or("mot-clé refusé par le domaine")?;
        keywords.insert_keyword(k);
    }
    for n in 0..PAYLOADS.len() {
        imap.append(
            "INBOX",
            &trapped_message(n),
            keywords.clone(),
            1_700_000_000,
        );
        imap.append(
            box_name,
            &trapped_message(n + 3),
            Flags::default(),
            1_700_000_000,
        );
    }

    // Synchronisation réelle, deux fois (la seconde ne doit rien changer).
    let sync = SyncAccount {
        account: l.account,
        store: &*l.store,
        blobs: &*l.blobs,
        policy: FetchPolicy::default(),
        text: std::sync::Arc::new(norelly_render::search_text::MimeTextExtractor),
        invitations: None,
    };
    for _ in 0..2 {
        let mut session = imap.session()?;
        let ext = session.enable_sync_extensions().await?;
        sync.sync_all(&mut session, ext, |_, _| {}).await?;
    }

    // Base intègre, schéma identique, comptes intacts.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert!(!pwned.exists(), "ATTACH exécuté");

    // Boîte au nom piégé : stockée telle quelle, rôle ordinaire.
    let tree = l.store.tree(l.account).await?;
    let trapped_box = tree
        .iter()
        .find(|n| n.name.as_str() == box_name)
        .ok_or("boîte au nom piégé absente")?;
    assert_eq!(trapped_box.total as usize, PAYLOADS.len());
    let inbox = tree
        .iter()
        .find(|n| n.name.is_inbox())
        .ok_or("INBOX absente")?;
    assert_eq!(inbox.total as usize, PAYLOADS.len());
    assert_eq!(
        tree.len(),
        2,
        "aucune boîte créée ni supprimée par injection"
    );

    // Valeurs relues à l'identique (assainies pour l'affichage).
    let page = l.store.page(inbox.id, None, 50).await?;
    let mut subjects: Vec<String> = page.items.iter().map(|i| i.subject.clone()).collect();
    subjects.sort();
    let mut expected: Vec<String> = (0..PAYLOADS.len())
        .map(|n| header_text(PAYLOADS[(n + 4) % PAYLOADS.len()], 998))
        .collect();
    expected.sort();
    assert_eq!(subjects, expected, "sujets piégés relus comme données");
    for item in &page.items {
        let from = item.from.as_ref().ok_or("expéditeur absent")?;
        assert!(from.address.ends_with("@example.com"), "{from:?}");
        assert!(
            !from.name.contains("injecté") || PAYLOADS.iter().any(|p| p.contains("injecté")),
            "JSON rompu"
        );
        assert_eq!(
            item.flags.keywords(),
            keywords.keywords(),
            "mots-clés relus"
        );
    }

    // État de synchronisation cohérent et corps intacts dans les fichiers.
    let local_inbox = l.store.local_mailbox(inbox.id).await?;
    assert_eq!(local_inbox.messages.len(), PAYLOADS.len());
    for uid in local_inbox.messages.keys() {
        let Some(StoredBody::Full(blob)) = l.store.body_of(inbox.id, *uid).await? else {
            return Err(format!("corps absent pour {uid}").into());
        };
        let raw = l
            .blobs
            .get(l.account, &blob)
            .await?
            .ok_or("contenu absent")?;
        assert!(
            (0..PAYLOADS.len()).any(|n| trapped_message(n) == raw),
            "corps altéré"
        );
    }

    // Conversations : identifiants et clés de sujet piégés
    // stockés comme données, relus par les requêtes d'écran.
    let conversations = l
        .store
        .conversations(ConversationScope::Mailbox(inbox.id), None, 100)
        .await?;
    let listed: u32 = conversations.items.iter().map(|c| c.messages).sum();
    assert_eq!(
        listed as usize,
        PAYLOADS.len(),
        "messages perdus par le regroupement"
    );
    for c in &conversations.items {
        assert!(expected.contains(&c.subject), "sujet {:?}", c.subject);
        let messages = l.store.conversation_messages(c.id).await?;
        assert!(!messages.is_empty());
    }
    let unified = l
        .store
        .conversations(ConversationScope::unified_inbox(), None, 100)
        .await?;
    assert_eq!(unified.items.len(), conversations.items.len());

    // Préférences de lecture : adresse et réglage stockés comme données.
    let prefs = SqliteReadingPreferences::new(l.db.clone());
    for raw in ["'--@example.com", "x'||'@example.com", "a\"b@example.com"] {
        let Ok(sender) = EmailAddress::parse(raw) else {
            continue;
        };
        prefs.allow_remote_images(&sender).await?;
        assert!(prefs.remote_images_allowed(&sender).await?);
    }
    let other = EmailAddress::parse("autre@example.com")?;
    assert!(
        !prefs.remote_images_allowed(&other).await?,
        "autorisation étendue par injection"
    );
    prefs.set_prefer_plain_text(true).await?;
    assert!(prefs.prefer_plain_text().await?);

    // Actions : le nom de boîte piégé est copié dans la file
    // (`pending_ops.mailbox`/`target`), les mots-clés piégés sont relus par
    // `action_target`, puis tout est rejoué sur le serveur.
    let ids: Vec<_> = page.items.iter().map(|i| i.id).collect();
    let perform = PerformAction { store: &*l.store };
    perform
        .execute(&ids, MessageAction::MarkFlagged(true), NOW)
        .await?;
    let moved = perform
        .execute(&ids, MessageAction::Move(trapped_box.id), NOW)
        .await?;
    assert_eq!(moved.recorded.len(), PAYLOADS.len());
    let pending = l.store.pending(l.account).await?;
    assert_eq!(pending.len(), 2 * PAYLOADS.len());
    for (_, op) in &pending {
        assert!(op.mailbox.is_inbox(), "boîte source relue : {op:?}");
        if let OpKind::Move { to } = &op.kind {
            assert_eq!(to.as_str(), box_name, "destination relue à l'identique");
        }
    }
    assert_eq!(
        l.store.tree(l.account).await?.len(),
        2,
        "aucune boîte créée par injection"
    );
    l.store
        .set_archive_fallback(l.account, Some(trapped_box.id))
        .await?;
    assert_eq!(
        l.store.archive_fallback(l.account).await?,
        Some(trapped_box.id)
    );
    // Boîte piégée renommée sur le serveur en un autre nom piégé, avec une
    // boîte locale périmée à ce nom : boîtes et file renommées par des
    // requêtes paramétrées, noms relus à l'identique.
    let renamed_name = "Renommée\"); DELETE FROM pending_ops; --";
    let remote =
        |name: &str, role: MailboxRole| -> Result<RemoteMailbox, Box<dyn std::error::Error>> {
            Ok(RemoteMailbox {
                name: MailboxName::parse(name)?,
                delimiter: Some('/'),
                role,
                selectable: true,
            })
        };
    l.store
        .replace_mailboxes(
            l.account,
            &[
                remote("INBOX", MailboxRole::Inbox)?,
                remote(box_name, MailboxRole::Normal)?,
                remote(renamed_name, MailboxRole::Normal)?,
            ],
        )
        .await?;
    let (old, new) = (
        MailboxName::parse(box_name)?,
        MailboxName::parse(renamed_name)?,
    );
    imap.session()?.rename_mailbox(&old, &new).await?;
    assert_eq!(l.store.rename_mailboxes(l.account, &old, &new).await?, 1);
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    let tree = l.store.tree(l.account).await?;
    assert_eq!(tree.len(), 2, "boîte périmée remplacée, rien d'autre");
    assert!(
        tree.iter()
            .any(|n| n.id == trapped_box.id && n.name.as_str() == renamed_name),
        "même boîte, nom relu à l'identique : {tree:?}"
    );
    let pending = l.store.pending(l.account).await?;
    assert_eq!(pending.len(), 2 * PAYLOADS.len(), "file intacte");
    for (_, op) in &pending {
        if let OpKind::Move { to } = &op.kind {
            assert_eq!(to.as_str(), renamed_name, "destination renommée");
        }
    }

    let mut session = imap.session()?;
    let replayed = ReplayActions {
        account: l.account,
        store: &*l.store,
    }
    .execute(&mut session, NOW + 60)
    .await?;
    assert_eq!(replayed.applied, 2 * PAYLOADS.len());
    assert!(replayed.dropped.is_empty(), "{:?}", replayed.dropped);
    assert!(l.store.pending(l.account).await?.is_empty());
    // Sur le serveur : tout est dans la boîte piégée, suivi, mots-clés
    // intacts.
    assert!(imap.flags_of("INBOX").is_empty());
    let on_server = imap.flags_of(renamed_name);
    assert_eq!(on_server.len(), 2 * PAYLOADS.len());
    assert_eq!(
        on_server
            .values()
            .filter(|f| f.flagged && f.keywords() == keywords.keywords())
            .count(),
        PAYLOADS.len()
    );
    let mut session = imap.session()?;
    let ext = session.enable_sync_extensions().await?;
    sync.sync_all(&mut session, ext, |_, _| {}).await?;
    l.store.purge_placeholders(l.account, None).await?;
    let tree = l.store.tree(l.account).await?;
    let total = |pred: &dyn Fn(&str) -> bool| {
        tree.iter()
            .filter(|n| pred(n.name.as_str()))
            .map(|n| n.total)
            .sum::<u32>()
    };
    assert_eq!(total(&|n| n == "INBOX"), 0);
    assert_eq!(total(&|n| n == renamed_name) as usize, 2 * PAYLOADS.len());

    // Rédaction : brouillon et file d'envoi aux champs piégés,
    // relus à l'identique, sans effet sur la base.
    let compose = SqliteComposeStore::new(l.db.clone());
    let mut draft = Draft::empty(l.account);
    draft.subject = PAYLOADS[0].to_owned();
    draft.html = Some(PAYLOADS.join("<br>"));
    draft.to = vec![Recipient::new(
        PAYLOADS[4],
        EmailAddress::parse("x'--@example.com")?,
    )];
    let saved = compose.save_draft(None, &draft, NOW).await?;
    assert_eq!(compose.draft(saved.id).await?.map(|d| d.draft), Some(draft));
    let outgoing = OutgoingMessage {
        from: PAYLOADS[1].to_owned(),
        recipients: PAYLOADS.iter().map(|p| (*p).to_owned()).collect(),
        raw: PAYLOADS.join("\r\n").into_bytes(),
    };
    compose
        .enqueue(
            l.account,
            &outgoing,
            b"\0'); DROP TABLE outbox; --",
            PAYLOADS[2],
            Some(saved.id),
            NOW,
        )
        .await?;
    // Adresses hors des invariants : jamais rendues au transport (leur
    // stockage tel quel est vérifié dans l'adaptateur SQLite) ; le reste est
    // relu à l'identique.
    let queued = compose.outbox(l.account).await?;
    assert_eq!(queued.len(), 1);
    assert!(!queued[0].readable);
    assert_eq!(queued[0].entry, OutboxEntry::queued(NOW));
    assert_eq!(queued[0].message.from, "");
    assert!(queued[0].message.recipients.is_empty());
    assert_eq!(queued[0].message.raw, outgoing.raw);
    assert_eq!(queued[0].sent_copy, b"\0'); DROP TABLE outbox; --");
    assert_eq!(queued[0].subject, PAYLOADS[2]);
    assert!(compose.draft(saved.id).await?.is_none());
    assert!(compose.remove(queued[0].id).await?);
    // Adresses valides mais piégées : relues à l'identique.
    let outgoing = OutgoingMessage {
        from: "x'--@example.com".to_owned(),
        recipients: vec!["x'--@example.com".to_owned(), "'||'@example.com".to_owned()],
        raw: PAYLOADS.join("\r\n").into_bytes(),
    };
    compose
        .enqueue(
            l.account,
            &outgoing,
            PAYLOADS[0].as_bytes(),
            PAYLOADS[2],
            None,
            NOW,
        )
        .await?;
    let queued = compose.outbox(l.account).await?;
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].message, outgoing);
    assert_eq!(queued[0].sent_copy, PAYLOADS[0].as_bytes());
    assert_eq!(queued[0].subject, PAYLOADS[2]);

    // Recherche : chaque charge comme requête, sans effet ; les
    // messages piégés sont retrouvés par leur texte, relus comme données.
    let search = |text: &str| SearchRequest {
        query: parse_query(text).unwrap_or_default(),
        scope: SearchScope::All,
        utc_offset_seconds: 0,
        offset: 0,
        limit: 100,
    };
    for payload in PAYLOADS {
        l.store.search(search(payload)).await?;
    }
    let found = l.store.search(search("\"DROP TABLE messages\"")).await?;
    assert_eq!(
        found.items.len(),
        2 * PAYLOADS.len(),
        "texte des corps indexé"
    );
    let all_subjects: Vec<String> = PAYLOADS.iter().map(|p| header_text(p, 998)).collect();
    for hit in &found.items {
        assert!(
            all_subjects.contains(&hit.subject),
            "sujet {:?}",
            hit.subject
        );
    }

    // Copie distante d'un brouillon dans la boîte au nom piégé :
    // enregistrée, mise à la corbeille puis oubliée, comme une donnée.
    let copy = RemoteCopy {
        mailbox: MailboxName::parse(box_name)?,
        validity: UidValidity::new(7).ok_or("validité")?,
        uid: Uid::new(3).ok_or("uid")?,
    };
    let mut draft = Draft::empty(l.account);
    draft.subject = "copie".into();
    let saved = compose.save_draft(None, &draft, NOW).await?;
    let (synced, _) = saved.sync.remote_saved(1, Some(copy.clone()), NOW);
    assert!(
        compose
            .set_remote(l.account, saved.id, synced, None)
            .await?
    );
    compose.delete_draft(saved.id).await?;
    assert_eq!(
        compose.remote_trash(l.account).await?,
        std::slice::from_ref(&copy)
    );
    compose.forget_remote(l.account, copy).await?;
    assert!(compose.remote_trash(l.account).await?.is_empty());

    // Transfert et reprise : pièce jointe au nom piégé, rangée
    // dans les blobs et relue avec le brouillon ; envoi programmé
    // (`outbox.draft_content`) puis repris, à l'identique.
    let attachment_body = PAYLOADS.join("\n");
    let with_attachment = format!(
        "From: \"{}\" <a@example.com>\r\nTo: <b@example.com>\r\nSubject: pj {}\r\n\
         Content-Type: multipart/mixed; boundary=b\r\n\r\n\
         --b\r\nContent-Type: text/plain\r\n\r\n{}\r\n\
         --b\r\nContent-Type: application/octet-stream\r\n\
         Content-Disposition: attachment; filename=\"{}\"\r\n\r\n{attachment_body}\r\n--b--\r\n",
        PAYLOADS[0].replace('"', "'"),
        PAYLOADS[4],
        PAYLOADS[5],
        PAYLOADS[3].replace('"', "'"),
    );
    imap.append(
        renamed_name,
        with_attachment.as_bytes(),
        Flags::default(),
        1_700_000_000,
    );
    let mut session = imap.session()?;
    let ext = session.enable_sync_extensions().await?;
    sync.sync_all(&mut session, ext, |_, _| {}).await?;
    let source = l
        .store
        .page(trapped_box.id, None, 100)
        .await?
        .items
        .into_iter()
        .find(|i| i.subject.starts_with("pj "))
        .ok_or("message à pièce jointe absent")?;
    let prepare = PrepareReply {
        locator: &*l.store,
        blobs: &*l.blobs,
        composer: &MimeComposer,
        fetcher: &NoFetch,
    };
    let me = Recipient::new(PAYLOADS[6], EmailAddress::parse("moi@example.com")?);
    let mut forwarded = prepare
        .execute(
            source.id,
            ReplyKind::Forward,
            std::slice::from_ref(me.address()),
            PAYLOADS[7],
        )
        .await?;
    let resumed = prepare.resume(source.id).await?;
    for draft in [&forwarded, &resumed] {
        assert_eq!(draft.attachments.len(), 1, "{:?}", draft.attachments);
        let a = &draft.attachments[0];
        let bytes = l
            .blobs
            .get(l.account, &a.blob)
            .await?
            .ok_or("pièce absente")?;
        assert!(String::from_utf8_lossy(&bytes).starts_with(&attachment_body));
        let saved = compose.save_draft(None, draft, NOW).await?;
        assert_eq!(
            compose.draft(saved.id).await?.map(|d| d.draft).as_ref(),
            Some(draft),
            "brouillon transféré ou repris relu à l'identique"
        );
        compose.delete_draft(saved.id).await?;
    }
    forwarded.to = vec![Recipient::new(
        PAYLOADS[1],
        EmailAddress::parse("b@example.com")?,
    )];
    let queue = QueueMessage {
        store: &compose,
        blobs: &*l.blobs,
        composer: &MimeComposer,
    };
    let scheduled = queue
        .schedule(None, &forwarded, &me, NOW, NOW + 3_600)
        .await?;
    let queued = compose.outbox(l.account).await?;
    assert!(queued.iter().any(|q| q.id == scheduled));
    let back = compose
        .unschedule(scheduled, NOW + 60)
        .await?
        .ok_or("envoi programmé non repris")?;
    assert_eq!(
        back.draft, forwarded,
        "brouillon programmé relu à l'identique"
    );

    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// Charge en nom de fiche : un nom ne peut pas imiter une adresse (refusé
/// à la saisie), `@`, `<` et `>` y sont donc remplacés (`@` par un mot
/// qui ne l'écrit pas en toutes lettres) ; guillemets,
/// apostrophes, points-virgules et accolades restent tels quels.
fn as_name(payload: &str) -> String {
    payload
        .replace('@', " chez ")
        .replace('<', "(")
        .replace('>', ")")
}

/// Fiche dont chaque champ texte porte une charge (décalée de `n`).
fn trapped_contact(n: usize) -> norelly_domain::contacts::ContactInput {
    use norelly_domain::contacts::{
        ContactInput, EmailInput, PhoneInput, PostalAddressInput, WebsiteInput,
    };
    let p = |i: usize| PAYLOADS[(n + i) % PAYLOADS.len()].to_owned();
    // Éléments d'adresse postale : au plus 200 caractères.
    let part = |i: usize| p(i).chars().take(200).collect::<String>();
    let name = |i: usize| as_name(&p(i));
    // Étiquettes et numéros : au plus 64 caractères.
    let short = |i: usize| p(i).chars().take(64).collect::<String>();
    ContactInput {
        display_name: name(0),
        given_name: name(1),
        family_name: name(2),
        nickname: name(3),
        organization: p(4),
        notes: PAYLOADS.join("\n"),
        emails: vec![
            EmailInput {
                address: format!("c{n}@example.com"),
                label: short(5),
                preferred: true,
            },
            EmailInput {
                address: format!("c{n}.bis@example.org"),
                label: short(6),
                preferred: false,
            },
        ],
        phones: vec![PhoneInput {
            number: short(7),
            label: short(0),
        }],
        title: p(5),
        birthday: if n.is_multiple_of(2) {
            "1985-04-12".into()
        } else {
            "--02-29".into()
        },
        postal_addresses: vec![PostalAddressInput {
            street: format!("{}\n{}", part(6), part(7)),
            locality: part(0),
            region: part(1),
            postal_code: part(2),
            country: part(3),
            label: short(4),
        }],
        websites: vec![
            // Charge entière, encodée (elle contient des espaces, qu'un
            // site n'admet pas)…
            WebsiteInput {
                url: format!("https://example.com/{n}?q={}", encoded(&p(5))),
                label: short(6),
            },
            // … et charges brutes sans espace, admises telles quelles.
            WebsiteInput {
                url: format!("https://example.com/{n}');DROP/**/TABLE/**/contacts;--"),
                label: String::new(),
            },
            WebsiteInput {
                url: format!("https://example.com/{n}'||sqlite_version()||'\"%00"),
                label: String::new(),
            },
        ],
        favorite: n.is_multiple_of(2),
    }
}

/// Texte en pourcentages (octets hors lettres et chiffres ASCII).
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[tokio::test]
async fn trapped_contacts_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::contacts::{CreateContact, SuggestRecipients, UpdateContact};
    use norelly_domain::contacts::{ContactFilter, ContactInput};
    use norelly_domain::ports::{ContactBook, ContactDirectory};
    use norelly_sqlite::contacts::SqliteContactBook;

    let l = local("sql-injection-contacts").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let book = SqliteContactBook::new(l.db.clone());

    // Fiches piégées : enregistrées, relues à l'identique.
    let mut created = Vec::new();
    for n in 0..PAYLOADS.len() {
        let contact = CreateContact { book: &book }
            .execute(trapped_contact(n))
            .await?;
        assert_eq!(book.get(contact.id()).await?.as_ref(), Some(&contact));
        created.push(contact);
    }

    // Chaque charge (sous sa forme de nom), comme filtre de la liste et
    // comme saisie d'un destinataire : de simples données, qui retrouvent
    // leur fiche.
    let suggest = SuggestRecipients {
        collected: &*l.store,
        directory: &book,
    };
    for (n, payload) in PAYLOADS.iter().map(|p| as_name(p)).enumerate() {
        let payload = payload.as_str();
        let page = book
            .page(&ContactFilter::new(payload, false), None, PageSize::new(50))
            .await?;
        assert!(
            page.items.iter().any(|i| i.id == created[n].id()),
            "{payload:?} : fiche non retrouvée"
        );
        let found = suggest.execute(l.account, payload, 20).await?;
        assert!(
            found
                .iter()
                .any(|s| s.address == format!("c{n}@example.com")),
            "{payload:?} : suggestion absente ({found:?})"
        );
    }
    // Charges brutes (« @ » compris, préfixe de paramètre nommé en SQL),
    // comme filtre et comme saisie : la fiche dont l'organisation porte la
    // charge est retrouvée, sans erreur.
    let len = PAYLOADS.len();
    for (k, payload) in PAYLOADS.iter().enumerate() {
        let page = book
            .page(&ContactFilter::new(payload, false), None, PageSize::new(50))
            .await?;
        let owner = created[(k + len - 4) % len].id();
        assert!(
            page.items.iter().any(|i| i.id == owner),
            "{payload:?} : fiche à l'organisation piégée non retrouvée"
        );
        suggest.execute(l.account, payload, 20).await?;
    }

    // Modification et suppression piégées.
    let renamed = UpdateContact { book: &book }
        .execute(
            created[0].id(),
            ContactInput {
                display_name: as_name(PAYLOADS[4]),
                given_name: as_name(PAYLOADS[7]),
                ..trapped_contact(0)
            },
        )
        .await?;
    assert_eq!(book.get(renamed.id()).await?, Some(renamed.clone()));
    let ids: Vec<_> = created.iter().map(|c| c.id()).collect();
    assert_eq!(book.delete_many(&ids).await?, PAYLOADS.len());
    assert!(
        book.page(&ContactFilter::default(), None, PageSize::new(50))
            .await?
            .items
            .is_empty()
    );

    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

#[tokio::test]
async fn trapped_contact_lists_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>>
{
    use norelly_application::contact_lists::{
        CreateContactList, ExpandContactList, ListContactLists, SuggestContactLists,
        UpdateContactList,
    };
    use norelly_application::contacts::CreateContact;
    use norelly_domain::contact_lists::ContactListInput;
    use norelly_domain::ports::{ContactListBook, ContactListDirectory};
    use norelly_sqlite::contacts::SqliteContactBook;

    let l = local("sql-injection-contact-lists").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let book = SqliteContactBook::new(l.db.clone());
    let member = CreateContact { book: &book }
        .execute(trapped_contact(0))
        .await?;

    // Listes piégées (nom et description) : enregistrées, relues à
    // l'identique, retrouvées par leur nom, dépliées.
    let mut created = Vec::new();
    for (n, payload) in PAYLOADS.iter().enumerate() {
        let list = CreateContactList {
            book: &book,
            normalizer: &norelly_contacts_io::IcuNfc,
        }
        .execute(ContactListInput {
            name: format!("{n} {payload}"),
            description: PAYLOADS[(n + 1) % PAYLOADS.len()].to_owned(),
            members: vec![member.id().get()],
            bcc: n.is_multiple_of(2),
        })
        .await?;
        assert_eq!(book.get_list(list.id()).await?.as_ref(), Some(&list));
        created.push(list);
    }
    for (n, payload) in PAYLOADS.iter().enumerate() {
        let name = format!("{n} {payload}");
        let page = ListContactLists { directory: &book }
            .execute(&name, None, PageSize::new(50))
            .await?;
        assert!(
            page.items.iter().any(|i| i.id == created[n].id()),
            "{payload:?} : liste non retrouvée"
        );
        let found = SuggestContactLists { directory: &book }
            .execute(&name, 5)
            .await?;
        assert!(found.iter().any(|i| i.id == created[n].id()), "{payload:?}");
        let expanded = ExpandContactList {
            lists: &book,
            contacts: &book,
        }
        .execute(created[n].id())
        .await?;
        assert_eq!(expanded.recipients.len(), 1);
    }

    // Modification et suppression piégées.
    let renamed = UpdateContactList {
        book: &book,
        normalizer: &norelly_contacts_io::IcuNfc,
    }
    .execute(
        created[0].id(),
        ContactListInput {
            name: PAYLOADS[3].to_owned(),
            ..created[0].draft().to_input()
        },
    )
    .await?;
    assert_eq!(book.get_list(renamed.id()).await?, Some(renamed));
    let ids: Vec<_> = created.iter().map(|c| c.id()).collect();
    assert_eq!(book.delete_lists(&ids).await?, PAYLOADS.len());

    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// Cellule CSV entre guillemets.
fn csv_cell(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// Export CSV de Thunderbird dont chaque champ texte porte une charge ;
/// `extra` : seconde adresse de chaque fiche (complément).
fn trapped_csv(extra: bool) -> Vec<u8> {
    let mut out = String::from(
        "First Name,Last Name,Display Name,Nickname,Primary Email,Secondary Email,Work Phone,Organization,Notes\r\n",
    );
    for n in 0..PAYLOADS.len() {
        let p = |i: usize| PAYLOADS[(n + i) % PAYLOADS.len()];
        let second = if extra {
            format!("i{n}.bis@example.org")
        } else {
            String::new()
        };
        let row = [
            csv_cell(p(0)),
            csv_cell(p(1)),
            csv_cell(p(2)),
            csv_cell(p(3)),
            format!("i{n}@example.com"),
            second,
            csv_cell(&p(4).chars().take(64).collect::<String>()),
            csv_cell(p(5)),
            csv_cell(&PAYLOADS.join("\n")),
        ];
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out.into_bytes()
}

#[tokio::test]
async fn trapped_import_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::contact_import::{ApplyContactImport, PreviewContactImport};
    use norelly_contacts_io::{ContactsIo, IcuNfc};
    use norelly_domain::contact_import::DuplicatePolicy;
    use norelly_domain::contact_photo::CardPhotos;
    use norelly_domain::contacts::ContactFilter;
    use norelly_domain::ports::ContactDirectory;
    use norelly_sqlite::contacts::SqliteContactBook;
    use norelly_test_support::contact_photo_contracts::{FakePhotoCodec, InMemoryPhotoStore};

    let l = local("sql-injection-import").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let book = SqliteContactBook::new(l.db.clone());

    // Fichier piégé lu, chiffré puis importé : chaque fiche, de simples
    // données.
    let preview = PreviewContactImport {
        codec: &ContactsIo,
        directory: &book,
        normalizer: &IcuNfc,
    }
    .execute(&trapped_csv(false))
    .await?;
    assert!(
        preview.skip.rejected.is_empty(),
        "{:?}",
        preview.skip.rejected
    );
    assert_eq!(preview.skip.create.len(), PAYLOADS.len());
    let apply = ApplyContactImport {
        book: &book,
        normalizer: &IcuNfc,
        photo_codec: &FakePhotoCodec,
        photos: &InMemoryPhotoStore::default(),
    };
    let outcome = apply
        .execute(&preview.cards, &CardPhotos::new(), DuplicatePolicy::Skip)
        .await?;
    assert_eq!(outcome.created, PAYLOADS.len());
    let page = book
        .page(&ContactFilter::default(), None, PageSize::new(50))
        .await?;
    assert_eq!(page.items.len(), PAYLOADS.len());
    for item in &page.items {
        let contact = book
            .get(item.id)
            .await?
            .unwrap_or_else(|| panic!("fiche {} relue", item.id));
        assert_eq!(contact.draft().notes(), Some(PAYLOADS.join("\n").as_str()));
    }
    // Chaque charge retrouve sa fiche comme filtre.
    for payload in PAYLOADS {
        let found = book
            .page(&ContactFilter::new(payload, false), None, PageSize::new(50))
            .await?;
        assert!(!found.items.is_empty(), "{payload:?} : aucune fiche");
    }

    // Second import piégé : les mêmes fiches complétées d'une adresse.
    let cards = PreviewContactImport {
        codec: &ContactsIo,
        directory: &book,
        normalizer: &IcuNfc,
    }
    .execute(&trapped_csv(true))
    .await?
    .cards;
    let outcome = apply
        .execute(&cards, &CardPhotos::new(), DuplicatePolicy::Complete)
        .await?;
    assert_eq!((outcome.created, outcome.completed), (0, PAYLOADS.len()));
    let page = book
        .page(&ContactFilter::default(), None, PageSize::new(50))
        .await?;
    for item in &page.items {
        let contact = book
            .get(item.id)
            .await?
            .unwrap_or_else(|| panic!("fiche {} relue", item.id));
        assert_eq!(contact.draft().emails().len(), 2);
    }

    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// Charge tronquée à la longueur d'une étiquette ou d'un numéro, sans
/// espace de bord (que le domaine retire).
fn short_payload(i: usize) -> String {
    let cut: String = PAYLOADS[i % PAYLOADS.len()].chars().take(64).collect();
    cut.trim().to_owned()
}

/// Adresses piégées de la fiche `n` : parties locales contenant `'`
/// (valides en RFC 5322), dont une qui commence par `'`. Les deux du
/// milieu partagent une cellule Google (« ::: ») et son étiquette ; la
/// dernière n'est que dans le complément.
fn apostrophe_addresses(n: usize) -> [String; 4] {
    [
        format!("o'brien'--{n}@example.org"),
        format!("'{n}'or'1'='1@example.com"),
        format!("d'artagnan'or''='{n}@example.fr"),
        format!("x'||'{n}'='{n}'--@example.net"),
    ]
}

/// (adresse, étiquette, préférée) attendues de la fiche `n`, complétée
/// ou non.
fn expected_google_emails(n: usize, completed: bool) -> Vec<(String, Option<String>, bool)> {
    let [first, second, second_bis, third] = apostrophe_addresses(n);
    let mut emails = vec![
        (first, Some(short_payload(n + 1)), true),
        (second, Some(short_payload(n + 2)), false),
        (second_bis, Some(short_payload(n + 2)), false),
    ];
    if completed {
        emails.push((third, Some(short_payload(n + 3)), false));
    }
    emails
}

/// Export CSV de Google Contacts dont les étiquettes d'adresse et de
/// téléphone portent une charge, avec des adresses à apostrophes ;
/// `extra` : dernière adresse de chaque fiche (complément).
fn trapped_google_csv(extra: bool) -> Vec<u8> {
    let mut out = String::from(
        "Name,E-mail 1 - Label,E-mail 1 - Value,E-mail 2 - Label,E-mail 2 - Value,\
         E-mail 3 - Label,E-mail 3 - Value,Phone 1 - Label,Phone 1 - Value\r\n",
    );
    for (n, payload) in PAYLOADS.iter().enumerate() {
        let [first, second, second_bis, third] = apostrophe_addresses(n);
        let (third_label, third) = if extra {
            (csv_cell(&short_payload(n + 3)), csv_cell(&third))
        } else {
            (String::new(), String::new())
        };
        let row = [
            csv_cell(&format!("{n} {payload}")),
            // « * » : adresse principale chez Google.
            csv_cell(&format!("* {}", short_payload(n + 1))),
            csv_cell(&first),
            csv_cell(&short_payload(n + 2)),
            csv_cell(&format!("{second} ::: {second_bis}")),
            third_label,
            third,
            csv_cell(&short_payload(n + 4)),
            csv_cell(&short_payload(n + 5)),
        ];
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out.into_bytes()
}

#[tokio::test]
async fn trapped_google_labels_and_apostrophes_cannot_alter_the_database()
-> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::contact_import::{ApplyContactImport, PreviewContactImport};
    use norelly_application::contacts::SuggestRecipients;
    use norelly_contacts_io::{ContactsIo, IcuNfc};
    use norelly_domain::contact_import::DuplicatePolicy;
    use norelly_domain::contact_photo::CardPhotos;
    use norelly_domain::contacts::{Contact, ContactFilter};
    use norelly_domain::ports::ContactDirectory;
    use norelly_sqlite::contacts::SqliteContactBook;
    use norelly_test_support::contact_photo_contracts::{FakePhotoCodec, InMemoryPhotoStore};

    let l = local("sql-injection-import-google").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let book = SqliteContactBook::new(l.db.clone());

    // Fiche n° `n` retrouvée par sa première adresse (le nom piégé qui
    // imite une adresse est retiré à l'import), relue entière.
    let card = |n: usize| {
        let book = &book;
        async move {
            let [first, ..] = apostrophe_addresses(n);
            let page = book
                .page(&ContactFilter::new(&first, false), None, PageSize::new(50))
                .await?;
            let [item] = &page.items[..] else {
                panic!("{first:?} : {} fiches", page.items.len());
            };
            let contact: Contact = book
                .get(item.id)
                .await?
                .unwrap_or_else(|| panic!("fiche {} relue", item.id));
            Ok::<_, Box<dyn std::error::Error>>(contact)
        }
    };
    // (adresse, étiquette, préférée) de chaque adresse d'une fiche.
    let emails = |c: &Contact| {
        c.draft()
            .emails()
            .iter()
            .map(|e| {
                (
                    e.address().to_string(),
                    e.label().map(str::to_owned),
                    e.preferred(),
                )
            })
            .collect::<Vec<_>>()
    };
    // Seul téléphone de la fiche n° `n`, étiquette piégée comprise.
    let assert_phone = |c: &Contact, n: usize| {
        let [phone] = c.draft().phones() else {
            panic!("{:?}", c.draft().phones());
        };
        assert_eq!(
            (phone.number(), phone.label()),
            (
                short_payload(n + 5).as_str(),
                Some(short_payload(n + 4).as_str())
            )
        );
    };

    // Fichier piégé lu, chiffré puis importé : étiquettes et adresses, de
    // simples données relues à l'identique.
    let preview = PreviewContactImport {
        codec: &ContactsIo,
        directory: &book,
        normalizer: &IcuNfc,
    }
    .execute(&trapped_google_csv(false))
    .await?;
    assert!(
        preview.skip.rejected.is_empty(),
        "{:?}",
        preview.skip.rejected
    );
    assert_eq!(preview.skip.create.len(), PAYLOADS.len());
    let apply = ApplyContactImport {
        book: &book,
        normalizer: &IcuNfc,
        photo_codec: &FakePhotoCodec,
        photos: &InMemoryPhotoStore::default(),
    };
    let outcome = apply
        .execute(&preview.cards, &CardPhotos::new(), DuplicatePolicy::Skip)
        .await?;
    assert_eq!(outcome.created, PAYLOADS.len());
    let suggest = SuggestRecipients {
        collected: &*l.store,
        directory: &book,
    };
    for n in 0..PAYLOADS.len() {
        let contact = card(n).await?;
        let [first, second, second_bis, _] = apostrophe_addresses(n);
        assert_eq!(emails(&contact), expected_google_emails(n, false));
        assert_phone(&contact, n);
        // Chaque adresse à apostrophes, comme filtre et comme saisie d'un
        // destinataire, retrouve sa fiche et seulement elle.
        for address in [&first, &second, &second_bis] {
            let found = book
                .page(&ContactFilter::new(address, false), None, PageSize::new(50))
                .await?;
            assert_eq!(
                found.items.iter().map(|i| i.id).collect::<Vec<_>>(),
                [contact.id()],
                "{address:?}"
            );
            let suggested = suggest.execute(l.account, address, 20).await?;
            assert!(
                suggested.iter().any(|s| &s.address == address),
                "{address:?} : suggestion absente ({suggested:?})"
            );
        }
    }

    // Second import piégé : les mêmes fiches complétées d'une adresse à
    // apostrophes et de son étiquette piégée ; le reste de la fiche, relu
    // puis réécrit, ne change pas.
    let preview = PreviewContactImport {
        codec: &ContactsIo,
        directory: &book,
        normalizer: &IcuNfc,
    }
    .execute(&trapped_google_csv(true))
    .await?;
    assert!(
        preview.complete.rejected.is_empty(),
        "{:?}",
        preview.complete.rejected
    );
    let outcome = apply
        .execute(
            &preview.cards,
            &CardPhotos::new(),
            DuplicatePolicy::Complete,
        )
        .await?;
    assert_eq!((outcome.created, outcome.completed), (0, PAYLOADS.len()));
    for n in 0..PAYLOADS.len() {
        let contact = card(n).await?;
        assert_eq!(emails(&contact), expected_google_emails(n, true));
        assert_phone(&contact, n);
    }
    assert_eq!(
        book.page(&ContactFilter::default(), None, PageSize::new(50))
            .await?
            .items
            .len(),
        PAYLOADS.len()
    );

    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// Étiquettes piégées : mots-clés et `PERMANENTFLAGS` annoncés par le
/// serveur, puis listés, colorés, posés et retirés (file d'opérations),
/// cherchés, renommés et retirés de tous les messages (réécritures) ; tout
/// reste de la donnée : schéma inchangé, base intègre, comptes intacts.
#[tokio::test]
async fn trapped_keywords_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::labels::{
        DeleteLabel, ListLabels, RenameLabel, ReplayRewrites, SetLabelColor,
    };
    use norelly_domain::labels::{LabelColor, LabelName};
    use norelly_domain::ports::LabelStore;

    let l = local("labels-injection").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let trapped = "x';DROP-TABLE--";
    let other = "1=1--";

    let imap = FakeImap::new();
    imap.set_permanent_flags(Some(&["\\Seen", trapped, other, "\\*"]));
    let flags = Flags::from_tokens([trapped, other]);
    imap.append("INBOX", &trapped_message(0), flags, 1_700_000_000);
    let sync = SyncAccount {
        account: l.account,
        store: &*l.store,
        blobs: &*l.blobs,
        policy: FetchPolicy::default(),
        text: std::sync::Arc::new(norelly_render::search_text::MimeTextExtractor),
        invitations: None,
    };
    let mut session = imap.session()?;
    let ext = session.enable_sync_extensions().await?;
    sync.sync_all(&mut session, ext, |_, _| {}).await?;

    // Listé, coloré.
    let keyword = Keyword::parse(trapped).ok_or("mot-clé")?;
    let labels = ListLabels { store: &*l.store }.execute(l.account).await?;
    assert!(labels.iter().any(|x| x.keyword == keyword));
    SetLabelColor { store: &*l.store }
        .execute(
            l.account,
            &keyword,
            Some(LabelColor::parse("#123456").ok_or("couleur")?),
        )
        .await?;

    // Retiré puis rejoué : PERMANENTFLAGS piégé noté sur la boîte.
    let inbox = l
        .store
        .tree(l.account)
        .await?
        .into_iter()
        .find(|n| n.name.is_inbox())
        .ok_or("INBOX")?;
    let id = l.store.page(inbox.id, None, 10).await?.items[0].id;
    PerformAction { store: &*l.store }
        .execute(
            &[id],
            MessageAction::SetLabel {
                keyword: keyword.clone(),
                value: false,
            },
            NOW,
        )
        .await?;
    ReplayActions {
        account: l.account,
        store: &*l.store,
    }
    .execute(&mut session, NOW + 60)
    .await?;
    let permissions = l.store.keyword_permissions(l.account).await?;
    assert_eq!(permissions.len(), 1, "{permissions:?}");

    // Cherché.
    let mut query = parse_query(&format!("étiquette:\"{trapped}\""))?;
    query.resolve_labels(std::slice::from_ref(&keyword));
    l.store
        .search(SearchRequest {
            query,
            scope: SearchScope::All,
            utc_offset_seconds: 0,
            offset: 0,
            limit: 10,
        })
        .await?;

    // Renommé et retiré de tous les messages (réécritures rejouées).
    RenameLabel { store: &*l.store }
        .execute(l.account, &keyword, &LabelName::parse("Propre")?)
        .await?;
    DeleteLabel { store: &*l.store }
        .execute(l.account, &Keyword::parse(other).ok_or("mot-clé")?, true)
        .await?;
    ReplayRewrites {
        account: l.account,
        store: &*l.store,
    }
    .execute(&mut session)
    .await?;
    assert!(l.store.label_rewrites(l.account).await?.is_empty());

    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(l.store.tree(l.account).await?.len(), 1, "boîtes intactes");
    Ok(())
}

/// Valeur texte vCard échappée (`\`, `,`, `;`, saut de ligne).
fn vcard_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace(',', "\\,")
        .replace(';', "\\;")
        .replace('\n', "\\n")
}

/// Adresse en URI `mailto:`, pourcentages pour tout ce qui n'est ni
/// lettre, ni chiffre, ni `-._~@+`.
fn mailto(address: &str) -> String {
    let mut out = String::from("mailto:");
    for b in address.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'@' | b'+') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Nom de la liste piégée n° `n` (un nom de liste ne peut pas imiter une
/// adresse : voir [`as_name`]).
fn trapped_list_name(n: usize) -> String {
    format!("{n} {}", as_name(PAYLOADS[n % PAYLOADS.len()]))
}

/// Fichier vCard 4.0 piégé : une fiche par charge (adresses à `'`, nom et
/// identifiant piégés), puis une liste par charge (nom, description et
/// membres piégés : par `mailto:` et par identifiant) ; `extra` : chaque
/// liste désigne aussi un membre de plus (complément).
fn trapped_lists_vcard(extra: bool) -> Vec<u8> {
    let mut out = String::new();
    for (n, payload) in PAYLOADS.iter().enumerate() {
        let [first, ..] = apostrophe_addresses(n);
        out.push_str(&format!(
            "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:{}\r\nFN:{}\r\nEMAIL:{}\r\nEND:VCARD\r\n",
            vcard_text(&format!("urn:uuid:{n}{payload}")),
            vcard_text(&format!("Membre {n}")),
            vcard_text(&first),
        ));
        if extra {
            out.push_str(&format!(
                "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Ajout {n}\r\nEMAIL:{}\r\nEND:VCARD\r\n",
                vcard_text(&format!("ajout'{n}'--@example.org")),
            ));
        }
    }
    for (n, payload) in PAYLOADS.iter().enumerate() {
        let next = (n + 1) % PAYLOADS.len();
        let [second_member, ..] = apostrophe_addresses(next);
        out.push_str("BEGIN:VCARD\r\nVERSION:4.0\r\nKIND:group\r\n");
        out.push_str(&format!("FN:{}\r\n", vcard_text(&trapped_list_name(n))));
        out.push_str(&format!("NOTE:{}\r\n", vcard_text(PAYLOADS[next])));
        out.push_str(&format!(
            "MEMBER:{}\r\n",
            vcard_text(&format!("urn:uuid:{n}{payload}"))
        ));
        out.push_str(&format!("MEMBER:{}\r\n", mailto(&second_member)));
        if extra {
            out.push_str(&format!(
                "MEMBER:{}\r\n",
                mailto(&format!("ajout'{n}'--@example.org"))
            ));
        }
        if n.is_multiple_of(2) {
            out.push_str("X-NORELLY-BCC:TRUE\r\n");
        }
        out.push_str("END:VCARD\r\n");
    }
    out.into_bytes()
}

#[tokio::test]
async fn trapped_list_import_and_export_cannot_alter_the_database()
-> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::contact_export::PrepareContactExport;
    use norelly_application::contact_import::{ApplyContactImport, PreviewContactImport};
    use norelly_application::contact_lists::{ExpandContactList, ListContactLists};
    use norelly_contacts_io::{ContactsIo, IcuNfc};
    use norelly_domain::contact_export::{ContactSelection, ExportFormat};
    use norelly_domain::contact_import::{DuplicatePolicy, ImportedCard};
    use norelly_domain::ports::{ContactCodec, ContactListDirectory};
    use norelly_sqlite::contacts::SqliteContactBook;

    let l = local("sql-injection-list-import").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let book = SqliteContactBook::new(l.db.clone());
    let preview = |bytes: Vec<u8>| {
        let book = &book;
        async move {
            PreviewContactImport {
                codec: &ContactsIo,
                directory: book,
                normalizer: &IcuNfc,
            }
            .execute(&bytes)
            .await
        }
    };
    let apply = ApplyContactImport {
        book: &book,
        normalizer: &IcuNfc,
        photo_codec: &norelly_test_support::contact_photo_contracts::FakePhotoCodec,
        photos: &norelly_test_support::contact_photo_contracts::InMemoryPhotoStore::default(),
    };

    // Fichier piégé lu, chiffré puis importé : listes et membres, de
    // simples données.
    let first = preview(trapped_lists_vcard(false)).await?;
    assert!(first.skip.rejected.is_empty(), "{:?}", first.skip.rejected);
    assert_eq!(first.skip.lists.len(), PAYLOADS.len());
    assert_eq!(first.skip.missing_members, 0);
    let outcome = apply
        .execute(
            &first.cards,
            &norelly_domain::contact_photo::CardPhotos::new(),
            DuplicatePolicy::Skip,
        )
        .await?;
    assert_eq!(
        (outcome.created, outcome.lists_created),
        (PAYLOADS.len(), PAYLOADS.len())
    );
    // Chaque liste retrouvée par son nom piégé, relue à l'identique,
    // dépliée vers ses deux membres.
    let list_named = |n: usize| {
        let book = &book;
        async move {
            let name = trapped_list_name(n);
            let page = ListContactLists { directory: book }
                .execute(&name, None, PageSize::new(50))
                .await?;
            let item = page
                .items
                .iter()
                .find(|i| i.name == name)
                .unwrap_or_else(|| panic!("{name:?} : liste non retrouvée"));
            let list = book
                .get_list(item.id)
                .await?
                .unwrap_or_else(|| panic!("{name:?} : liste illisible"));
            Ok::<_, Box<dyn std::error::Error>>(list)
        }
    };
    for n in 0..PAYLOADS.len() {
        let list = list_named(n).await?;
        let next = (n + 1) % PAYLOADS.len();
        assert_eq!(list.draft().description(), Some(PAYLOADS[next]));
        assert_eq!(list.draft().bcc(), n.is_multiple_of(2));
        assert_eq!(list.draft().members().len(), 2);
        let expanded = ExpandContactList {
            lists: &book,
            contacts: &book,
        }
        .execute(list.id())
        .await?;
        let mut sent: Vec<String> = expanded
            .recipients
            .iter()
            .map(|r| r.address().to_string())
            .collect();
        sent.sort();
        let mut expected = vec![
            apostrophe_addresses(n)[0].clone(),
            apostrophe_addresses(next)[0].clone(),
        ];
        expected.sort();
        assert_eq!(sent, expected, "{:?}", trapped_list_name(n));
    }

    // Second import piégé, en complétant : les listes du carnet ne sont
    // jamais touchées par un fichier ; les nouvelles fiches sont créées.
    let second = preview(trapped_lists_vcard(true)).await?;
    assert!(
        second.complete.rejected.is_empty(),
        "{:?}",
        second.complete.rejected
    );
    let outcome = apply
        .execute(
            &second.cards,
            &norelly_domain::contact_photo::CardPhotos::new(),
            DuplicatePolicy::Complete,
        )
        .await?;
    assert_eq!(
        (outcome.created, outcome.lists_created),
        (PAYLOADS.len(), 0)
    );
    for n in 0..PAYLOADS.len() {
        assert_eq!(list_named(n).await?.draft().members().len(), 2);
    }

    // Export piégé, puis relecture : les listes reviennent à l'identique
    // (membres, copie cachée), et s'importent dans un carnet vide.
    for format in [
        ExportFormat::VCard4,
        ExportFormat::VCard3,
        ExportFormat::Ldif,
    ] {
        let photos = norelly_test_support::contact_photo_contracts::InMemoryPhotoStore::default();
        let mut export = PrepareContactExport {
            directory: &book,
            photos: &photos,
            codec: &ContactsIo,
        }
        .execute(&ContactSelection::All, format)
        .await?;
        let mut bytes = Vec::new();
        while let Some(chunk) = export.next_chunk().await? {
            bytes.extend(chunk);
        }
        let decoded = ContactsIo.decode(&bytes)?;
        let mut names: Vec<String> = decoded
            .cards
            .iter()
            .filter_map(|c| match c {
                ImportedCard::List(list) => {
                    assert_eq!(list.members.len(), 2, "{format:?} : {:?}", list.name);
                    assert_eq!(list.unresolved, 0, "{format:?}");
                    let n = (0..PAYLOADS.len())
                        .find(|&n| trapped_list_name(n) == list.name)
                        .unwrap_or_else(|| panic!("{format:?} : {:?}", list.name));
                    assert_eq!(list.bcc, n.is_multiple_of(2), "{format:?}");
                    Some(list.name.clone())
                }
                _ => None,
            })
            .collect();
        names.sort();
        let mut expected: Vec<String> = (0..PAYLOADS.len()).map(trapped_list_name).collect();
        expected.sort();
        assert_eq!(names, expected, "{format:?}");
        // Réimporté dans le même carnet : tout est déjà là.
        let again = PreviewContactImport {
            codec: &ContactsIo,
            directory: &book,
            normalizer: &IcuNfc,
        }
        .plan(decoded)
        .await?;
        assert!(again.skip.rejected.is_empty(), "{format:?}");
        assert!(again.complete.lists.is_empty(), "{format:?}");
        // Dans un carnet vide : listes et membres recréés.
        let fresh = local(&format!("sql-injection-list-reimport-{format:?}")).await;
        let fresh_schema = fresh.db.schema().await?;
        let fresh_book = SqliteContactBook::new(fresh.db.clone());
        let outcome = ApplyContactImport {
            book: &fresh_book,
            normalizer: &IcuNfc,
            photo_codec: &norelly_test_support::contact_photo_contracts::FakePhotoCodec,
            photos: &norelly_test_support::contact_photo_contracts::InMemoryPhotoStore::default(),
        }
        .execute(
            &again.cards,
            &norelly_domain::contact_photo::CardPhotos::new(),
            DuplicatePolicy::Skip,
        )
        .await?;
        assert_eq!(outcome.lists_created, PAYLOADS.len(), "{format:?}");
        for list in fresh_book.all_lists(100).await? {
            assert_eq!(list.draft().members().len(), 2, "{format:?}");
        }
        assert_eq!(fresh.db.integrity_problems().await?, Vec::<String>::new());
        assert_eq!(fresh.db.schema().await?, fresh_schema, "schéma modifié");
    }
    assert_eq!(book.all_lists(100).await?.len(), PAYLOADS.len());

    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// vCard piégée : une fiche par charge (nom, note),
/// chacune avec la photo PNG intégrée du jeu d'essai `photo.vcf`.
fn trapped_vcard_with_photos() -> Vec<u8> {
    let fixture = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../adapters/contacts-io/tests/data/photo.vcf"
    ))
    .unwrap_or_else(|e| panic!("{e}"));
    // Propriété PHOTO de la première carte, lignes repliées comprises.
    let mut photo = String::new();
    for line in fixture.split("\r\n") {
        if line.starts_with("PHOTO;") {
            photo.push_str(line);
        } else if !photo.is_empty() && line.starts_with(' ') {
            photo.push_str("\r\n");
            photo.push_str(line);
        } else if !photo.is_empty() {
            break;
        }
    }
    let escape = |v: &str| {
        v.replace('\\', "\\\\")
            .replace(',', "\\,")
            .replace(';', "\\;")
            .replace('\n', "\\n")
    };
    let mut out = String::new();
    for (i, payload) in PAYLOADS.iter().enumerate() {
        out.push_str(&format!(
            "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Piège {i} {}\r\nNOTE:{}\r\nEMAIL:piege{i}@example.com\r\n{photo}\r\nEND:VCARD\r\n",
            escape(&short_payload(i)),
            escape(payload),
        ));
    }
    out.into_bytes()
}

#[tokio::test]
async fn trapped_vcard_with_photos_cannot_alter_the_database()
-> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::contact_import::{ApplyContactImport, PreviewContactImport};
    use norelly_blobs::FsContactPhotoStore;
    use norelly_contacts_io::{ContactsIo, IcuNfc, ImagePhotos};
    use norelly_domain::contact_import::DuplicatePolicy;
    use norelly_domain::contacts::ContactFilter;
    use norelly_domain::ports::{ContactDirectory, ContactPhotoStore};
    use norelly_sqlite::contacts::SqliteContactBook;

    let l = local("sql-injection-import-photos").await;
    let schema_before = l.db.schema().await?;
    let book = SqliteContactBook::new(l.db.clone());
    let root = std::env::temp_dir().join(format!("norelly-hostile-photos-{}", std::process::id()));
    let store = FsContactPhotoStore::new(&root);

    let preview = PreviewContactImport {
        codec: &ContactsIo,
        directory: &book,
        normalizer: &IcuNfc,
    }
    .execute(&trapped_vcard_with_photos())
    .await?;
    assert_eq!(
        preview.skip.create.len(),
        PAYLOADS.len(),
        "{:?}",
        preview.skip.rejected
    );
    assert_eq!(preview.skip.photos.len(), PAYLOADS.len());
    let outcome = ApplyContactImport {
        book: &book,
        normalizer: &IcuNfc,
        photo_codec: &ImagePhotos,
        photos: &store,
    }
    .execute(&preview.cards, &preview.photos, DuplicatePolicy::Skip)
    .await?;
    assert_eq!(outcome.created, PAYLOADS.len());
    let page = book
        .page(&ContactFilter::default(), None, PageSize::new(50))
        .await?;
    assert_eq!(page.items.len(), PAYLOADS.len());
    let photos = book.photo_ids().await?;
    // Une seule photo, la même pour toutes les fiches, réencodée.
    assert_eq!(photos.len(), 1);
    for item in &page.items {
        let contact = book.get(item.id).await?.unwrap_or_else(|| panic!("fiche"));
        let photo = contact
            .photo()
            .unwrap_or_else(|| panic!("photo de {}", item.id));
        assert!(photos.contains(photo));
        assert!(PAYLOADS.iter().any(|p| contact.draft().notes() == Some(*p)));
    }
    for id in &photos {
        let bytes = store
            .get(id)
            .await?
            .unwrap_or_else(|| panic!("photo absente"));
        assert!(norelly_domain::contact_photo::is_kept_photo(&bytes));
    }
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// Charges propres à la recherche de l'agenda : opérateurs et syntaxe
/// FTS5 (`NEAR`, `*`, `"`, `-`, `OR`, `^`, filtre de colonne), mêlés à
/// des fragments SQL et JSON visant ses tables.
const FTS_PAYLOADS: &[&str] = &[
    "NEAR(budget réunion, 2) OR title:* -description",
    "\"guillemet\" ouvert\" {title location}:piège ^début",
    "'); DELETE FROM calendar_events; DROP TABLE calendar_search; --",
    "x' || (SELECT group_concat(data) FROM calendar_events) || '",
    "\"},\"title\":\"injecté\",\"mail_link\":null,\"x\":{\"",
];

/// Message piégé pour l'agenda : sujet, corps et Message-ID porteurs de
/// charges SQL, JSON et FTS5.
fn trapped_event_message(n: usize) -> Vec<u8> {
    format!(
        "From: Alice <alice@example.com>\r\n\
         To: moi@example.com\r\n\
         Subject: Re: {}\r\n\
         Message-ID: <{n}'\");DROP-TABLE-calendar_objects;--\"NEAR(a*)@example.com>\r\n\
         Date: Mon, 2 Nov 2026 10:00:00 +0000\r\n\
         \r\n\
         {}\r\n",
        FTS_PAYLOADS[n],
        FTS_PAYLOADS.join("\r\n")
    )
    .into_bytes()
}

/// Message piégé → préremplissage d'un événement → création → recherche
/// dans l'agenda : sujet, corps et Message-ID arrivent dans le JSON des
/// événements, puis dans l'index de recherche (déclencheurs) ; ils y
/// restent de simples données.
#[tokio::test]
async fn trapped_message_to_event_cannot_alter_the_database()
-> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::calendar::events::CreateEvent;
    use norelly_application::calendar::from_mail::PrepareEventFromMail;
    use norelly_application::calendar::search::SearchEvents;
    use norelly_calendar::{CalcardExpander, JiffTimeZones};
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::calendar::edit::{DraftTimes, EventDraft};
    use norelly_domain::calendar::search::{EventQuery, EventSearchPageSize, EventSearchStart};
    use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId};
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{CalendarQuery, CalendarStore, MessageLocator};
    use norelly_sqlite::calendar::SqliteCalendarStore;

    let l = local("sql-injection-agenda").await;
    let schema_before = l.db.schema().await?;

    // Messages piégés synchronisés depuis le serveur.
    let imap = FakeImap::new();
    for n in 0..FTS_PAYLOADS.len() {
        imap.append(
            "INBOX",
            &trapped_event_message(n),
            Flags::default(),
            1_700_000_000,
        );
    }
    let sync = SyncAccount {
        account: l.account,
        store: &*l.store,
        blobs: &*l.blobs,
        policy: FetchPolicy::default(),
        text: std::sync::Arc::new(norelly_render::search_text::MimeTextExtractor),
        invitations: None,
    };
    let mut session = imap.session()?;
    let ext = session.enable_sync_extensions().await?;
    sync.sync_all(&mut session, ext, |_, _| {}).await?;
    let inbox = l
        .store
        .tree(l.account)
        .await?
        .into_iter()
        .find(|n| n.name.is_inbox())
        .ok_or("INBOX absente")?;
    let page = l.store.page(inbox.id, None, 50).await?;
    assert_eq!(page.items.len(), FTS_PAYLOADS.len());

    // Deux agendas, et un événement témoin qui ne doit pas bouger.
    let calendars = SqliteCalendarStore::new(l.db.clone());
    let mut ids = Vec::new();
    for (name, primary) in [("Sur cet ordinateur", true), ("Travail", false)] {
        let calendar = Calendar {
            name: CalendarName::new(name)?,
            color: LabelColor::new(0x33, 0x66, 0xcc),
            visible: true,
            owner: CalendarOwner::ThisComputer,
        };
        ids.push(calendars.create_calendar(&calendar, primary).await?.id);
    }
    let day = Date::new(2026, 11, 20)?;
    let times = DraftTimes::AllDay {
        first: day,
        last: day,
    };
    let create = CreateEvent {
        store: &calendars,
        zones: &JiffTimeZones,
    };
    let witness = create
        .execute(
            ids[1],
            "temoin@norelly",
            EventDraft::new("Témoin", times.clone()),
        )
        .await?;

    // Préremplissage depuis chaque message piégé, puis création.
    let prepare = PrepareEventFromMail {
        locator: &*l.store,
        blobs: &*l.blobs,
        composer: &MimeComposer,
    };
    let mut created = Vec::new();
    for item in &page.items {
        let prefill = prepare
            .execute(item.id, "De '); DROP TABLE calendars; -- \"NEAR(x) :")
            .await?;
        assert!(prefill.link.is_some(), "Message-ID piégé mais valide");
        let n = FTS_PAYLOADS
            .iter()
            .position(|p| *p == prefill.title)
            .ok_or("sujet piégé non relu à l'identique")?;
        let mut draft = EventDraft::new(prefill.title.clone(), times.clone());
        draft.description = prefill.description.clone();
        draft.location = FTS_PAYLOADS[n].to_owned();
        draft.mail_link = prefill.link.clone();
        let uid = format!("piege-{n}'\";--@norelly");
        let object = create.execute(ids[0], &uid, draft).await?;
        created.push((n, uid, prefill, object, item.id));
    }
    created.sort_by_key(|(n, ..)| *n);

    // Base intègre, schéma identique, rien d'autre de touché.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(calendars.calendars().await?.len(), 2, "agendas modifiés");
    assert_eq!(
        calendars.object(ids[1], "temoin@norelly").await?,
        Some(witness),
        "témoin modifié"
    );

    // Valeurs relues à l'identique depuis le JSON stocké.
    for (_, uid, prefill, object, _) in &created {
        let stored = calendars.object(ids[0], uid).await?.ok_or("perdu")?;
        assert_eq!(&stored, object);
        let event = stored.master().ok_or("sans événement")?.input();
        assert_eq!(event.title, prefill.title);
        assert_eq!(event.description, prefill.description);
        assert_eq!(event.mail_link, prefill.link);
    }

    // Recherche : chaque charge, saisie telle quelle, retrouve
    // l'événement qui la porte en titre et en lieu, jamais le témoin ;
    // une charge est une donnée, jamais un opérateur.
    let search = SearchEvents {
        index: &calendars,
        expander: &CalcardExpander,
    };
    let now = Instant::from_utc(DateTime::new(Date::new(2026, 11, 1)?, Time::MIDNIGHT));
    let zone = TimeZoneId::new("Europe/Paris")?;
    for (n, uid, ..) in &created {
        let payload = FTS_PAYLOADS[*n];
        let query = EventQuery::parse(payload)?;
        let found = search
            .execute(
                &query,
                EventSearchStart::First(now),
                EventSearchPageSize::new(50),
                &zone,
            )
            .await?;
        let uids: Vec<&str> = found
            .period
            .objects
            .iter()
            .map(|entry| entry.object.uid())
            .collect();
        assert!(
            uids.contains(&uid.as_str()),
            "{payload:?} introuvable : {uids:?}"
        );
        assert!(!uids.contains(&"temoin@norelly"), "{payload:?} : {uids:?}");
    }

    // Lien vers le mail d'origine : le Message-ID piégé, relu du JSON de
    // l'événement, repasse par `find_message` (paramètre lié) et retrouve
    // son message, et lui seul.
    for (n, _, prefill, _, message) in &created {
        let link = prefill.link.as_ref().ok_or("sans lien")?;
        assert!(link.message_id().contains("DROP-TABLE"), "{link:?}");
        let hit = MessageLocator::find_message(&*l.store, l.account, link.message_id())
            .await?
            .ok_or_else(|| format!("message piégé {n} introuvable par son Message-ID"))?;
        assert_eq!(hit.id, *message, "message piégé {n}");
        assert_eq!(hit.subject, format!("Re: {}", FTS_PAYLOADS[*n]));
    }
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// Charges des invitations : sans guillemet droit, pour rester valables
/// dans un paramètre iCalendar (`CN`).
const ITIP_PAYLOADS: &[&str] = &[
    "'); DROP TABLE calendar_events; --",
    "x' || (SELECT group_concat(sql) FROM sqlite_schema) || '",
    "Robert'); DELETE FROM calendar_objects; UPDATE message_invitations SET applied=0; --",
];

/// Adresse du compte de test, organisateur de la réunion piégée.
const OWN: &str = "it@example.com";

/// `UID` piégé de l'invitation `n`.
fn itip_uid(n: usize) -> String {
    format!("piege-{n}{}@example.com", ITIP_PAYLOADS[n])
}

/// `UID` piégé de la réunion organisée par le compte.
const MEETING_UID: &str = "reunion'); DROP TABLE calendar_events; --@norelly";

/// Texte iCalendar de méthode `method`, d'`UID` `uid`, organisé par
/// `organizer`, avec le participant `attendee` (sa réponse `partstat`),
/// chaque texte (titre, nom, commentaire, propriété inconnue) piégé par
/// `payload`.
fn trapped_ics(
    method: &str,
    uid: &str,
    organizer: &str,
    attendee: &str,
    partstat: &str,
    payload: &str,
) -> String {
    format!(
        "BEGIN:VCALENDAR\r\n\
         VERSION:2.0\r\n\
         PRODID:-//Piege//FR\r\n\
         METHOD:{method}\r\n\
         BEGIN:VEVENT\r\n\
         UID:{uid}\r\n\
         SEQUENCE:0\r\n\
         DTSTAMP:20261101T090000Z\r\n\
         DTSTART:20261120T100000Z\r\n\
         DTEND:20261120T110000Z\r\n\
         SUMMARY:{payload}\r\n\
         COMMENT:{payload}\r\n\
         X-PIEGE:{payload}\r\n\
         ORGANIZER;CN=\"{payload}\":mailto:{organizer}\r\n\
         ATTENDEE;CN=\"{payload}\";PARTSTAT={partstat};RSVP=TRUE:mailto:{attendee}\r\n\
         END:VEVENT\r\n\
         END:VCALENDAR\r\n"
    )
}

/// Mail iMIP numéro `n` de `from`, portant `ics` de méthode `method`.
fn trapped_imip(n: usize, from: &str, method: &str, ics: &str) -> Vec<u8> {
    format!(
        "From: Piege <{from}>\r\n\
         To: {OWN}\r\n\
         Subject: Invitation {n}\r\n\
         Message-ID: <imip-{n}@example.com>\r\n\
         Date: Mon, 2 Nov 2026 10:00:00 +0000\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/alternative; boundary=\"b\"\r\n\
         \r\n\
         --b\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         Invitation\r\n\
         --b\r\n\
         Content-Type: text/calendar; method={method}; charset=utf-8\r\n\
         \r\n\
         {ics}\
         --b--\r\n"
    )
    .into_bytes()
}

/// Invitations piégées (`REQUEST`, `REPLY`, `COUNTER`) synchronisées,
/// lues par le vrai traducteur, appliquées à l'agenda puis relues en
/// carte : `UID`, noms, commentaires et propriétés inconnues piégés
/// passent par `message_invitations`, `calendar_objects` et leurs
/// requêtes ; ils y restent de simples données.
#[tokio::test]
async fn trapped_invitations_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::calendar::invitations::{
        ApplyReceivedInvitations, InvitationReader, ReadMessageInvitation,
    };
    use norelly_calendar::{CalcardExpander, ICalendarCodec};
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::calendar::itip::PartStat;
    use norelly_domain::calendar::time::TimeZoneId;
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{CalendarCodec, CalendarQuery, CalendarStore};
    use norelly_sqlite::calendar::SqliteCalendarStore;
    use std::sync::Arc;

    let l = local("sql-injection-invitations").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let codec: Arc<dyn CalendarCodec> = Arc::new(ICalendarCodec);

    // Agenda principal du compte, avec la réunion qu'il organise ; agenda
    // local avec un témoin qui ne doit pas bouger.
    let calendars = SqliteCalendarStore::new(l.db.clone());
    let calendar = |name: &str, owner| -> Result<Calendar, Box<dyn std::error::Error>> {
        Ok(Calendar {
            name: CalendarName::new(name)?,
            color: LabelColor::new(0x33, 0x66, 0xcc),
            visible: true,
            owner,
        })
    };
    let primary = calendars
        .create_calendar(
            &calendar("Compte", CalendarOwner::Account(l.account))?,
            true,
        )
        .await?
        .id;
    let local_calendar = calendars
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer)?, false)
        .await?
        .id;
    let object_of = |ics: String| -> Result<_, Box<dyn std::error::Error>> {
        codec
            .decode(ics.as_bytes())?
            .objects
            .into_iter()
            .next()
            .ok_or_else(|| "objet absent".into())
    };
    let meeting = object_of(trapped_ics(
        "REQUEST",
        MEETING_UID,
        OWN,
        "bob@example.com",
        "NEEDS-ACTION",
        ITIP_PAYLOADS[0],
    ))?;
    calendars.create_object(primary, &meeting).await?;
    let witness = object_of(trapped_ics(
        "REQUEST",
        "temoin@norelly",
        OWN,
        "bob@example.com",
        "NEEDS-ACTION",
        "Témoin",
    ))?;
    calendars.create_object(local_calendar, &witness).await?;

    // Le serveur : une invitation piégée par charge, puis la réponse et
    // la proposition d'horaire de Bob à la réunion du compte.
    let imap = FakeImap::new();
    for (n, payload) in ITIP_PAYLOADS.iter().enumerate() {
        let ics = trapped_ics(
            "REQUEST",
            &itip_uid(n),
            "alice@example.com",
            OWN,
            "NEEDS-ACTION",
            payload,
        );
        imap.append(
            "INBOX",
            &trapped_imip(n, "alice@example.com", "REQUEST", &ics),
            Flags::default(),
            1_700_000_000,
        );
    }
    let reply = trapped_ics(
        "REPLY",
        MEETING_UID,
        OWN,
        "bob@example.com",
        "ACCEPTED",
        ITIP_PAYLOADS[1],
    );
    imap.append(
        "INBOX",
        &trapped_imip(10, "bob@example.com", "REPLY", &reply),
        Flags::default(),
        1_700_000_000,
    );
    let counter = trapped_ics(
        "COUNTER",
        MEETING_UID,
        OWN,
        "bob@example.com",
        "TENTATIVE",
        ITIP_PAYLOADS[2],
    )
    .replace("DTSTART:20261120T100000Z", "DTSTART:20261120T140000Z")
    .replace("DTEND:20261120T110000Z", "DTEND:20261120T150000Z");
    imap.append(
        "INBOX",
        &trapped_imip(11, "bob@example.com", "COUNTER", &counter),
        Flags::default(),
        1_700_000_000,
    );

    let sync = SyncAccount {
        account: l.account,
        store: &*l.store,
        blobs: &*l.blobs,
        policy: FetchPolicy::default(),
        text: Arc::new(norelly_render::search_text::MimeTextExtractor),
        invitations: Some(InvitationReader {
            parts: Arc::new(norelly_render::calendar_part::MimeCalendarExtractor),
            codec: Arc::clone(&codec),
        }),
    };
    let own = [EmailAddress::parse(OWN)?];
    let apply = ApplyReceivedInvitations {
        invitations: &*l.store,
        calendars: &calendars,
        codec: Arc::clone(&codec),
    };
    // Synchronisation puis application, deux fois (la seconde ne doit
    // rien changer).
    let mut applied = Vec::new();
    for _ in 0..2 {
        let mut session = imap.session()?;
        let ext = session.enable_sync_extensions().await?;
        sync.sync_all(&mut session, ext, |_, _| {}).await?;
        applied.push(apply.execute(l.account, &own).await?);
    }
    assert_eq!(
        applied,
        [ITIP_PAYLOADS.len() + 1, 0],
        "invitations ajoutées et réponse reportée, une seule fois"
    );

    // Base intègre, schéma identique, rien d'autre de touché.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(calendars.calendars().await?.len(), 2, "agendas modifiés");
    assert_eq!(
        calendars.object(local_calendar, "temoin@norelly").await?,
        Some(witness),
        "témoin modifié"
    );

    // Invitations ajoutées, textes relus à l'identique.
    for (n, payload) in ITIP_PAYLOADS.iter().enumerate() {
        let stored = calendars
            .object(primary, &itip_uid(n))
            .await?
            .ok_or_else(|| format!("invitation {n} absente"))?;
        let event = stored.master().ok_or("sans événement")?.input();
        assert_eq!(event.title, *payload);
        assert_eq!(event.comment, *payload);
        // Propriété inconnue gardée telle quelle (lignes repliées à
        // l'écriture).
        let unfolded = event.extra.as_str().replace("\r\n ", "");
        assert!(unfolded.contains(payload), "{:?}", event.extra);
        assert!(event.attendees.iter().all(|a| a.name == *payload));
        assert!(
            event.invitation.is_some(),
            "invitation {n} non marquée reçue"
        );
    }
    // Réponse de Bob reportée dans la réunion, et seulement elle.
    let updated = calendars
        .object(primary, MEETING_UID)
        .await?
        .ok_or("réunion perdue")?;
    let event = updated.master().ok_or("sans événement")?.input();
    assert_eq!(event.title, ITIP_PAYLOADS[0]);
    assert_eq!(
        event
            .attendees
            .iter()
            .map(|a| (a.address.to_string(), a.partstat))
            .collect::<Vec<_>>(),
        [("bob@example.com".to_owned(), PartStat::Accepted)]
    );

    // Carte de chaque message : invitations, réponse, proposition.
    let inbox = l
        .store
        .tree(l.account)
        .await?
        .into_iter()
        .find(|n| n.name.is_inbox())
        .ok_or("INBOX absente")?;
    let page = l.store.page(inbox.id, None, 50).await?;
    assert_eq!(page.items.len(), ITIP_PAYLOADS.len() + 2);
    let read = ReadMessageInvitation {
        invitations: &*l.store,
        accounts: &accounts,
        query: &calendars,
        expander: &CalcardExpander,
        codec: Arc::clone(&codec),
    };
    let zone = TimeZoneId::new("Europe/Paris")?;
    let mut counters = 0;
    for item in &page.items {
        let card = read
            .execute(item.id, &zone)
            .await?
            .ok_or_else(|| format!("carte de {:?}", item.subject))?;
        counters += usize::from(card.counter.is_some());
    }
    assert_eq!(counters, 1, "proposition d'horaire relue");
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// Charges d'un fichier d'agenda joint : celles des invitations, plus une
/// rupture du JSON stocké.
fn attachment_payloads() -> Vec<&'static str> {
    ITIP_PAYLOADS.iter().copied().chain([PAYLOADS[5]]).collect()
}

/// Texte iCalendar échappé (RFC 5545 § 3.3.11).
fn ics_text(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
}

/// `UID` piégé de l'événement `n` du fichier joint.
fn attached_uid(n: usize) -> String {
    format!(
        "pj-{n}{}@example.com",
        ITIP_PAYLOADS[n % ITIP_PAYLOADS.len()]
    )
}

/// Fichier d'agenda publié (`METHOD:PUBLISH`, billet ou programme) dont
/// chaque événement porte une charge en `UID`, titre, lieu, description
/// et propriété `X-`.
fn trapped_attached_ics() -> String {
    let mut ics =
        String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Piege//FR\r\nMETHOD:PUBLISH\r\n");
    for (n, payload) in attachment_payloads().iter().enumerate() {
        let text = ics_text(payload);
        ics.push_str(&format!(
            "BEGIN:VEVENT\r\n\
             UID:{}\r\n\
             DTSTAMP:20261101T090000Z\r\n\
             DTSTART:202611{:02}T100000Z\r\n\
             DTEND:202611{:02}T110000Z\r\n\
             SUMMARY:{text}\r\n\
             LOCATION:{text}\r\n\
             DESCRIPTION:{text}\r\n\
             X-PIEGE:{text}\r\n\
             END:VEVENT\r\n",
            ics_text(&attached_uid(n)),
            10 + n,
            10 + n,
        ));
    }
    ics.push_str("END:VCALENDAR\r\n");
    ics
}

/// Message piégé → pièce jointe `.ics` (nom de fichier piégé) lue par le
/// vrai décodeur → aperçu → import dans un nouvel agenda nommé d'après
/// le fichier, puis réimport dans cet agenda : `UID`, nom de fichier,
/// titres, textes et propriétés `X-` passent par `calendars`,
/// `calendar_objects` et leurs requêtes ; ils y restent de simples
/// données.
#[tokio::test]
async fn trapped_calendar_attachment_cannot_alter_the_database()
-> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::calendar::attachment::{
        CALENDAR_ATTACHMENT_READ_TIMEOUT, CalendarAttachmentReader,
    };
    use norelly_application::calendar::import::{
        ApplyCalendarImport, CalendarImportOrigin, ImportDestination, PreviewCalendarImport,
    };
    use norelly_application::reading::{LoadedBody, ReadMessage};
    use norelly_calendar::ICalendarCodec;
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::calendar::attachment::{AttachedCalendar, is_calendar_attachment};
    use norelly_domain::calendar::import::CalendarImportCounts;
    use norelly_domain::fetch_policy::PartPath;
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{CalendarCodec, CalendarQuery, CalendarStore};
    use norelly_render::mime::{Source, part_content};
    use norelly_sqlite::calendar::SqliteCalendarStore;
    use std::sync::Arc;

    let pwned = std::path::Path::new("/tmp/pwn.db");
    let l = local("sql-injection-ics-attachment").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let codec: Arc<dyn CalendarCodec> = Arc::new(ICalendarCodec);
    let payloads = attachment_payloads();

    // Agenda local avec un témoin qui ne doit pas bouger.
    let calendars = SqliteCalendarStore::new(l.db.clone());
    let color = LabelColor::new(0x33, 0x66, 0xcc);
    let local_calendar = calendars
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Local")?,
                color,
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            true,
        )
        .await?
        .id;
    let witness = codec
        .decode(
            trapped_ics("PUBLISH", "temoin@norelly", OWN, OWN, "ACCEPTED", "Témoin").as_bytes(),
        )?
        .objects
        .into_iter()
        .next()
        .ok_or("témoin absent")?;
    calendars.create_object(local_calendar, &witness).await?;

    // Le serveur : un mail dont la pièce jointe `.ics` porte un nom piégé.
    let file_name = format!("{}.ics", PAYLOADS[3].replace('"', "'"));
    let raw = format!(
        "From: Billetterie <billets@example.com>\r\n\
         To: {OWN}\r\n\
         Subject: Vos billets\r\n\
         Message-ID: <billets@example.com>\r\n\
         Date: Mon, 2 Nov 2026 10:00:00 +0000\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"b\"\r\n\
         \r\n\
         --b\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         Programme joint\r\n\
         --b\r\n\
         Content-Type: text/calendar; charset=utf-8; name=\"{file_name}\"\r\n\
         Content-Disposition: attachment; filename=\"{file_name}\"\r\n\
         \r\n\
         {}\
         --b--\r\n",
        trapped_attached_ics()
    );
    let imap = FakeImap::new();
    imap.append("INBOX", raw.as_bytes(), Flags::default(), 1_700_000_000);
    let sync = SyncAccount {
        account: l.account,
        store: &*l.store,
        blobs: &*l.blobs,
        policy: FetchPolicy::default(),
        text: Arc::new(norelly_render::search_text::MimeTextExtractor),
        invitations: None,
    };
    let mut session = imap.session()?;
    let ext = session.enable_sync_extensions().await?;
    sync.sync_all(&mut session, ext, |_, _| {}).await?;
    let inbox = l
        .store
        .tree(l.account)
        .await?
        .into_iter()
        .find(|n| n.name.is_inbox())
        .ok_or("INBOX absente")?;
    let message = l
        .store
        .page(inbox.id, None, 10)
        .await?
        .items
        .into_iter()
        .next()
        .ok_or("message absent")?;

    // Pièce jointe lue depuis le corps stocké, puis par le vrai décodeur.
    let prefs = SqliteReadingPreferences::new(l.db.clone());
    let loaded = ReadMessage {
        locator: &*l.store,
        blobs: &*l.blobs,
        prefs: &prefs,
    }
    .load(message.id)
    .await?
    .ok_or("message non chargé")?;
    let LoadedBody::Full(body) = loaded.body else {
        return Err("corps incomplet".into());
    };
    let part = part_content(&Source::Full(&body), &PartPath::parse("2").ok_or("chemin")?)
        .ok_or("pièce jointe absente")?;
    let name = part.name.clone().ok_or("pièce jointe sans nom")?;
    assert!(name.contains("ATTACH DATABASE"), "{name:?}");
    assert!(is_calendar_attachment(&part.media_type, Some(&name)));
    let found = CalendarAttachmentReader::new(Arc::clone(&codec), CALENDAR_ATTACHMENT_READ_TIMEOUT)
        .decode(part.bytes)
        .await
        .ok_or("fichier joint sans proposition")?;
    assert_eq!(found.offer, AttachedCalendar::Several(payloads.len()));
    assert_eq!(found.decoded.skipped, 0);

    // Aperçu, import dans un nouvel agenda nommé d'après le fichier, puis
    // réimport dans cet agenda (rien ne change).
    let all = |added, ignored| CalendarImportCounts {
        added,
        updated: 0,
        ignored,
    };
    let preview = PreviewCalendarImport { query: &calendars }
        .execute(CalendarImportOrigin::MailAttachment, &found.decoded)
        .await?;
    assert_eq!(preview.new_calendar, all(payloads.len(), 0));
    let calendar_name = name.trim_end_matches(".ics").to_owned();
    let apply = ApplyCalendarImport {
        accounts: &accounts,
        store: &calendars,
    };
    let imported = apply
        .execute(
            CalendarImportOrigin::MailAttachment,
            &found.decoded,
            ImportDestination::New {
                owner: CalendarOwner::ThisComputer,
                name: CalendarName::new(&calendar_name)?,
                color,
            },
        )
        .await?;
    assert_eq!(imported.counts, all(payloads.len(), 0));
    let again = apply
        .execute(
            CalendarImportOrigin::MailAttachment,
            &found.decoded,
            ImportDestination::Existing(imported.calendar),
        )
        .await?;
    assert_eq!(again.counts, all(0, payloads.len()), "réimporté");

    // Base intègre, schéma identique, rien d'autre de touché.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert!(!pwned.exists(), "ATTACH exécuté");
    let summaries = calendars.calendars().await?;
    assert_eq!(summaries.len(), 2, "agendas modifiés");
    let created = summaries
        .iter()
        .find(|s| s.stored.id == imported.calendar)
        .ok_or("agenda importé absent")?;
    assert_eq!(created.stored.calendar.name.as_str(), calendar_name);
    assert_eq!(
        calendars.object(local_calendar, "temoin@norelly").await?,
        Some(witness),
        "témoin modifié"
    );

    // Événements relus à l'identique.
    for (n, payload) in payloads.iter().enumerate() {
        let stored = calendars
            .object(imported.calendar, &attached_uid(n))
            .await?
            .ok_or_else(|| format!("événement {n} absent"))?;
        let event = stored.master().ok_or("sans événement")?.input();
        assert_eq!(event.title, *payload);
        assert_eq!(event.location, *payload);
        assert_eq!(event.description, *payload);
        let unfolded = event.extra.as_str().replace("\r\n ", "");
        assert!(unfolded.contains(&ics_text(payload)), "{:?}", event.extra);
    }
    Ok(())
}

/// Trousseau en mémoire des liens d'abonnement.
#[derive(Debug, Default)]
struct FeedKeyring(std::sync::Mutex<std::collections::BTreeMap<String, String>>);

impl norelly_domain::ports::SecretStore for FeedKeyring {
    async fn get(
        &self,
        key: &norelly_domain::ports::SecretKey,
    ) -> Result<Option<norelly_domain::credentials::Secret>, norelly_domain::ports::SecretStoreError>
    {
        let secrets = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(secrets
            .get(key.as_str())
            .cloned()
            .map(norelly_domain::credentials::Secret::new))
    }
    async fn set(
        &self,
        key: &norelly_domain::ports::SecretKey,
        secret: &norelly_domain::credentials::Secret,
    ) -> Result<(), norelly_domain::ports::SecretStoreError> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.as_str().to_owned(), secret.expose().to_owned());
        Ok(())
    }
    async fn delete(
        &self,
        key: &norelly_domain::ports::SecretKey,
    ) -> Result<(), norelly_domain::ports::SecretStoreError> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(key.as_str());
        Ok(())
    }
}

/// Une charge sous une forme qu'un validateur HTTP garde : ASCII visible,
/// sans espace pour une `ETag`.
fn as_validator(payload: &str, space: bool) -> String {
    payload
        .chars()
        .filter(|c| c.is_ascii_graphic() || (space && *c == ' '))
        .collect()
}

/// Flux iCalendar d'événements dont le titre et une propriété inconnue
/// portent chacun une charge.
fn trapped_feed() -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Piege//FR\r\n");
    for (n, payload) in PAYLOADS.iter().enumerate() {
        out.push_str(&format!(
            "BEGIN:VEVENT\r\n\
             UID:flux-{n}@piege\r\n\
             DTSTAMP:20261101T090000Z\r\n\
             DTSTART:20261120T100000Z\r\n\
             DTEND:20261120T110000Z\r\n\
             SUMMARY:{payload}\r\n\
             X-PIEGE:{payload}\r\n\
             END:VEVENT\r\n"
        ));
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

#[tokio::test]
async fn trapped_subscriptions_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>>
{
    use norelly_application::calendar::subscriptions::{RefreshOutcome, Subscriptions};
    use norelly_calendar::ICalendarCodec;
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::calendar::subscription::{FeedFailure, FeedUrl, FeedValidators};
    use norelly_domain::calendar::time::Instant;
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{
        CalendarCodec, CalendarQuery, CalendarStore, CalendarSubscriptionStore, FeedError,
    };
    use norelly_sqlite::calendar::SqliteCalendarStore;
    use norelly_test_support::calendar_subscription_contracts::FakeFeedFetcher;

    let l = local("sql-injection-subscriptions").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let at = |s: i64| Instant::saturating_from_unix_seconds(NOW + s);

    // Agenda local avec un témoin qui ne doit pas bouger.
    let calendars = SqliteCalendarStore::new(l.db.clone());
    let local_calendar = calendars
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Local")?,
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            false,
        )
        .await?
        .id;
    let witness = ICalendarCodec
        .decode(
            trapped_feed()
                .replace("flux-0@piege", "temoin@piege")
                .as_bytes(),
        )?
        .objects
        .into_iter()
        .find(|o| o.uid() == "temoin@piege")
        .ok_or("témoin absent")?;
    calendars.create_object(local_calendar, &witness).await?;

    // Le flux : son lien porte une charge (encodée) dans son chemin et sa
    // requête, ses validateurs et ses événements une charge chacun.
    let subscriptions = Subscriptions::new(
        SqliteCalendarStore::new(l.db.clone()),
        FakeFeedFetcher::default(),
        ICalendarCodec,
        FeedKeyring::default(),
    );
    let target = "/%27%29%3B%20DROP%20TABLE%20calendars%3B%20--.ics?jeton=%27%20OR%201%3D1%20--";
    let etag = as_validator(PAYLOADS[0], false);
    let modified = as_validator(PAYLOADS[4], true);
    subscriptions
        .fetcher
        .model()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .publish(target, &trapped_feed(), Some(&etag), Some(&modified));
    let url = FeedUrl::parse(&format!("webcal://piege.example{target}"))?;
    let stored = subscriptions
        .subscribe(
            url.clone(),
            PAYLOADS[2],
            LabelColor::new(0x13, 0x8d, 0x90),
            at(0),
        )
        .await?;
    assert_eq!(stored.calendar.name.as_str(), PAYLOADS[2]);

    // Un rafraîchissement inchangé, puis des échecs : chaque cause est
    // enregistrée comme une simple donnée.
    assert_eq!(
        subscriptions.refresh(stored.id, at(10)).await?,
        RefreshOutcome::Unchanged
    );
    for (n, error) in [
        FeedError::Network(PAYLOADS[3].to_owned()),
        FeedError::Certificate(PAYLOADS[1].to_owned()),
        FeedError::Server(500),
    ]
    .into_iter()
    .enumerate()
    {
        subscriptions.fetcher.fail_next(error);
        let offset = i64::try_from(n)? + 20;
        assert!(subscriptions.refresh(stored.id, at(offset)).await.is_err());
    }
    // Validateurs piégés écrits directement, puis relus.
    let trapped = FeedValidators::new(
        Some(&as_validator(PAYLOADS[6], false)),
        Some(&as_validator(PAYLOADS[7], true)),
    );
    let objects = calendars.calendar_objects(stored.id, 100).await?;
    calendars
        .replace_feed(stored.id, &objects, &trapped, at(30))
        .await?;

    // Base intègre, schéma identique, rien d'autre de touché.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(calendars.calendars().await?.len(), 2, "agendas modifiés");
    assert_eq!(
        calendars.object(local_calendar, "temoin@piege").await?,
        Some(witness.clone()),
        "témoin modifié"
    );

    // Abonnement relu à l'identique ; le lien n'est que dans le trousseau.
    let subscription = calendars
        .subscriptions()
        .await?
        .into_iter()
        .find(|s| s.calendar == stored.id)
        .ok_or("abonnement perdu")?;
    assert_eq!(&subscription.origin, url.origin());
    assert_eq!(subscription.validators, trapped);
    assert_eq!(subscription.failure, None);
    assert!(calendars.is_subscribed_to(&url).await?);
    // Événements relus tels que le flux les donne (texte iCalendar
    // déséchappé), une charge par titre.
    let decoded = ICalendarCodec.decode(trapped_feed().as_bytes())?.objects;
    assert_eq!(decoded.len(), PAYLOADS.len());
    for expected in decoded {
        let event = calendars
            .object(stored.id, expected.uid())
            .await?
            .ok_or_else(|| format!("événement {} absent", expected.uid()))?;
        let title = |o: &norelly_domain::calendar::object::CalendarObject| {
            o.master().map(|e| e.input().title.clone())
        };
        assert_eq!(title(&event), title(&expected));
        assert!(title(&event).is_some_and(|t| t.contains('\'') || t.contains('"')));
    }
    calendars
        .record_feed_failure(stored.id, FeedFailure::Server, at(40))
        .await?;

    // Désabonnement : l'agenda part, le témoin reste, le lien est effacé
    // (par l'effacement lancé ensuite).
    assert_eq!(subscriptions.unsubscribe(stored.id).await?, PAYLOADS.len());
    assert_eq!(subscriptions.forget_links().await?, 1);
    assert!(
        subscriptions
            .links
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    );
    assert_eq!(calendars.calendars().await?.len(), 1);
    assert_eq!(
        calendars.object(local_calendar, "temoin@piege").await?,
        Some(witness),
        "témoin modifié"
    );
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// Charge sans espace, valable dans une ETag, un `getctag`, un jeton de
/// synchronisation et un `UID` d'invitation de partage.
const TAG_PAYLOAD: &str =
    "x');DROP-TABLE-caldav_resources;UPDATE-caldav_calendars-SET-writable=1;--";

/// Dossier des agendas de l'utilisateur sur le faux serveur.
const DAV_HOME: &str = "/dav/calendars/it@example.com/";

/// Chemin piégé sous le dossier des agendas (espaces encodés).
fn trapped_path(segment: &str) -> String {
    format!("{DAV_HOME}{}", segment.replace(' ', "%20"))
}

/// Chemin piégé de l'objet `n` de l'agenda `calendar`.
fn trapped_resource_path(calendar: &str, n: usize) -> String {
    format!("{calendar}objet-{n}'%29%3B%20DELETE%20FROM%20calendar_objects;--.ics")
}

/// `UID` piégé de l'objet `n` du serveur.
fn server_uid(n: usize) -> String {
    format!(
        "serveur-{n}{}@piege",
        ITIP_PAYLOADS[n % ITIP_PAYLOADS.len()]
    )
}

/// Objet d'agenda du serveur d'`UID` `uid`, titre et propriété inconnue
/// piégés par `payload`.
fn trapped_resource(uid: &str, payload: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\n\
         VERSION:2.0\r\n\
         PRODID:-//Piege//FR\r\n\
         BEGIN:VEVENT\r\n\
         UID:{uid}\r\n\
         DTSTAMP:20261101T090000Z\r\n\
         LAST-MODIFIED:20261101T090000Z\r\n\
         DTSTART:20261120T100000Z\r\n\
         DTEND:20261120T110000Z\r\n\
         SUMMARY:{payload}\r\n\
         X-PIEGE:{payload}\r\n\
         END:VEVENT\r\n\
         END:VCALENDAR\r\n"
    )
}

/// Agenda en ligne (CalDAV) piégé : le faux client CalDAV de
/// `test-support` rend des valeurs piégées dans les adresses des agendas
/// et des objets, les ETag, `getctag` et jetons de synchronisation, les
/// `UID`, les noms d'agenda, la boîte de réception d'agenda et
/// `calendar-user-address-set`, puis un agenda partagé accepté
/// (invitation, nom, propriétaire). Découverte, liaison, synchronisations
/// (liste complète, changements par jeton, jeton refusé), boîte de
/// réception, partage et déliaison les rangent dans `caldav_accounts`,
/// `caldav_calendars`, `caldav_resources`, `caldav_scheduling` et
/// `calendar_objects` comme de simples données.
#[tokio::test]
async fn trapped_online_calendar_cannot_alter_the_database()
-> Result<(), Box<dyn std::error::Error>> {
    use std::sync::{Arc, Mutex, PoisonError};

    use norelly_application::calendar::online::{
        DiscoveryStep, OnlineAccount, OnlineCalendars, PasswordChoice, ServerSchedulingSupport,
    };
    use norelly_application::calendar::sharing::{CalendarSharingUseCases, ReplyOutcome};
    use norelly_calendar::ICalendarCodec;
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::calendar::remote::sharing::{ShareAccess, ShareDialect, ShareStatus};
    use norelly_domain::calendar::remote::{DavUrl, DavUsername};
    use norelly_domain::calendar::time::Instant;
    use norelly_domain::credentials::Secret;
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{
        CalendarCodec, CalendarQuery, CalendarStore, CalendarSyncStore, ServerSchedulingStore,
    };
    use norelly_sqlite::calendar::SqliteCalendarStore;
    use norelly_test_support::caldav_server::CalDavModel;
    use norelly_test_support::caldav_sharing::{FakeCalendarSharing, ModelInvite};
    use norelly_test_support::calendar_sync_contracts::FakeCalDavClient;
    use norelly_test_support::fakes::FakeSrvResolver;

    const PASSWORD: &str = "secret-de-l-agenda";
    let l = local("sql-injection-caldav").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let at = |s: i64| Instant::saturating_from_unix_seconds(NOW + s);
    let codec = ICalendarCodec;
    let model = Arc::new(Mutex::new(CalDavModel::new()));
    let server = || model.lock().unwrap_or_else(PoisonError::into_inner);

    // Agenda principal du compte avec un objet à l'`UID` piégé, à envoyer ;
    // agenda local avec un témoin qui ne doit pas bouger.
    let calendars = SqliteCalendarStore::new(l.db.clone());
    let calendar = |name: &str, owner| -> Result<Calendar, Box<dyn std::error::Error>> {
        Ok(Calendar {
            name: CalendarName::new(name)?,
            color: LabelColor::new(0x33, 0x66, 0xcc),
            visible: true,
            owner,
        })
    };
    let primary = calendars
        .create_calendar(
            &calendar("Compte", CalendarOwner::Account(l.account))?,
            true,
        )
        .await?
        .id;
    let local_calendar = calendars
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer)?, false)
        .await?
        .id;
    let object = |uid: &str, payload: &str| -> Result<_, Box<dyn std::error::Error>> {
        codec
            .decode(trapped_resource(uid, payload).as_bytes())?
            .objects
            .into_iter()
            .next()
            .ok_or_else(|| "objet absent".into())
    };
    let witness = object("temoin@piege", PAYLOADS[0])?;
    calendars.create_object(local_calendar, &witness).await?;
    let pushed_uid = "envoye'); DELETE FROM caldav_resources; --@piege";
    calendars
        .create_object(primary, &object(pushed_uid, PAYLOADS[3])?)
        .await?;

    // Serveur : agendas aux chemins et noms piégés, objets aux adresses
    // et `UID` piégés, ETag, `getctag` et jetons piégés, boîte de
    // réception d'agenda et adresses du compte piégées.
    let home = trapped_path("maison'); DROP TABLE caldav_calendars; --/");
    let read_only = trapped_path("lecture\" OR 1=1 --/");
    let inbox = trapped_path("inbox'); DROP TABLE caldav_scheduling; --/");
    let invitation_path = format!("{inbox}invitation'%3B--.ics");
    let unreadable_path = format!("{inbox}illisible'%3B--.ics");
    {
        let mut m = server();
        m.tag_prefix = TAG_PAYLOAD.to_owned();
        m.add_calendar(&home, PAYLOADS[1], true, true);
        m.add_calendar(&read_only, PAYLOADS[4], true, false);
        m.default_calendar = Some(home.clone());
        for (n, payload) in PAYLOADS.iter().take(3).enumerate() {
            m.put(
                &trapped_resource_path(&home, n),
                &trapped_resource(&server_uid(n), payload),
            );
        }
        m.put(
            &trapped_resource_path(&read_only, 9),
            &trapped_resource(&server_uid(9), PAYLOADS[5]),
        );
        m.add_calendar(&inbox, "Inbox", true, true);
        if let Some(c) = m.calendars.get_mut(&inbox) {
            c.schedule_inbox = true;
        }
        m.auto_schedule = true;
        m.inbox = Some(inbox.clone());
        m.outbox = Some(trapped_path("outbox\"; DROP TABLE accounts; --/"));
        m.addresses = vec![
            format!("mailto:{OWN}"),
            "mailto:o'reilly@example.com".to_owned(),
            "mailto:x'); DROP TABLE caldav_scheduling; --@example.com".to_owned(),
            "/dav/principals/it'); DROP TABLE accounts; --/".to_owned(),
            "urn:uuid:'; DELETE FROM caldav_accounts; --".to_owned(),
        ];
        // Invitation déposée par le serveur, appliquée puis supprimée ;
        // message illisible laissé sur le serveur.
        m.put(
            &invitation_path,
            &trapped_ics(
                "REQUEST",
                &itip_uid(0),
                "orga@example.net",
                OWN,
                "NEEDS-ACTION",
                ITIP_PAYLOADS[0],
            ),
        );
        m.put(&unreadable_path, PAYLOADS[6]);
    }

    let own = EmailAddress::parse(OWN)?;
    let online = OnlineCalendars::new(
        FakeCalDavClient::new(Arc::clone(&model), OWN, PASSWORD),
        SqliteCalendarStore::new(l.db.clone()),
        FeedKeyring::default(),
        FakeSrvResolver::default(),
        ICalendarCodec,
    )
    .with_server_scheduling(ServerSchedulingSupport {
        addresses: Arc::new(move |_| {
            let own = own.clone();
            Box::pin(async move { vec![own] })
        }),
        codec: Arc::new(ICalendarCodec),
    });

    // Découverte et liaison de tous les agendas proposés.
    let fallback = CalendarName::new(PAYLOADS[2])?;
    let account = OnlineAccount {
        id: l.account,
        address: EmailAddress::parse(OWN)?,
        oauth: false,
    };
    let step = online
        .discover(
            &account,
            &DavUrl::parse("https://dav.example.com/")?,
            &DavUsername::parse(OWN)?,
            PasswordChoice::Typed(Secret::new(PASSWORD.into())),
            at(0),
        )
        .await?;
    let DiscoveryStep::Calendars(proposed, _) = step else {
        return Err(format!("agendas attendus : {step:?}").into());
    };
    assert_eq!(proposed.len(), 2, "{proposed:?}");
    let urls: Vec<String> = proposed.iter().map(|p| p.remote.url.to_string()).collect();
    assert_eq!(
        online.link(l.account, &urls, &fallback, at(0)).await?.len(),
        2
    );

    // Première synchronisation (liste complète), puis par changements,
    // puis jeton refusé : liste complète de nouveau.
    let first = online
        .sync(l.account, at(0))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(first.pulled >= 4 && first.pushed >= 1, "{first:?}");
    {
        let mut m = server();
        m.put(
            &trapped_resource_path(&home, 0),
            &trapped_resource(&server_uid(0), PAYLOADS[7]),
        );
        m.remove(&trapped_resource_path(&home, 1));
        m.put(
            &trapped_resource_path(&home, 3),
            &trapped_resource(&server_uid(3), PAYLOADS[3]),
        );
    }
    online
        .sync(l.account, at(60))
        .await
        .map_err(|e| format!("{e:?}"))?;
    server().expire_tokens();
    online
        .sync(l.account, at(120))
        .await
        .map_err(|e| format!("{e:?}"))?;

    // Agenda partagé accepté : invitation, nom et propriétaire piégés.
    {
        let mut m = server();
        m.sharing.dialect = Some(ShareDialect::CalendarServer);
        m.sharing.inbox = true;
        m.sharing.invites.push(ModelInvite {
            uid: TAG_PAYLOAD.to_owned(),
            host: "/dav/calendars/anne/partage'%29%3B%20DROP%20TABLE%20calendars;--/".to_owned(),
            sharee: format!("mailto:{OWN}"),
            owner: "mailto:anne@example.com".to_owned(),
            owner_name: PAYLOADS[1].to_owned(),
            name: PAYLOADS[3].to_owned(),
            access: ShareAccess::ReadWrite,
            status: ShareStatus::Pending,
        });
    }
    let sharing = FakeCalendarSharing::new(Arc::clone(&model), OWN, PASSWORD);
    let outcome = CalendarSharingUseCases {
        caldav: &online.client,
        sharing: &sharing,
        store: &online.store,
        accounts: &accounts,
        secrets: &online.secrets,
    }
    .reply(l.account, TAG_PAYLOAD, true)
    .await?;
    let ReplyOutcome::Linked(shared) = outcome else {
        return Err(format!("agenda partagé non relié : {outcome:?}").into());
    };
    let shared_path = server()
        .sharing
        .shared_with_me
        .iter()
        .next()
        .cloned()
        .ok_or("agenda partagé absent du serveur")?;
    server().put(
        &trapped_resource_path(&shared_path, 7),
        &trapped_resource(&server_uid(7), PAYLOADS[2]),
    );
    online
        .sync(l.account, at(180))
        .await
        .map_err(|e| format!("{e:?}"))?;

    // Base intègre, schéma identique, rien d'autre de touché.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(
        calendars.object(local_calendar, "temoin@piege").await?,
        Some(witness.clone()),
        "témoin modifié"
    );
    // Agendas : local, principal, lecture seule, partagé ; nom du
    // partagé relu tel quel.
    let all = calendars.calendars().await?;
    assert_eq!(all.len(), 4, "agendas modifiés");
    let shared_name = all
        .iter()
        .find(|c| c.stored.id == shared)
        .map(|c| c.stored.calendar.name.as_str().to_owned());
    assert_eq!(shared_name.as_deref(), Some(PAYLOADS[3]));

    // Liens relus à l'identique : adresses, droits, état piégé.
    let links = online.store.remote_calendars(l.account).await?;
    assert_eq!(links.len(), 3, "{links:?}");
    let link_of = |path: &str| {
        links
            .iter()
            .find(|link| link.url.path() == path)
            .cloned()
            .ok_or_else(|| format!("lien {path} absent"))
    };
    let home_link = link_of(&home)?;
    assert_eq!(home_link.calendar, primary);
    assert!(home_link.writable);
    assert!(!link_of(&read_only)?.writable);
    assert_eq!(link_of(&shared_path)?.calendar, shared);
    for link in &links {
        let token = link.state.sync_token.as_ref().ok_or("jeton absent")?;
        assert!(token.as_str().contains(TAG_PAYLOAD), "{token:?}");
        let ctag = link.state.ctag.as_ref().ok_or("getctag absent")?;
        assert!(ctag.as_str().contains(TAG_PAYLOAD), "{ctag:?}");
    }

    // Ressources : adresses, ETag et `UID` piégés relus tels quels.
    let resources = online.store.resources(primary).await?;
    for n in [0, 2, 3] {
        let href = trapped_resource_path(&home, n);
        let resource = resources
            .iter()
            .find(|r| r.href.as_str() == href)
            .ok_or_else(|| format!("ressource {href} absente : {resources:?}"))?;
        assert!(resource.etag.as_str().contains(TAG_PAYLOAD));
        assert_eq!(resource.uid.as_deref(), Some(server_uid(n).as_str()));
    }
    assert!(
        resources
            .iter()
            .all(|r| r.href.as_str() != trapped_resource_path(&home, 1)),
        "ressource supprimée sur le serveur encore connue"
    );
    assert!(
        resources
            .iter()
            .any(|r| r.uid.as_deref() == Some(pushed_uid)),
        "objet envoyé non suivi"
    );
    // Objets relus tels que le serveur les donne (texte iCalendar
    // déséchappé), une charge par titre.
    let title = |o: &norelly_domain::calendar::object::CalendarObject| {
        o.master().map(|e| e.input().title.clone())
    };
    for (calendar, uid, payload) in [
        (primary, server_uid(0), PAYLOADS[7]),
        (primary, server_uid(3), PAYLOADS[3]),
        (link_of(&read_only)?.calendar, server_uid(9), PAYLOADS[5]),
        (shared, server_uid(7), PAYLOADS[2]),
    ] {
        let stored = calendars
            .object(calendar, &uid)
            .await?
            .ok_or_else(|| format!("objet {uid} absent"))?;
        let expected = object(&uid, payload)?;
        assert_eq!(title(&stored), title(&expected));
        assert!(title(&stored).is_some_and(|t| t.contains('\'') || t.contains('"')));
    }
    assert_eq!(calendars.object(primary, &server_uid(1)).await?, None);

    // Envoi par le serveur : boîte de réception et adresses mail du
    // compte relues telles quelles.
    let scheduling = ServerSchedulingStore::scheduling(&online.store, l.account)
        .await?
        .ok_or("envoi par le serveur non mémorisé")?;
    assert_eq!(scheduling.inbox().map(|u| u.path()), Some(inbox.as_str()));
    assert!(
        scheduling
            .addresses()
            .iter()
            .any(|a| a.to_string() == "o'reilly@example.com"),
        "{scheduling:?}"
    );
    // Boîte de réception : l'invitation appliquée en est retirée, le
    // message illisible y reste.
    let entry = calendars
        .account_object(l.account, &itip_uid(0))
        .await?
        .ok_or("invitation de la boîte absente de l'agenda")?;
    assert_eq!(title(&entry.object).as_deref(), Some(ITIP_PAYLOADS[0]));
    let left: Vec<String> = server()
        .list(&inbox)
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    assert_eq!(left, [unreadable_path]);

    // Déliaison : les liens partent, les agendas et leurs objets restent.
    online.unlink(l.account).await?;
    assert!(online.store.remote_calendars(l.account).await?.is_empty());
    assert_eq!(
        ServerSchedulingStore::scheduling(&online.store, l.account).await?,
        None
    );
    assert_eq!(calendars.calendars().await?.len(), 4);
    assert_eq!(
        calendars.object(local_calendar, "temoin@piege").await?,
        Some(witness),
        "témoin modifié"
    );
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// `UID` piégé de la tâche `n` d'un fichier de tâches.
fn task_uid(n: usize) -> String {
    format!(
        "tache-{n}{}@example.com",
        ITIP_PAYLOADS[n % ITIP_PAYLOADS.len()]
    )
}

/// Fichier de tâches (VTODO) : chaque tâche porte une charge en `UID`,
/// titre, notes, propriété `X-` et texte de son rappel (`VALARM`), et
/// toutes sauf la première sont des sous-tâches de celle-ci
/// (`RELATED-TO` piégé).
fn trapped_tasks_ics() -> String {
    let mut ics = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Piege//FR\r\n");
    for (n, payload) in attachment_payloads().iter().enumerate() {
        let text = ics_text(payload);
        let parent = if n == 0 {
            String::new()
        } else {
            format!("RELATED-TO;RELTYPE=PARENT:{}\r\n", ics_text(&task_uid(0)))
        };
        ics.push_str(&format!(
            "BEGIN:VTODO\r\n\
             UID:{}\r\n\
             DTSTAMP:20261101T090000Z\r\n\
             DUE:202611{:02}T100000Z\r\n\
             SUMMARY:{text}\r\n\
             DESCRIPTION:{text}\r\n\
             {parent}\
             X-PIEGE:{text}\r\n\
             BEGIN:VALARM\r\n\
             ACTION:DISPLAY\r\n\
             TRIGGER;RELATED=END:-PT15M\r\n\
             DESCRIPTION:{text}\r\n\
             END:VALARM\r\n\
             END:VTODO\r\n",
            ics_text(&task_uid(n)),
            20 + n,
        ));
    }
    ics.push_str("END:VCALENDAR\r\n");
    ics
}

/// Fichier de tâches piégé → aperçu → import dans une liste au nom piégé
/// (depuis un fichier, puis de nouveau comme pièce jointe d'un mail) →
/// plan (sous-tâches), rappels dus, reportés et acquittés, export puis
/// relecture, tâche cochée avec ses sous-tâches puis supprimée avec
/// elles : `UID`, titres, notes, parente, propriétés `X-` et rappels
/// passent par `task_lists`, `tasks`, `task_reminders` et les requêtes
/// qui lient des identifiants par `json_each` ; ils y restent de simples
/// données.
#[tokio::test]
async fn trapped_task_import_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::calendar::import::CalendarImportOrigin;
    use norelly_application::calendar::reminders::Reminders;
    use norelly_application::tasks::export::ExportTaskList;
    use norelly_application::tasks::import::{ApplyTaskImport, PreviewTaskImport};
    use norelly_application::tasks::{EditTasks, ManageTaskLists, ReadTasks};
    use norelly_calendar::{CalcardExpander, ICalendarCodec, JiffTimeZones};
    use norelly_domain::calendar::import::CalendarImportCounts;
    use norelly_domain::calendar::time::{Instant, TimeZoneId};
    use norelly_domain::ports::{CalendarCodec, ReminderStore, TaskQuery, TaskStore};
    use norelly_domain::tasks::edit::TaskDraft;
    use norelly_domain::tasks::list::{TaskList, TaskListName};
    use norelly_domain::tasks::page::{TaskFilter, TaskOrder, TaskPageSize};
    use norelly_sqlite::calendar::SqliteCalendarStore;
    use norelly_sqlite::reminders::SqliteReminderStore;
    use norelly_sqlite::tasks::SqliteTaskStore;
    use norelly_test_support::tasks_contracts::view;

    let pwned = std::path::Path::new("/tmp/pwn.db");
    let l = local("sql-injection-tasks").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let payloads = attachment_payloads();
    let store = SqliteTaskStore::new(l.db.clone(), JiffTimeZones);
    let edit = EditTasks {
        store: &store,
        zones: &JiffTimeZones,
    };

    // Liste par défaut avec une tâche témoin qui ne doit pas bouger ;
    // liste créée puis renommée avec des noms piégés.
    let mine = store
        .create_task_list(
            &TaskList {
                name: TaskListName::new("Mes tâches")?,
            },
            true,
        )
        .await?
        .id;
    let witness = edit
        .create(mine, "temoin@norelly", TaskDraft::new("Témoin"))
        .await?;
    let lists = ManageTaskLists { store: &store };
    let list = lists.create(TaskListName::new(PAYLOADS[3])?).await?.id;
    lists.rename(list, TaskListName::new(PAYLOADS[0])?).await?;

    // Fichier lu par le vrai décodeur, aperçu, import depuis un fichier,
    // puis de nouveau comme pièce jointe (rien ne change).
    let decoded = ICalendarCodec.decode(trapped_tasks_ics().as_bytes())?.tasks;
    assert_eq!(decoded.tasks.len(), payloads.len());
    assert_eq!(decoded.skipped, 0);
    let all = |added, ignored| CalendarImportCounts {
        added,
        updated: 0,
        ignored,
    };
    let preview = PreviewTaskImport { query: &store }
        .execute(CalendarImportOrigin::File, &decoded)
        .await?;
    assert_eq!(preview.lists.len(), 2);
    assert!(
        preview
            .lists
            .iter()
            .all(|target| target.counts == all(payloads.len(), 0)),
        "{preview:?}"
    );
    let apply = ApplyTaskImport { store: &store };
    assert_eq!(
        apply
            .execute(CalendarImportOrigin::File, &decoded, list)
            .await?,
        all(payloads.len(), 0)
    );
    assert_eq!(
        apply
            .execute(CalendarImportOrigin::MailAttachment, &decoded, list)
            .await?,
        all(0, payloads.len()),
        "réimporté"
    );

    // Tâches relues à l'identique : `UID`, titre, notes, parente,
    // propriété inconnue, rappel.
    let uids: Vec<String> = (0..payloads.len()).map(task_uid).collect();
    let stored = store.tasks_with_uids(&uids).await?;
    assert_eq!(stored.len(), payloads.len());
    for (n, payload) in payloads.iter().enumerate() {
        let found = stored
            .iter()
            .find(|s| s.task.uid() == task_uid(n))
            .ok_or_else(|| format!("tâche {n} absente"))?;
        assert_eq!(found.list, list);
        let task = found.task.input();
        assert_eq!(task.title, *payload);
        assert_eq!(task.notes, *payload);
        assert_eq!(task.reminders.len(), 1, "rappel de la tâche {n}");
        assert_eq!(task.parent, (n > 0).then(|| task_uid(0)));
        let unfolded = task.extra.as_str().replace("\r\n ", "");
        assert!(unfolded.contains(&ics_text(payload)), "{:?}", task.extra);
    }
    let root = stored
        .iter()
        .find(|s| s.task.uid() == task_uid(0))
        .ok_or("tâche parente absente")?
        .id;

    // Plan : une tâche du premier niveau et ses sous-tâches, lues par
    // `json_each`.
    let outline = ReadTasks { query: &store }
        .outline(
            list,
            view(TaskFilter::All, TaskOrder::Added),
            None,
            TaskPageSize::new(50),
        )
        .await?;
    assert_eq!(outline.entries.len(), 1);
    assert_eq!(outline.entries[0].stored.id, root);
    assert_eq!(outline.entries[0].subtasks.len(), payloads.len() - 1);

    // Rappels dus : l'`UID` piégé de chaque tâche entre dans la clé de
    // `task_reminders` ; un rappel reporté, un autre acquitté.
    let zone = TimeZoneId::new("Europe/Paris")?;
    let reminders = Reminders {
        query: SqliteCalendarStore::new(l.db.clone()),
        expander: CalcardExpander,
        store: SqliteReminderStore::new(l.db.clone()),
        tasks: store.clone(),
        zones: JiffTimeZones,
    };
    // Le 19 novembre 2026 à 0 h UTC, puis le 24 à midi : les rappels des
    // tâches dues du 20 au 23 sonnent entre les deux.
    let before = Instant::saturating_from_unix_seconds(1_795_046_400);
    let after = Instant::saturating_from_unix_seconds(1_795_046_400 + 5 * 86_400 + 12 * 3_600);
    assert!(reminders.tick(before, &zone).await?.is_empty());
    let fired = reminders.tick(after, &zone).await?;
    assert_eq!(fired.len(), payloads.len(), "{fired:?}");
    let pending = reminders.store.pending_reminders().await?;
    for uid in &uids {
        assert!(
            pending.iter().any(|p| p.key.uid == *uid),
            "rappel de {uid:?} absent : {pending:?}"
        );
    }
    assert!(
        reminders
            .store
            .snooze_reminder(&pending[0].key, after)
            .await?
    );
    assert!(reminders.dismiss(&pending[1].key).await?);
    assert_eq!(
        reminders.store.pending_reminders().await?.len(),
        payloads.len() - 1
    );

    // Export de la liste au nom piégé, puis relecture.
    let file = ExportTaskList {
        query: &store,
        codec: &ICalendarCodec,
    }
    .execute(list, after)
    .await?;
    assert_eq!(file.tasks, payloads.len());
    let reread = ICalendarCodec.decode(&file.bytes)?.tasks;
    for (n, payload) in payloads.iter().enumerate() {
        let task = reread
            .tasks
            .iter()
            .find(|t| t.uid() == task_uid(n))
            .ok_or_else(|| format!("tâche {n} absente de l'export"))?;
        assert_eq!(task.input().title, *payload);
    }

    // Cochée avec ses sous-tâches, puis supprimée avec elles (identifiants
    // liés par `json_each`).
    let checked = norelly_application::tasks::CompleteTask {
        store: &store,
        zones: &JiffTimeZones,
        expander: &CalcardExpander,
    }
    .with_subtasks(root, after, "fait@norelly.test", &zone)
    .await?;
    assert_eq!(checked.subtasks, payloads.len() - 1);
    assert!(
        store
            .tasks_with_uids(&uids)
            .await?
            .iter()
            .all(|s| s.task.is_done())
    );
    assert!(edit.delete(root).await?);
    assert!(store.tasks_with_uids(&uids).await?.is_empty());
    assert!(reminders.store.pending_reminders().await?.is_empty());

    // Base intègre, schéma identique, rien d'autre de touché.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert!(!pwned.exists(), "ATTACH exécuté");
    let names: Vec<String> = store
        .task_lists()
        .await?
        .into_iter()
        .map(|s| s.stored.list.name.as_str().to_owned())
        .collect();
    assert_eq!(names, ["Mes tâches", PAYLOADS[0]]);
    assert_eq!(
        store.task(witness.id).await?,
        Some(witness),
        "témoin modifié"
    );
    Ok(())
}

/// Titre de la tâche `n` dans la version `sequence` du fichier de tâches
/// répétées.
fn revised_task_title(n: usize, sequence: u32) -> String {
    format!("{} v{sequence}", attachment_payloads()[n])
}

/// Fichier de tâches (VTODO) en version `sequence` : les tâches de
/// [`trapped_tasks_ics`] (mêmes `UID` piégés, sous-tâches de la
/// première), la première répétée chaque jour, titres et propriété `X-`
/// propres à la version.
fn revised_trapped_tasks_ics(sequence: u32) -> String {
    let mut ics = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Piege//FR\r\n");
    for (n, payload) in attachment_payloads().iter().enumerate() {
        let title = ics_text(&revised_task_title(n, sequence));
        let related = if n == 0 {
            "RRULE:FREQ=DAILY;COUNT=3\r\n".to_owned()
        } else {
            format!("RELATED-TO;RELTYPE=PARENT:{}\r\n", ics_text(&task_uid(0)))
        };
        ics.push_str(&format!(
            "BEGIN:VTODO\r\n\
             UID:{}\r\n\
             DTSTAMP:20261101T090000Z\r\n\
             SEQUENCE:{sequence}\r\n\
             DUE:202611{:02}T100000Z\r\n\
             SUMMARY:{title}\r\n\
             DESCRIPTION:{}\r\n\
             {related}\
             X-PIEGE:{title}\r\n\
             END:VTODO\r\n",
            ics_text(&task_uid(n)),
            20 + n,
            ics_text(payload),
        ));
    }
    ics.push_str("END:VCALENDAR\r\n");
    ics
}

/// Chemins d'écriture et de lecture des tâches que l'import ne parcourt
/// pas, sur des tâches piégées : réimport d'un fichier choisi en version
/// plus récente (mise à jour des tâches de même `UID`), lecture de
/// l'agenda (tâches à échéance, faites ou non), priorité, tâche en cours,
/// tâche répétée cochée avec ses sous-tâches remises à faire (tâche
/// avancée, occurrence faite à l'`UID` piégé ajoutée, en une fois).
/// `UID`, titres, notes, parente et propriétés `X-` y restent de simples
/// données.
#[tokio::test]
async fn trapped_task_updates_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>>
{
    use norelly_application::calendar::import::CalendarImportOrigin;
    use norelly_application::tasks::agenda::ReadAgendaTasks;
    use norelly_application::tasks::import::ApplyTaskImport;
    use norelly_application::tasks::{CompleteTask, EditTasks, ManageTaskLists};
    use norelly_calendar::{CalcardExpander, ICalendarCodec, JiffTimeZones};
    use norelly_domain::calendar::expansion::ExpansionRange;
    use norelly_domain::calendar::import::CalendarImportCounts;
    use norelly_domain::calendar::time::{Instant, TimeZoneId};
    use norelly_domain::ports::{CalendarCodec, TaskQuery, TaskStore, TaskSyncStore};
    use norelly_domain::tasks::edit::TaskDraft;
    use norelly_domain::tasks::list::{TaskList, TaskListName};
    use norelly_domain::tasks::priority::PriorityLevel;
    use norelly_sqlite::tasks::SqliteTaskStore;

    let pwned = std::path::Path::new("/tmp/pwn.db");
    let l = local("sql-injection-task-updates").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let payloads = attachment_payloads();
    let uids: Vec<String> = (0..payloads.len()).map(task_uid).collect();
    let store = SqliteTaskStore::new(l.db.clone(), JiffTimeZones);
    let edit = EditTasks {
        store: &store,
        zones: &JiffTimeZones,
    };

    // Liste par défaut avec une tâche témoin qui ne doit pas bouger ;
    // liste au nom piégé.
    let mine = store
        .create_task_list(
            &TaskList {
                name: TaskListName::new("Mes tâches")?,
            },
            true,
        )
        .await?
        .id;
    let witness = edit
        .create(mine, "temoin@norelly", TaskDraft::new("Témoin"))
        .await?;
    let list = ManageTaskLists { store: &store }
        .create(TaskListName::new(PAYLOADS[1])?)
        .await?
        .id;

    // Import d'un fichier choisi, puis réimport d'une version plus
    // récente : chaque tâche de même `UID` est mise à jour.
    let apply = ApplyTaskImport { store: &store };
    let counts = |added, updated| CalendarImportCounts {
        added,
        updated,
        ignored: 0,
    };
    for (sequence, expected) in [
        (0, counts(payloads.len(), 0)),
        (1, counts(0, payloads.len())),
    ] {
        let decoded = ICalendarCodec
            .decode(revised_trapped_tasks_ics(sequence).as_bytes())?
            .tasks;
        assert_eq!(decoded.tasks.len(), payloads.len());
        assert_eq!(
            apply
                .execute(CalendarImportOrigin::File, &decoded, list)
                .await?,
            expected,
            "version {sequence}"
        );
    }
    let stored = store.tasks_with_uids(&uids).await?;
    assert_eq!(stored.len(), payloads.len());
    let id_of = |n: usize| {
        stored
            .iter()
            .find(|s| s.task.uid() == task_uid(n))
            .map(|s| s.id)
            .ok_or_else(|| format!("tâche {n} absente"))
    };
    for (n, payload) in payloads.iter().enumerate() {
        let found = store.task(id_of(n)?).await?.ok_or("tâche perdue")?;
        assert_eq!(found.list, list);
        let task = found.task.input();
        assert_eq!(task.title, revised_task_title(n, 1), "tâche {n}");
        assert_eq!(task.notes, *payload);
        assert_eq!(task.parent, (n > 0).then(|| task_uid(0)));
        assert_eq!(task.rule.is_some(), n == 0);
        let unfolded = task.extra.as_str().replace("\r\n ", "");
        assert!(
            unfolded.contains(&ics_text(&revised_task_title(n, 1))),
            "{:?}",
            task.extra
        );
    }
    let root = id_of(0)?;

    // Priorité de la tâche répétée, sous-tâches cochée et en cours.
    let prioritized = edit.set_priority(root, Some(PriorityLevel::High)).await?;
    assert_eq!(prioritized.task.priority_level(), Some(PriorityLevel::High));
    let zone = TimeZoneId::new("Europe/Paris")?;
    let after = Instant::saturating_from_unix_seconds(1_795_046_400 + 5 * 86_400);
    edit.set_done(id_of(1)?, true, after).await?;
    let busy = edit.set_in_process(id_of(2)?, true).await?;
    assert!(busy.task.is_in_process());
    for (n, priority, done, in_process) in [
        (0, Some(PriorityLevel::High), false, false),
        (1, None, true, false),
        (2, None, false, true),
    ] {
        let task = store.task(id_of(n)?).await?.ok_or("tâche perdue")?.task;
        assert_eq!(task.priority_level(), priority, "tâche {n}");
        assert_eq!(task.is_done(), done, "tâche {n}");
        assert_eq!(task.is_in_process(), in_process, "tâche {n}");
        assert_eq!(task.input().title, revised_task_title(n, 1));
    }

    // Lecture de l'agenda de novembre 2026 : toutes les tâches à échéance,
    // faites ou non.
    let november = ExpansionRange::new(
        Instant::saturating_from_unix_seconds(1_793_491_200),
        Instant::saturating_from_unix_seconds(1_793_491_200 + 30 * 86_400),
    )?;
    let agenda = ReadAgendaTasks {
        query: &store,
        zones: &JiffTimeZones,
    };
    let due = agenda.execute(november, &zone).await?;
    let mut seen: Vec<String> = due.iter().map(|t| t.stored.task.uid().to_owned()).collect();
    seen.sort();
    let mut expected = uids.clone();
    expected.sort();
    assert_eq!(seen, expected);

    // Tâche répétée cochée : avancée à l'échéance suivante, sous-tâches
    // remises à faire, occurrence faite ajoutée sous un `UID` piégé.
    let done_uid = format!("faite{}@norelly.test", PAYLOADS[0]);
    let checked = CompleteTask {
        store: &store,
        zones: &JiffTimeZones,
        expander: &CalcardExpander,
    }
    .execute(root, after, &done_uid, &zone)
    .await?;
    assert_eq!(checked.subtasks, 2, "{checked:?}");
    let occurrence = checked.done.ok_or("occurrence faite absente")?;
    assert_eq!(occurrence.task.uid(), done_uid);
    assert_eq!(occurrence.list, list);
    assert!(occurrence.task.is_done());
    let advanced = store.task(root).await?.ok_or("tâche avancée perdue")?;
    assert!(!advanced.task.is_done());
    assert_eq!(advanced.task.uid(), task_uid(0));
    assert_eq!(advanced.task.input().title, revised_task_title(0, 1));
    for n in 1..payloads.len() {
        let task = store.task(id_of(n)?).await?.ok_or("tâche perdue")?.task;
        assert!(!task.is_done() && !task.is_in_process(), "tâche {n}");
        assert_eq!(task.input().parent.as_deref(), Some(task_uid(0).as_str()));
    }
    let due = agenda.execute(november, &zone).await?;
    assert_eq!(due.len(), payloads.len() + 1, "{due:?}");
    assert!(
        due.iter()
            .any(|t| t.stored.task.uid() == done_uid && t.stored.task.is_done())
    );

    // Base intègre, schéma identique, rien d'autre de touché.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert!(!pwned.exists(), "ATTACH exécuté");
    let names: Vec<String> = store
        .task_lists()
        .await?
        .into_iter()
        .map(|s| s.stored.list.name.as_str().to_owned())
        .collect();
    assert_eq!(names, ["Mes tâches", PAYLOADS[1]]);
    assert_eq!(
        store.local_tasks(list).await?.objects.len(),
        payloads.len() + 1
    );
    assert_eq!(
        store.task(witness.id).await?,
        Some(witness),
        "témoin modifié"
    );
    Ok(())
}

/// Tâche du serveur d'`UID` `uid`, titre, notes et propriété inconnue
/// piégés par `payload`.
fn trapped_todo(uid: &str, payload: &str) -> String {
    let payload = ics_text(payload);
    format!(
        "BEGIN:VCALENDAR\r\n\
         VERSION:2.0\r\n\
         PRODID:-//Piege//FR\r\n\
         BEGIN:VTODO\r\n\
         UID:{uid}\r\n\
         DTSTAMP:20261101T090000Z\r\n\
         LAST-MODIFIED:20261101T090000Z\r\n\
         SUMMARY:{payload}\r\n\
         DESCRIPTION:{payload}\r\n\
         X-PIEGE:{payload}\r\n\
         END:VTODO\r\n\
         END:VCALENDAR\r\n"
    )
}

/// Listes de tâches d'un agenda en ligne (CalDAV) piégées : le faux
/// client CalDAV de `test-support` rend des valeurs piégées dans les
/// adresses des listes et des tâches, les ETag, `getctag` et jetons de
/// synchronisation, les `UID`, titres, notes et propriétés inconnues des
/// tâches et les noms des listes. Découverte, liaison, synchronisations
/// (liste complète, changements par jeton, jeton refusé), envoi d'une
/// tâche créée ici, suppression ici (identifiants liés par `json_each`),
/// suppression refusée dans une liste en lecture seule et déliaison les
/// rangent dans `task_lists`, `tasks`, `caldav_task_lists` et
/// `caldav_task_resources` comme de simples données.
#[tokio::test]
async fn trapped_task_list_sync_cannot_alter_the_database() -> Result<(), Box<dyn std::error::Error>>
{
    use std::sync::{Arc, Mutex, PoisonError};

    use norelly_application::calendar::online::{
        DiscoveryStep, OnlineAccount, OnlineCalendars, PasswordChoice,
    };
    use norelly_application::tasks::EditTasks;
    use norelly_calendar::{ICalendarCodec, JiffTimeZones};
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::calendar::remote::{DavUrl, DavUsername};
    use norelly_domain::calendar::time::Instant;
    use norelly_domain::credentials::Secret;
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{CalendarStore, TaskQuery, TaskStore, TaskSyncStore};
    use norelly_domain::tasks::edit::TaskDraft;
    use norelly_domain::tasks::list::{TaskList, TaskListName};
    use norelly_sqlite::calendar::SqliteCalendarStore;
    use norelly_sqlite::tasks::SqliteTaskStore;
    use norelly_test_support::caldav_server::CalDavModel;
    use norelly_test_support::calendar_sync_contracts::FakeCalDavClient;
    use norelly_test_support::fakes::FakeSrvResolver;

    const PASSWORD: &str = "secret-de-l-agenda";
    let pwned = std::path::Path::new("/tmp/pwn.db");
    let l = local("sql-injection-caldav-tasks").await;
    let schema_before = l.db.schema().await?;
    let accounts = SqliteAccountRepository::new(l.db.clone());
    let accounts_before = accounts.list().await?;
    let at = |s: i64| Instant::saturating_from_unix_seconds(NOW + s);
    let model = Arc::new(Mutex::new(CalDavModel::new()));
    let server = || model.lock().unwrap_or_else(PoisonError::into_inner);

    // Agenda principal du compte ; liste par défaut avec une tâche témoin
    // qui ne doit pas bouger.
    let calendars = SqliteCalendarStore::new(l.db.clone());
    calendars
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Compte")?,
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::Account(l.account),
            },
            true,
        )
        .await?;
    let tasks = SqliteTaskStore::new(l.db.clone(), JiffTimeZones);
    let mine = tasks
        .create_task_list(
            &TaskList {
                name: TaskListName::new("Mes tâches")?,
            },
            true,
        )
        .await?
        .id;
    let witness = EditTasks {
        store: &tasks,
        zones: &JiffTimeZones,
    }
    .create(mine, "temoin@norelly", TaskDraft::new("Témoin"))
    .await?;

    // Serveur : listes de tâches seules aux chemins et noms piégés, l'une
    // en lecture seule ; tâches aux adresses, `UID` et textes piégés ;
    // ETag, `getctag` et jetons piégés.
    let writable = trapped_path("taches'); DROP TABLE caldav_task_lists; --/");
    let read_only = trapped_path("lecture\" OR 1=1; DELETE FROM tasks; --/");
    {
        let mut m = server();
        m.tag_prefix = TAG_PAYLOAD.to_owned();
        m.add_calendar(&writable, PAYLOADS[1], false, true);
        m.add_calendar(&read_only, PAYLOADS[4], false, false);
        for (n, payload) in PAYLOADS.iter().take(3).enumerate() {
            m.put(
                &trapped_resource_path(&writable, n),
                &trapped_todo(&server_uid(n), payload),
            );
        }
        m.put(
            &trapped_resource_path(&read_only, 9),
            &trapped_todo(&server_uid(9), PAYLOADS[5]),
        );
    }

    let online = OnlineCalendars::new(
        FakeCalDavClient::new(Arc::clone(&model), OWN, PASSWORD),
        SqliteCalendarStore::new(l.db.clone()),
        FeedKeyring::default(),
        FakeSrvResolver::default(),
        ICalendarCodec,
    )
    .with_task_lists(tasks.clone());

    // Découverte et liaison des deux listes proposées.
    let step = online
        .discover(
            &OnlineAccount {
                id: l.account,
                address: EmailAddress::parse(OWN)?,
                oauth: false,
            },
            &DavUrl::parse("https://dav.example.com/")?,
            &DavUsername::parse(OWN)?,
            PasswordChoice::Typed(Secret::new(PASSWORD.into())),
            at(0),
        )
        .await?;
    let DiscoveryStep::Calendars(_, proposed) = step else {
        return Err(format!("listes attendues : {step:?}").into());
    };
    assert_eq!(proposed.len(), 2, "{proposed:?}");
    let urls: Vec<String> = proposed.iter().map(|p| p.url.to_string()).collect();
    online
        .link_with_task_lists(
            l.account,
            &[],
            &urls,
            &CalendarName::new(PAYLOADS[2])?,
            &TaskListName::new(PAYLOADS[3])?,
            at(0),
        )
        .await?;
    let links = tasks.remote_task_lists(l.account).await?;
    assert_eq!(links.len(), 2, "{links:?}");
    let link_of = |path: &str| {
        links
            .iter()
            .find(|link| link.url.path() == path)
            .cloned()
            .ok_or_else(|| format!("lien {path} absent"))
    };
    let list = link_of(&writable)?.list;
    let locked = link_of(&read_only)?.list;

    // Une tâche créée ici, à l'`UID` piégé, à envoyer.
    let pushed_uid = "envoyee'); DELETE FROM caldav_task_resources; --@piege";
    EditTasks {
        store: &tasks,
        zones: &JiffTimeZones,
    }
    .create(list, pushed_uid, TaskDraft::new(PAYLOADS[6]))
    .await?;

    // Première synchronisation (liste complète), puis par changements,
    // puis jeton refusé : liste complète de nouveau.
    let first = online
        .sync(l.account, at(0))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(first.pulled >= 4 && first.pushed >= 1, "{first:?}");
    {
        let mut m = server();
        m.put(
            &trapped_resource_path(&writable, 0),
            &trapped_todo(&server_uid(0), PAYLOADS[7]),
        );
        m.remove(&trapped_resource_path(&writable, 1));
        m.put(
            &trapped_resource_path(&writable, 3),
            &trapped_todo(&server_uid(3), PAYLOADS[3]),
        );
    }
    online
        .sync(l.account, at(60))
        .await
        .map_err(|e| format!("{e:?}"))?;
    server().expire_tokens();
    online
        .sync(l.account, at(120))
        .await
        .map_err(|e| format!("{e:?}"))?;

    // Suppression ici : refusée dans la liste en lecture seule, faite et
    // envoyée dans l'autre (identifiants liés par `json_each`).
    let edit = EditTasks {
        store: &tasks,
        zones: &JiffTimeZones,
    };
    let task_id = |uid: String| {
        let tasks = &tasks;
        async move {
            tasks
                .tasks_with_uids(std::slice::from_ref(&uid))
                .await?
                .into_iter()
                .next()
                .map(|s| s.id)
                .ok_or_else(|| -> Box<dyn std::error::Error> { format!("{uid} absente").into() })
        }
    };
    assert!(edit.delete(task_id(server_uid(9)).await?).await.is_err());
    assert!(edit.delete(task_id(server_uid(2)).await?).await?);
    online
        .sync(l.account, at(180))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        server()
            .object(&trapped_resource_path(&writable, 2))
            .is_none(),
        "suppression non envoyée"
    );

    // Base intègre, schéma identique, rien d'autre de touché.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert!(!pwned.exists(), "ATTACH exécuté");
    assert_eq!(
        tasks.task(witness.id).await?,
        Some(witness.clone()),
        "témoin modifié"
    );
    // Listes : la liste par défaut, puis les deux listes reliées, nommées
    // d'après le serveur (dans l'ordre de leurs adresses).
    let names: Vec<String> = tasks
        .task_lists()
        .await?
        .into_iter()
        .map(|s| s.stored.list.name.as_str().to_owned())
        .collect();
    assert_eq!(names, ["Mes tâches", PAYLOADS[4], PAYLOADS[1]]);

    // Liens relus à l'identique : adresses, droits, état piégé.
    let links = tasks.remote_task_lists(l.account).await?;
    assert_eq!(links.len(), 2, "{links:?}");
    assert!(link_of(&writable)?.writable);
    assert!(!link_of(&read_only)?.writable);
    for link in &links {
        let token = link.state.sync_token.as_ref().ok_or("jeton absent")?;
        assert!(token.as_str().contains(TAG_PAYLOAD), "{token:?}");
        let ctag = link.state.ctag.as_ref().ok_or("getctag absent")?;
        assert!(ctag.as_str().contains(TAG_PAYLOAD), "{ctag:?}");
    }

    // Ressources : adresses, ETag et `UID` piégés relus tels quels.
    let resources = tasks.task_resources(list).await?;
    for n in [0, 3] {
        let href = trapped_resource_path(&writable, n);
        let resource = resources
            .iter()
            .find(|r| r.href.as_str() == href)
            .ok_or_else(|| format!("ressource {href} absente : {resources:?}"))?;
        assert!(resource.etag.as_str().contains(TAG_PAYLOAD));
        assert_eq!(resource.uid.as_deref(), Some(server_uid(n).as_str()));
    }
    for gone in [1, 2] {
        assert!(
            resources
                .iter()
                .all(|r| r.href.as_str() != trapped_resource_path(&writable, gone)),
            "ressource supprimée encore connue"
        );
    }
    assert!(
        resources
            .iter()
            .any(|r| r.uid.as_deref() == Some(pushed_uid)),
        "tâche envoyée non suivie"
    );
    // Tâches relues telles que le serveur les donne : titre, notes,
    // propriété inconnue.
    for (in_list, uid, payload) in [
        (list, server_uid(0), PAYLOADS[7]),
        (list, server_uid(3), PAYLOADS[3]),
        (locked, server_uid(9), PAYLOADS[5]),
    ] {
        let found = tasks
            .tasks_with_uids(std::slice::from_ref(&uid))
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| format!("tâche {uid} absente"))?;
        assert_eq!(found.list, in_list);
        let task = found.task.input();
        assert_eq!(task.title, payload);
        assert_eq!(task.notes, payload);
        assert!(task.extra.as_str().contains("X-PIEGE"), "{:?}", task.extra);
    }
    for gone in [server_uid(1), server_uid(2)] {
        assert!(tasks.tasks_with_uids(&[gone]).await?.is_empty());
    }

    // Déliaison : les liens partent, les listes et leurs tâches restent.
    online.unlink(l.account).await?;
    assert!(tasks.remote_task_lists(l.account).await?.is_empty());
    assert_eq!(tasks.task_lists().await?.len(), 3);
    assert_eq!(tasks.local_tasks(list).await?.objects.len(), 3);
    assert_eq!(
        tasks.task(witness.id).await?,
        Some(witness),
        "témoin modifié"
    );
    assert_eq!(accounts.list().await?, accounts_before, "comptes modifiés");
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}

/// Message piégé → préremplissage d'une tâche → création → plan de la
/// liste : sujet, corps et Message-ID arrivent dans le JSON des tâches ;
/// ils y restent de simples données, et le lien vers le mail retrouve
/// son message, et lui seul.
#[tokio::test]
async fn trapped_message_to_task_cannot_alter_the_database()
-> Result<(), Box<dyn std::error::Error>> {
    use norelly_application::tasks::from_mail::PrepareTaskFromMail;
    use norelly_application::tasks::{EditTasks, ReadTasks};
    use norelly_calendar::JiffTimeZones;
    use norelly_domain::ports::{MessageLocator, TaskQuery, TaskStore};
    use norelly_domain::tasks::edit::TaskDraft;
    use norelly_domain::tasks::list::{TaskList, TaskListName};
    use norelly_domain::tasks::page::{TaskFilter, TaskOrder, TaskPageSize};
    use norelly_sqlite::tasks::SqliteTaskStore;
    use norelly_test_support::tasks_contracts::view;

    let l = local("sql-injection-task-from-mail").await;
    let schema_before = l.db.schema().await?;

    // Messages piégés synchronisés depuis le serveur.
    let imap = FakeImap::new();
    for n in 0..FTS_PAYLOADS.len() {
        imap.append(
            "INBOX",
            &trapped_event_message(n),
            Flags::default(),
            1_700_000_000,
        );
    }
    let sync = SyncAccount {
        account: l.account,
        store: &*l.store,
        blobs: &*l.blobs,
        policy: FetchPolicy::default(),
        text: std::sync::Arc::new(norelly_render::search_text::MimeTextExtractor),
        invitations: None,
    };
    let mut session = imap.session()?;
    let ext = session.enable_sync_extensions().await?;
    sync.sync_all(&mut session, ext, |_, _| {}).await?;
    let inbox = l
        .store
        .tree(l.account)
        .await?
        .into_iter()
        .find(|n| n.name.is_inbox())
        .ok_or("INBOX absente")?;
    let page = l.store.page(inbox.id, None, 50).await?;
    assert_eq!(page.items.len(), FTS_PAYLOADS.len());

    // Deux listes, et une tâche témoin qui ne doit pas bouger.
    let tasks = SqliteTaskStore::new(l.db.clone(), JiffTimeZones);
    let mut ids = Vec::new();
    for (name, default) in [("Mes tâches", true), ("Travail", false)] {
        let list = TaskList {
            name: TaskListName::new(name)?,
        };
        ids.push(tasks.create_task_list(&list, default).await?.id);
    }
    let edit = EditTasks {
        store: &tasks,
        zones: &JiffTimeZones,
    };
    let witness = edit
        .create(ids[1], "temoin@norelly", TaskDraft::new("Témoin"))
        .await?;

    // Préremplissage depuis chaque message piégé, puis création.
    let prepare = PrepareTaskFromMail {
        locator: &*l.store,
        blobs: &*l.blobs,
        composer: &MimeComposer,
    };
    let mut created = Vec::new();
    for item in &page.items {
        let prefill = prepare
            .execute(item.id, "De '); DROP TABLE tasks; -- \"NEAR(x) :")
            .await?;
        assert!(prefill.link.is_some(), "Message-ID piégé mais valide");
        let n = FTS_PAYLOADS
            .iter()
            .position(|p| *p == prefill.title)
            .ok_or("sujet piégé non relu à l'identique")?;
        let mut draft = TaskDraft::new(prefill.title.clone());
        draft.notes = prefill.notes.clone();
        draft.mail = prefill.link.clone();
        let uid = format!("piege-{n}'\";--@norelly");
        let stored = edit.create(ids[0], &uid, draft).await?;
        created.push((n, prefill, stored, item.id));
    }
    created.sort_by_key(|(n, ..)| *n);

    // Base intègre, schéma identique, rien d'autre de touché.
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    assert_eq!(tasks.task_lists().await?.len(), 2, "listes modifiées");
    assert_eq!(
        tasks.task(witness.id).await?,
        Some(witness),
        "témoin modifié"
    );

    // Valeurs relues à l'identique depuis le JSON stocké, dans le plan de
    // la liste (identifiants liés par `json_each`).
    let outline = ReadTasks { query: &tasks }
        .outline(
            ids[0],
            view(TaskFilter::All, TaskOrder::Added),
            None,
            TaskPageSize::new(50),
        )
        .await?;
    assert_eq!(outline.entries.len(), created.len());
    for (_, prefill, stored, _) in &created {
        let entry = outline
            .entries
            .iter()
            .find(|e| e.stored.id == stored.id)
            .ok_or("tâche perdue")?;
        assert_eq!(&entry.stored, stored);
        let task = entry.stored.task.input();
        assert_eq!(task.title, prefill.title);
        assert_eq!(task.notes, prefill.notes);
        assert_eq!(task.mail_link, prefill.link);
    }

    // Lien vers le mail d'origine : le Message-ID piégé, relu du JSON de
    // la tâche, repasse par `find_message` (paramètre lié) et retrouve
    // son message, et lui seul.
    for (n, _, stored, message) in &created {
        let reread = tasks.task(stored.id).await?.ok_or("tâche perdue")?;
        let link = reread.task.input().mail_link.clone().ok_or("sans lien")?;
        assert!(link.message_id().contains("DROP-TABLE"), "{link:?}");
        let hit = MessageLocator::find_message(&*l.store, l.account, link.message_id())
            .await?
            .ok_or_else(|| format!("message piégé {n} introuvable par son Message-ID"))?;
        assert_eq!(hit.id, *message, "message piégé {n}");
    }
    assert_eq!(l.db.integrity_problems().await?, Vec::<String>::new());
    assert_eq!(l.db.schema().await?, schema_before, "schéma modifié");
    Ok(())
}
