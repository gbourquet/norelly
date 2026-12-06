//! Adaptateur SQLite (ADR-003) : base globale, migrations, dépôts.
//!
//! - comptes et exceptions de certificats ;
//! - boîtes, messages et état de synchronisation ([`mail`]) : `MailStore`
//!   côté écriture, `FolderTreeQuery` et `MessageListQuery` côté lecture ;
//! - carnet d'adresses ([`contacts`]) : `ContactBook` et `ContactDirectory` ;
//! - agenda ([`calendar`]) : `CalendarStore` et `CalendarQuery` ; rappels
//!   ([`reminders`]) : `ReminderStore` ;
//! - tâches ([`tasks`]) : `TaskStore` et `TaskQuery`.
//!
//! Mode WAL : un seul rédacteur (connexion protégée par un verrou) et un
//! pool de lecteurs en lecture seule, utilisés depuis `spawn_blocking`.
//! Une base en mémoire (tests) n'a pas de lecteurs dédiés : tout passe par
//! le rédacteur.
//!
//! Les lignes relues sont revalidées par les constructeurs du domaine :
//! une base modifiée à la main ne peut pas produire un compte invalide.

pub mod actions;
pub mod calendar;
pub mod carddav;
pub mod compose;
pub mod contact_dismissals;
pub mod contact_lists;
pub mod contacts;
pub mod conversations;
pub mod invitations;
pub mod labels;
pub mod mail;
pub mod preferences;
pub mod reminders;
pub mod search;
pub mod tasks;

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::account::{Account, AccountDraft, AccountId, DisplayName, ServerSettings};
use norelly_domain::address::EmailAddress;
use norelly_domain::credentials::Username;
use norelly_domain::endpoint::{Host, Protocol, Security, ServerEndpoint};
use norelly_domain::oauth::{OAuthProvider, OAuthSubject};
use norelly_domain::ports::{
    AccountRepository, AccountStoreError, CertificateExceptionStore, MailboxSwitch, StoreError,
    TextNormalizer,
};
use norelly_domain::security::{CertificateException, CertificateFingerprint};
use rusqlite::{Connection, OpenFlags, Row, params};
use rusqlite_migration::{M, Migrations};

/// Migrations, dans l'ordre. Ne jamais modifier une migration publiée :
/// en ajouter une nouvelle. `normalizer` met en NFC les noms des listes
/// (version 26).
fn migrations(normalizer: &Arc<dyn TextNormalizer>) -> Migrations<'static> {
    let nfc = Arc::clone(normalizer);
    Migrations::new(vec![
        M::up(include_str!("../migrations/0001_accounts.sql")),
        M::up(include_str!("../migrations/0002_mail.sql")),
        M::up(include_str!("../migrations/0003_conversations.sql")),
        M::up(include_str!("../migrations/0004_actions.sql")),
        M::up(include_str!("../migrations/0005_placeholder_copies.sql")),
        M::up(include_str!("../migrations/0006_compose.sql")),
        M::up(include_str!("../migrations/0007_search.sql")),
        M::up(include_str!("../migrations/0008_remote_copy_mailbox.sql")),
        M::up(include_str!("../migrations/0009_folder_counts.sql")),
        M::up(include_str!("../migrations/0010_scheduled_send.sql")),
        M::up(include_str!("../migrations/0011_contacts.sql")),
        M::up(include_str!("../migrations/0012_contact_lists.sql")),
        M::up(include_str!("../migrations/0013_oauth_accounts.sql")),
        M::up(include_str!("../migrations/0014_oauth_google.sql")),
        M::up(include_str!("../migrations/0015_outbox_interruptions.sql")),
        M::up(include_str!("../migrations/0016_outbox_unresponsive.sql")),
        M::up(include_str!("../migrations/0017_oauth_subject.sql")),
        M::up_with_hook(
            include_str!("../migrations/0018_contacts_invisible.sql"),
            |tx: &rusqlite::Transaction<'_>| {
                contacts::clean_invisible_contacts(tx)
                    .map_err(|e| rusqlite_migration::HookError::Hook(e.0))
            },
        ),
        M::up_with_hook(
            include_str!("../migrations/0019_contact_names.sql"),
            |tx: &rusqlite::Transaction<'_>| {
                contacts::drop_names_imitating_address(tx)
                    .map_err(|e| rusqlite_migration::HookError::Hook(e.0))
            },
        ),
        M::up(include_str!("../migrations/0020_sender_auth.sql")),
        M::up(include_str!("../migrations/0021_labels.sql")),
        M::up(include_str!("../migrations/0022_contact_dismissals.sql")),
        M::up_with_hook(
            include_str!("../migrations/0023_contact_full_name_search.sql"),
            |tx: &rusqlite::Transaction<'_>| {
                contacts::index_full_names(tx).map_err(|e| rusqlite_migration::HookError::Hook(e.0))
            },
        ),
        M::up(include_str!("../migrations/0024_carddav.sql")),
        M::up(include_str!("../migrations/0025_contact_details.sql")),
        M::up_with_hook(
            include_str!("../migrations/0026_contact_list_names_nfc.sql"),
            move |tx: &rusqlite::Transaction<'_>| {
                contact_lists::normalize_list_names(tx, &*nfc)
                    .map_err(|e| rusqlite_migration::HookError::Hook(e.0))
            },
        ),
        M::up(include_str!("../migrations/0027_contact_photos.sql")),
        M::up(include_str!("../migrations/0028_carddav_book_full.sql")),
        M::up(include_str!("../migrations/0029_gmail_message_id.sql")),
        M::up(include_str!("../migrations/0030_agenda.sql")),
        M::up(include_str!("../migrations/0031_agenda_search.sql")),
        M::up(include_str!("../migrations/0032_rappels.sql")),
        M::up(include_str!("../migrations/0033_invitations.sql")),
        M::up(include_str!("../migrations/0034_propositions_horaire.sql")),
        M::up(include_str!("../migrations/0035_reponses_invitations.sql")),
        M::up(include_str!("../migrations/0036_abonnements.sql")),
        M::up(include_str!("../migrations/0037_agenda_en_ligne.sql")),
        M::up(include_str!("../migrations/0038_envoi_par_le_serveur.sql")),
        M::up(include_str!("../migrations/0039_date_de_liaison.sql")),
        M::up(include_str!("../migrations/0040_taches.sql")),
        M::up(include_str!("../migrations/0041_taches_filtres.sql")),
        M::up(include_str!("../migrations/0042_taches_agenda_rappels.sql")),
        M::up(include_str!("../migrations/0043_sous_taches.sql")),
        M::up(include_str!("../migrations/0044_taches_en_ligne.sql")),
    ])
}

/// Nombre de connexions de lecture d'une base sur disque.
pub const READERS: usize = 4;

/// Pool de connexions en lecture seule.
#[derive(Debug)]
struct Readers {
    conns: Mutex<Vec<Connection>>,
    permits: tokio::sync::Semaphore,
}

/// Erreur d'ouverture de la base.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("ouverture de la base impossible : {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("migration de la base impossible : {0}")]
    Migration(#[from] rusqlite_migration::Error),
    #[error("rattachement des conversations impossible : {0}")]
    Backfill(String),
}

/// Base SQLite partagée par les dépôts.
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    readers: Option<Arc<Readers>>,
    /// Normalisation Unicode des noms de liste (revalidation à la lecture,
    /// migration), choisie au point d'assemblage.
    normalizer: Arc<dyn TextNormalizer>,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database")
            .field("readers", &self.readers)
            .finish_non_exhaustive()
    }
}

impl Database {
    /// Ouvre (ou crée) la base, en mode WAL, applique les migrations et
    /// ouvre [`READERS`] connexions de lecture. `normalizer` met en NFC les
    /// noms des listes de diffusion.
    pub fn open(path: &Path, normalizer: impl TextNormalizer + 'static) -> Result<Self, OpenError> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let mut db = Self::init(conn, Arc::new(normalizer))?;
        let mut readers = Vec::with_capacity(READERS);
        for _ in 0..READERS {
            let reader = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            reader.pragma_update(None, "query_only", "ON")?;
            reader.busy_timeout(std::time::Duration::from_secs(5))?;
            readers.push(reader);
        }
        db.readers = Some(Arc::new(Readers {
            conns: Mutex::new(readers),
            permits: tokio::sync::Semaphore::new(READERS),
        }));
        Ok(db)
    }

    /// Base en mémoire (tests).
    pub fn open_in_memory(normalizer: impl TextNormalizer + 'static) -> Result<Self, OpenError> {
        Self::init(Connection::open_in_memory()?, Arc::new(normalizer))
    }

    fn init(mut conn: Connection, normalizer: Arc<dyn TextNormalizer>) -> Result<Self, OpenError> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrations(&normalizer).to_latest(&mut conn)?;
        // Messages d'une base antérieure à la version 3 : rattachés à leur
        // conversation une fois pour toutes.
        conversations::backfill(&mut conn).map_err(|e| OpenError::Backfill(e.0))?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            readers: None,
            normalizer,
        })
    }

    /// Normalisation Unicode reçue à l'ouverture.
    pub(crate) fn normalizer(&self) -> Arc<dyn TextNormalizer> {
        Arc::clone(&self.normalizer)
    }

    /// Exécute `f` sur la connexion du rédacteur, hors du fil asynchrone.
    async fn run<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let mut guard = conn.lock().unwrap_or_else(PoisonError::into_inner);
            f(&mut guard)
        })
        .await
        .map_err(|e| StoreError(format!("tâche SQLite interrompue : {e}")))?
    }

    /// Contrôle d'intégrité : `PRAGMA integrity_check`,
    /// `foreign_key_check` et cohérence de l'index de recherche. Renvoie les problèmes trouvés (vide si la base
    /// est saine).
    pub async fn integrity_problems(&self) -> Result<Vec<String>, StoreError> {
        self.run(|c| {
            let mut problems = Vec::new();
            let mut stmt = c.prepare("PRAGMA integrity_check").map_err(store_error)?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(store_error)?;
            for row in rows {
                let row = row.map_err(store_error)?;
                if row != "ok" {
                    problems.push(format!("intégrité : {row}"));
                }
            }
            let mut stmt = c.prepare("PRAGMA foreign_key_check").map_err(store_error)?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(store_error)?;
            for table in rows {
                problems.push(format!(
                    "clé étrangère orpheline dans {}",
                    table.map_err(store_error)?
                ));
            }
            // Index de recherche comparé à sa table de contenu (rang 1).
            if let Err(e) = c.execute(
                "INSERT INTO message_search (message_search, rank) VALUES ('integrity-check', 1)",
                [],
            ) {
                problems.push(format!("index de recherche : {e}"));
            }
            Ok(problems)
        })
        .await
    }

    /// Exécute un texte SQL arbitraire sur le rédacteur (tests seulement :
    /// simuler une base modifiée à la main).
    #[cfg(test)]
    pub(crate) async fn write_for_tests(&self, sql: &'static str) -> Result<(), StoreError> {
        self.run(move |c| c.execute_batch(sql).map_err(store_error))
            .await
    }

    /// Lecture arbitraire (tests seulement).
    #[cfg(test)]
    pub(crate) async fn read_for_tests<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    {
        self.read(f).await
    }

    /// Schéma de la base (type, nom, SQL de création), trié : permet de
    /// vérifier qu'aucune donnée reçue ne l'a modifié.
    pub async fn schema(&self) -> Result<Vec<(String, String, Option<String>)>, StoreError> {
        self.run(|c| {
            let mut stmt = c
                .prepare("SELECT type, name, sql FROM sqlite_schema ORDER BY type, name")
                .map_err(store_error)?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(store_error)?;
            rows.collect::<Result<_, _>>().map_err(store_error)
        })
        .await
    }

    /// Exécute une lecture sur une connexion du pool (le rédacteur s'il
    /// n'y en a pas). Les lecteurs voient le dernier état validé (WAL).
    /// La connexion est prétée en exclusivité : les réglages ponctuels
    /// (limite de temps d'une recherche) sont permis, puis retirés.
    async fn read<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let Some(readers) = &self.readers else {
            return self.run(move |c| f(c)).await;
        };
        let _permit = readers
            .permits
            .acquire()
            .await
            .map_err(|e| StoreError(format!("pool de lecture fermé : {e}")))?;
        let taken = readers
            .conns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        // Connexion perdue (tâche interrompue) : repli sur le rédacteur.
        let Some(mut conn) = taken else {
            return self.run(move |c| f(c)).await;
        };
        let pool = Arc::clone(readers);
        tokio::task::spawn_blocking(move || {
            let result = f(&mut conn);
            pool.conns
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(conn);
            result
        })
        .await
        .map_err(|e| StoreError(format!("tâche SQLite interrompue : {e}")))?
    }
}

pub(crate) fn store_error(e: rusqlite::Error) -> StoreError {
    StoreError(e.to_string())
}

const fn security_str(security: Security) -> &'static str {
    match security {
        Security::Tls => "tls",
        Security::StartTls => "starttls",
        Security::Plain => "plain",
    }
}

fn parse_security(raw: &str) -> Result<Security, String> {
    match raw {
        "tls" => Ok(Security::Tls),
        "starttls" => Ok(Security::StartTls),
        "plain" => Ok(Security::Plain),
        other => Err(format!("sécurité inconnue : {other}")),
    }
}

// ---------------------------------------------------------------------------
// Comptes
// ---------------------------------------------------------------------------

/// Dépôt de comptes SQLite.
#[derive(Debug, Clone)]
pub struct SqliteAccountRepository {
    db: Database,
}

impl SqliteAccountRepository {
    #[must_use]
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

const ACCOUNT_COLUMNS: &str = "id, address, display_name, \
     imap_host, imap_port, imap_security, imap_username, \
     smtp_host, smtp_port, smtp_security, smtp_username, oauth_provider, oauth_subject";

/// Ligne brute, validée ensuite par le domaine.
struct AccountRow {
    id: i64,
    address: String,
    display_name: String,
    servers: [(String, i64, String, String); 2],
    oauth_provider: Option<String>,
    oauth_subject: Option<String>,
}

impl AccountRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            address: row.get(1)?,
            display_name: row.get(2)?,
            servers: [
                (row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?),
                (row.get(7)?, row.get(8)?, row.get(9)?, row.get(10)?),
            ],
            oauth_provider: row.get(11)?,
            oauth_subject: row.get(12)?,
        })
    }

    fn into_account(self) -> Result<Account, AccountStoreError> {
        let corrupted = |what: &str, e: &dyn std::fmt::Display| {
            AccountStoreError::Corrupted(format!("compte {} : {what} : {e}", self.id))
        };
        let id = AccountId::new(self.id).map_err(|e| corrupted("identifiant", &e))?;
        let address = EmailAddress::parse(&self.address).map_err(|e| corrupted("adresse", &e))?;
        let name =
            DisplayName::from_stored(&self.display_name).map_err(|e| corrupted("nom", &e))?;
        let [imap, smtp] = [Protocol::Imap, Protocol::Smtp];
        let mut settings = Vec::with_capacity(2);
        for (protocol, (host, port, security, username)) in
            [imap, smtp].into_iter().zip(&self.servers)
        {
            let host = Host::parse(host).map_err(|e| corrupted("hôte", &e))?;
            let port = u16::try_from(*port).map_err(|e| corrupted("port", &e))?;
            let security = parse_security(security).map_err(|e| corrupted("sécurité", &e))?;
            let endpoint =
                ServerEndpoint::new(host, port, security).map_err(|e| corrupted("serveur", &e))?;
            let username = Username::parse(username).map_err(|e| corrupted("utilisateur", &e))?;
            settings.push(ServerSettings {
                protocol,
                endpoint,
                username,
            });
        }
        let (Some(smtp), Some(imap)) = (settings.pop(), settings.pop()) else {
            return Err(corrupted("serveurs", &"incomplets"));
        };
        let mut draft = AccountDraft::restore(name, address, imap, smtp)
            .map_err(|e| corrupted("compte", &e))?;
        if let Some(raw) = &self.oauth_provider {
            let provider = OAuthProvider::parse(raw)
                .ok_or_else(|| corrupted("fournisseur OAuth", &raw.as_str()))?;
            draft = draft.with_oauth(provider);
        }
        if let Some(raw) = &self.oauth_subject {
            let subject = OAuthSubject::parse(raw)
                .ok_or_else(|| corrupted("identifiant OAuth", &"illisible"))?;
            draft = draft
                .with_oauth_subject(subject)
                .map_err(|e| corrupted("identifiant OAuth", &e))?;
        }
        Ok(draft.with_id(id))
    }
}

/// `filter` est un fragment SQL littéral du code (`&'static str` : aucune
/// donnée reçue ne peut y parvenir) ; la valeur cherchée passe par `param`,
/// lié par SQLite.
fn select_accounts(
    conn: &Connection,
    filter: &'static str,
    param: Option<&dyn rusqlite::ToSql>,
) -> Result<Vec<AccountRow>, StoreError> {
    // sql-const : colonnes et filtre sont des constantes du code.
    let sql = format!("SELECT {ACCOUNT_COLUMNS} FROM accounts {filter} ORDER BY id");
    let mut stmt = conn.prepare(&sql).map_err(store_error)?;
    let rows = match param {
        Some(p) => stmt.query_map([p], AccountRow::read),
        None => stmt.query_map([], AccountRow::read),
    }
    .map_err(store_error)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(store_error)
}

fn into_accounts(rows: Vec<AccountRow>) -> Result<Vec<Account>, AccountStoreError> {
    rows.into_iter().map(AccountRow::into_account).collect()
}

impl AccountRepository for SqliteAccountRepository {
    async fn list(&self) -> Result<Vec<Account>, AccountStoreError> {
        // Pool de lecteurs : pas d'attente derrière une écriture en cours.
        let rows = self.db.read(|c| select_accounts(c, "", None)).await?;
        into_accounts(rows)
    }

    async fn get(&self, id: AccountId) -> Result<Option<Account>, AccountStoreError> {
        let rows = self
            .db
            .read(move |c| select_accounts(c, "WHERE id = ?1", Some(&id.get())))
            .await?;
        Ok(into_accounts(rows)?.into_iter().next())
    }

    async fn find_by_address(
        &self,
        address: &EmailAddress,
    ) -> Result<Option<Account>, AccountStoreError> {
        let address = address.to_string();
        let rows = self
            .db
            .run(move |c| select_accounts(c, "WHERE address = ?1", Some(&address)))
            .await?;
        Ok(into_accounts(rows)?.into_iter().next())
    }

    async fn insert(&self, draft: &AccountDraft) -> Result<Account, AccountStoreError> {
        let owned = draft.clone();
        let result = self
            .db
            .run(move |c| {
                let d = &owned;
                let (imap, smtp) = (d.imap(), d.smtp());
                let inserted = c.execute(
                    "INSERT INTO accounts (address, display_name, \
                     imap_host, imap_port, imap_security, imap_username, \
                     smtp_host, smtp_port, smtp_security, smtp_username, oauth_provider, \
                     oauth_subject) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
                     ON CONFLICT (address) DO NOTHING",
                    params![
                        d.address().to_string(),
                        d.display_name().as_str(),
                        imap.endpoint.host().as_str(),
                        imap.endpoint.port(),
                        security_str(imap.endpoint.security()),
                        imap.username.as_str(),
                        smtp.endpoint.host().as_str(),
                        smtp.endpoint.port(),
                        security_str(smtp.endpoint.security()),
                        smtp.username.as_str(),
                        d.oauth_provider().map(OAuthProvider::as_str),
                        d.oauth_subject().map(OAuthSubject::as_str),
                    ],
                );
                match inserted.map_err(store_error)? {
                    0 => Ok(None),
                    _ => Ok(Some(c.last_insert_rowid())),
                }
            })
            .await?;
        let Some(raw_id) = result else {
            return Err(AccountStoreError::Duplicate(draft.address().clone()));
        };
        let id = AccountId::new(raw_id)
            .map_err(|e| AccountStoreError::Corrupted(format!("identifiant {raw_id} : {e}")))?;
        Ok(draft.clone().with_id(id))
    }

    async fn delete(&self, id: AccountId) -> Result<bool, AccountStoreError> {
        let deleted = self
            .db
            .run(move |c| {
                c.execute("DELETE FROM accounts WHERE id = ?1", [id.get()])
                    .map_err(store_error)
            })
            .await?;
        Ok(deleted > 0)
    }

    async fn record_oauth_subject(
        &self,
        id: AccountId,
        subject: &OAuthSubject,
    ) -> Result<bool, AccountStoreError> {
        let subject = subject.as_str().to_owned();
        let recorded = self
            .db
            .run(move |c| {
                c.execute(
                    "UPDATE accounts SET oauth_subject = ?2 \
                     WHERE id = ?1 AND oauth_subject IS NULL AND oauth_provider = 'microsoft'",
                    params![id.get(), subject],
                )
                .map_err(store_error)
            })
            .await?;
        Ok(recorded > 0)
    }

    async fn update_servers(&self, account: &Account) -> Result<bool, AccountStoreError> {
        let id = account.id().get();
        let (imap, smtp) = (account.imap().clone(), account.smtp().clone());
        let updated = self
            .db
            .run(move |c| update_servers_in(c, id, &imap, &smtp))
            .await?;
        Ok(updated > 0)
    }
}

/// Écrit les serveurs du compte à mot de passe `id` ; nombre de lignes
/// modifiées (0 : compte absent ou OAuth).
fn update_servers_in(
    c: &Connection,
    id: i64,
    imap: &ServerSettings,
    smtp: &ServerSettings,
) -> Result<usize, StoreError> {
    c.execute(
        "UPDATE accounts SET \
         imap_host = ?2, imap_port = ?3, imap_security = ?4, imap_username = ?5, \
         smtp_host = ?6, smtp_port = ?7, smtp_security = ?8, smtp_username = ?9 \
         WHERE id = ?1 AND oauth_provider IS NULL",
        params![
            id,
            imap.endpoint.host().as_str(),
            imap.endpoint.port(),
            security_str(imap.endpoint.security()),
            imap.username.as_str(),
            smtp.endpoint.host().as_str(),
            smtp.endpoint.port(),
            security_str(smtp.endpoint.security()),
            smtp.username.as_str(),
        ],
    )
    .map_err(store_error)
}

impl MailboxSwitch for SqliteAccountRepository {
    async fn switch_mailbox(&self, account: &Account) -> Result<bool, AccountStoreError> {
        let id = account.id();
        let (imap, smtp) = (account.imap().clone(), account.smtp().clone());
        let switched = self
            .db
            .run(move |c| {
                let tx = c
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(store_error)?;
                // Compte absent ou OAuth : rien n'est écrit (annulation).
                if update_servers_in(&tx, id.get(), &imap, &smtp)? == 0 {
                    return Ok(false);
                }
                crate::compose::forget_remote_copies_in(&tx, id)?;
                crate::mail::forget_account_mail_in(&tx, id)?;
                tx.commit().map_err(store_error)?;
                Ok(true)
            })
            .await?;
        Ok(switched)
    }
}

// ---------------------------------------------------------------------------
// Exceptions de certificats
// ---------------------------------------------------------------------------

/// Exceptions de certificats en base.
#[derive(Debug, Clone)]
pub struct SqliteCertificateExceptionStore {
    db: Database,
}

impl SqliteCertificateExceptionStore {
    #[must_use]
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

impl CertificateExceptionStore for SqliteCertificateExceptionStore {
    async fn exceptions_for(&self, host: &Host) -> Result<Vec<CertificateException>, StoreError> {
        let host = host.clone();
        self.db
            .run(move |c| {
                let mut stmt = c
                    .prepare(
                        "SELECT fingerprint FROM certificate_exceptions \
                         WHERE host = ?1 ORDER BY created_at, fingerprint",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map([host.as_str()], |r| r.get::<_, String>(0))
                    .map_err(store_error)?;
                let mut out = Vec::new();
                for raw in rows {
                    let raw = raw.map_err(store_error)?;
                    // Une empreinte illisible n'accorde aucune confiance.
                    if let Ok(fingerprint) = CertificateFingerprint::parse_hex(&raw) {
                        out.push(CertificateException {
                            host: host.clone(),
                            fingerprint,
                        });
                    }
                }
                Ok(out)
            })
            .await
    }

    async fn add(&self, exception: &CertificateException) -> Result<(), StoreError> {
        let (host, fp) = (exception.host.clone(), exception.fingerprint.to_string());
        self.db
            .run(move |c| {
                c.execute(
                    "INSERT OR IGNORE INTO certificate_exceptions (host, fingerprint) \
                     VALUES (?1, ?2)",
                    params![host.as_str(), fp],
                )
                .map(|_| ())
                .map_err(store_error)
            })
            .await
    }

    async fn remove(&self, exception: &CertificateException) -> Result<(), StoreError> {
        let (host, fp) = (exception.host.clone(), exception.fingerprint.to_string());
        self.db
            .run(move |c| {
                c.execute(
                    "DELETE FROM certificate_exceptions WHERE host = ?1 AND fingerprint = ?2",
                    params![host.as_str(), fp],
                )
                .map(|_| ())
                .map_err(store_error)
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use norelly_test_support::contracts::{
        account_repository_contract, certificate_exception_store_contract, sample_account,
    };

    use norelly_test_support::contact_import_contracts::FakeNfc;

    use super::*;

    fn nfc() -> Arc<dyn TextNormalizer> {
        Arc::new(FakeNfc)
    }

    fn db() -> Database {
        Database::open_in_memory(FakeNfc).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn migrations_are_valid() {
        assert!(migrations(&nfc()).validate().is_ok());
    }

    /// Données représentatives de chaque version du schéma, insérées juste
    /// après la migration vers cette version (index 0 : version 1).
    const FIXTURES: &[&str] = &[
        // Version 1 : un compte et une exception de certificat.
        "INSERT INTO accounts (address, display_name, imap_host, imap_port, imap_security, \
         imap_username, smtp_host, smtp_port, smtp_security, smtp_username) \
         VALUES ('v1@example.com', 'V1', 'imap.example.com', 993, 'tls', 'v1', \
         'smtp.example.com', 465, 'tls', 'v1'); \
         INSERT INTO certificate_exceptions (host, fingerprint) VALUES ('imap.example.com', 'AB');",
        // Version 2 : une boîte et un message.
        "INSERT INTO mailboxes (account_id, name, role, selectable, uid_validity) \
         VALUES (1, 'INBOX', 'inbox', 1, 42); \
         INSERT INTO messages (mailbox_id, uid, internal_date, sort_date, size, subject, \
         from_name, from_address, has_attachments) \
         VALUES (1, 7, 100, 100, 10, 'v2', '', 'a@example.com', 0);",
        // Version 3 : une conversation, un lien, des préférences.
        "INSERT INTO conversations (account_id, subject_key, latest_date) VALUES (1, 'v3', 100); \
         INSERT INTO conversation_links (account_id, message_id, conversation_id) \
         VALUES (1, 'v3@example.com', 1); \
         UPDATE messages SET conversation_id = 1; \
         INSERT INTO remote_image_senders (address) VALUES ('a@example.com'); \
         INSERT INTO settings (key, value) VALUES ('reading.prefer_plain_text', '1');",
        // Version 4 : un message masqué, une opération en attente, un
        // dossier de repli d'archivage.
        "UPDATE messages SET hidden = 1; \
         INSERT INTO pending_ops (account_id, message_id, mailbox, uid_validity, uid, kind, \
         target, not_before) VALUES (1, 1, 'INBOX', 42, 7, 'move', 'Archives', 0); \
         INSERT INTO action_settings (account_id, archive_mailbox) VALUES (1, 1);",
        // Version 5 : une copie provisoire (message déplacé, pas encore
        // synchronisé dans la destination).
        "INSERT INTO messages (mailbox_id, uid, internal_date, sort_date, size, subject, \
         from_name, from_address, has_attachments, pending_op) \
         VALUES (1, 4294967294, 100, 100, 10, 'v5', '', 'a@example.com', 0, 1);",
        // Version 6 : un brouillon copié sur le serveur, une copie à
        // supprimer, un message en file d'envoi.
        "INSERT INTO drafts (account_id, content, revision, remote_revision, remote_validity, \
         remote_uid, last_remote_save, updated_at) VALUES (1, '{}', 2, 1, 9, 3, 50, 60); \
         INSERT INTO draft_remote_trash (account_id, validity, uid) VALUES (1, 9, 2); \
         INSERT INTO outbox (account_id, envelope_from, recipients, raw, sent_copy, subject, \
         state, not_before, attempts, queued_at) \
         VALUES (1, 'v6@example.com', '[]', x'00', x'00', 'v6', 'queued', 0, 0, 70);",
        // Version 7 : le texte d'un message connu.
        "UPDATE message_texts SET body = 'texte v7' WHERE message_id = 1;",
        // Version 8 : une copie distante rattachée à sa boîte.
        "UPDATE drafts SET remote_mailbox = 'INBOX' WHERE id = 1;",
        // Version 9 : index seulement, un message marqué lu.
        "UPDATE messages SET flags = 1 WHERE id = 1;",
        // Version 10 : un message programmé avec son brouillon.
        "UPDATE outbox SET draft_content = '{}' WHERE id = 1;",
        // Version 11 : un contact, son adresse et son téléphone.
        "INSERT INTO contacts (display_name, favorite, sort_key, search_text) \
         VALUES ('V11', 1, 'v11', 'v11\nv11@example.com'); \
         INSERT INTO contact_emails (contact_id, position, address, address_key, label, preferred) \
         VALUES (1, 0, 'V11@example.com', 'v11@example.com', NULL, 1); \
         INSERT INTO contact_phones (contact_id, position, number, label) \
         VALUES (1, 0, '01 02 03', 'maison');",
        // Version 12 : une liste dont le contact de la version 11 est membre.
        "INSERT INTO contact_lists (name, name_key, description, bcc) \
         VALUES ('V12', 'v12', NULL, 1); \
         INSERT INTO contact_list_members (list_id, position, contact_id) VALUES (1, 0, 1);",
        // v13 : fournisseur OAuth d'un compte.
        "UPDATE accounts SET oauth_provider = 'microsoft' WHERE id = 1;",
        // v14 : un compte Google à côté du compte Microsoft.
        "INSERT INTO accounts (address, display_name, imap_host, imap_port, imap_security, \
         imap_username, smtp_host, smtp_port, smtp_security, smtp_username, oauth_provider) \
         VALUES ('v14@gmail.com', 'V14', 'imap.gmail.com', 993, 'tls', 'v14@gmail.com', \
         'smtp.gmail.com', 587, 'starttls', 'v14@gmail.com', 'google'); \
         DELETE FROM accounts WHERE address = 'v14@gmail.com';",
        // v15 : un message en échec, coupé avant le chiffrement.
        "INSERT INTO outbox (account_id, envelope_from, recipients, raw, sent_copy, subject, \
         state, failure, attempts, queued_at) \
         VALUES (1, 'v15@example.com', '[]', x'00', x'00', 'v15', 'failed', \
         'encryption_interrupted', 8, 80);",
        // v16 : un message en échec, serveur muet.
        "INSERT INTO outbox (account_id, envelope_from, recipients, raw, sent_copy, subject, \
         state, failure, attempts, queued_at) \
         VALUES (1, 'v16@example.com', '[]', x'00', x'00', 'v16', 'failed', \
         'unresponsive', 8, 90);",
        // v17 : identifiant stable du compte Microsoft.
        "UPDATE accounts SET oauth_subject = 'oid-v17' WHERE id = 1;",
        // v18 : schéma inchangé (fiches nettoyées), un contact de plus.
        "INSERT INTO contacts (given_name, sort_key, search_text) \
         VALUES ('V18', 'v18', 'v18\nv18@example.com'); \
         INSERT INTO contact_emails (contact_id, position, address, address_key, label, preferred) \
         VALUES (2, 0, 'v18@example.com', 'v18@example.com', NULL, 1);",
        // v19 : schéma inchangé (noms imitant une adresse retirés) ; un
        // surnom au contact de la version 11.
        "UPDATE contacts SET nickname = 'V19' WHERE id = 1;",
        // v20 : verdict d'authentification de l'expéditeur.
        "UPDATE messages SET sender_auth = 'pass' WHERE id = 1;",
        // v21 : une étiquette colorée, une réécriture en attente, les
        // mots-clés permanents d'un dossier, une opération de mot-clé.
        "INSERT INTO labels (account_id, keyword, color, hidden) VALUES (1, 'Projet', '#1565c0', 0); \
         INSERT INTO label_rewrites (account_id, from_keyword, to_keyword) VALUES (1, 'Vieux', 'Neuf'); \
         UPDATE mailboxes SET permanent_flags = '*' WHERE id = 1; \
         INSERT INTO pending_ops (account_id, message_id, mailbox, uid_validity, uid, kind, flag, \
         value, previous, keyword, not_before) \
         VALUES (1, 1, 'INBOX', 42, 7, 'flag', 'keyword', 1, 0, 'Projet', 0);",
        // v22 : les contacts des versions 11 et 18 écartés comme doublons.
        "INSERT INTO contact_duplicate_dismissals (low_id, high_id, batch) VALUES (1, 2, 1);",
        // v23 : schéma inchangé (texte cherché recalculé) ; un nom de
        // famille au contact de la version 18, clés à jour.
        "UPDATE contacts SET family_name = 'V22', sort_key = 'v18 v22', \
         search_text = 'v18\nv22\nv18 v22\nv18@example.com' WHERE id = 2;",
        // v24 : un compte CardDAV, le contact de la version 11 relié à une
        // fiche distante, une synchronisation enregistrée.
        "INSERT INTO carddav_account (id, server, username, book_url, book_name) \
         VALUES (1, 'https://dav.example.com/', 'alice', 'https://dav.example.com/c/', 'Contacts'); \
         INSERT INTO carddav_links (href, etag, contact_id, deleted_at, synced, remote) \
         VALUES ('/c/a.vcf', '\"1\"', 1, NULL, 's', 'r'); \
         INSERT INTO carddav_sync (id, at, pulled, pushed, skipped, failure) \
         VALUES (1, 10, 1, 2, 3, NULL);",
        // v25 : titre et anniversaire, une adresse postale et un site au
        // contact de la version 11.
        "UPDATE contacts SET title = 'V25', birthday = '--04-12', \
         search_text = 'v11\nv19\nv25\nv11@example.com' WHERE id = 1; \
         INSERT INTO contact_postal_addresses (contact_id, position, street, locality, \
         region, postal_code, country, label) \
         VALUES (1, 0, '1 rue V25', 'Lyon', NULL, '69001', NULL, 'maison'); \
         INSERT INTO contact_websites (contact_id, position, url, label) \
         VALUES (1, 0, 'https://v25.example', NULL);",
        // v26 : schéma inchangé (noms des listes en NFC) ; une liste de
        // plus.
        "INSERT INTO contact_lists (name, name_key) VALUES ('V26', 'v26');",
        // v27 : une photo au contact de la version 11.
        "UPDATE contacts SET photo = \
         'abababababababababababababababababababababababababababababababab' WHERE id = 1;",
        // v28 : un bilan CardDAV avec des fiches remises faute de place.
        "INSERT OR REPLACE INTO carddav_sync (id, at, pulled, pushed, skipped, failure, \
         book_full) VALUES (1, 28, 0, 0, 2, NULL, 1);",
        // v29 : identifiant Gmail d'un message (au-delà de i64::MAX).
        "UPDATE messages SET gmail_msgid = -2 WHERE id = 1;",
        // v30 : agenda principal du compte, un événement.
        "INSERT INTO calendars (id, account_id, name, color, is_primary) \
         VALUES (1, 1, 'V30', '#3366cc', 1); \
         INSERT INTO calendar_objects (id, calendar_id, uid, span_start, span_end, long_span) \
         VALUES (1, 1, 'v30@norelly', 0, 3600, 0); \
         INSERT INTO calendar_events (object_id, position, data) \
         VALUES (1, 0, '{\"start\":{\"u\":0}}');",
        // v31 : un événement titré, indexé par les déclencheurs.
        "INSERT INTO calendar_objects (id, calendar_id, uid, span_start, span_end, long_span) \
         VALUES (2, 1, 'v31@norelly', 0, 3600, 0); \
         INSERT INTO calendar_events (object_id, position, data) \
         VALUES (2, 0, '{\"start\":{\"u\":0},\"title\":\"V31\"}');",
        // v32 : un rappel dû de l'événement, et le dernier passage.
        "INSERT INTO calendar_reminders (calendar_id, uid, occurrence_start, fire_at) \
         VALUES (1, 'v30@norelly', 0, -600); \
         INSERT INTO calendar_reminder_mark (id, last_run) VALUES (1, 31);",
        // v33 : une invitation reçue, portée par le premier message.
        "INSERT INTO message_invitations (message_id, method, uid, icalendar) \
         VALUES (1, 'REQUEST', 'v33@norelly', X'424547494E');",
        // v34 : la suite donnée à une proposition d'horaire, sur le premier
        // message.
        "INSERT INTO counter_decisions (message_id, decision) VALUES (1, 'declined');",
        // v35 : la réponse de l'utilisateur à l'invitation du premier
        // message.
        "INSERT INTO invitation_responses (message_id, response, comment) \
         VALUES (1, 'declined', 'En congés');",
        // v36 : un agenda abonné par lien, rafraîchi une fois ; son lien
        // au trousseau : la base n'en garde que l'origine et l'empreinte.
        "INSERT INTO calendars (id, account_id, name, color, is_primary) \
         VALUES (36, NULL, 'V36', '#138d90', 0); \
         INSERT INTO calendar_subscriptions (calendar_id, origin, fingerprint, etag, \
         last_attempt, last_success) VALUES (36, 'https://example.org', \
         'a2f0c1d4e5b6978877665544332211000ffeeddccbbaa99887766554433221100', \
         '\"v36\"', 36, 36);",
        // v37 : l'agenda en ligne du compte, son agenda principal relié,
        // l'événement de la v30 relié à une ressource, une ressource
        // illisible.
        "INSERT INTO caldav_accounts (account_id, service, server, username, last_sync_at) \
         VALUES (1, 'caldav', 'https://dav.example.com/p/', 'v37@example.com', 37); \
         INSERT INTO caldav_calendars (calendar_id, account_id, url, writable, supports_sync, \
         sync_token) VALUES (1, 1, 'https://dav.example.com/cal/v37/', 1, 1, 'v37-token'); \
         INSERT INTO caldav_resources (calendar_id, href, etag, uid, object_id, synced_revision) \
         VALUES (1, '/cal/v37/v30.ics', '\"v37\"', 'v30@norelly', 1, 1); \
         INSERT INTO caldav_resources (calendar_id, href, etag) \
         VALUES (1, '/cal/v37/todo.ics', '\"t\"');",
        // v38 : le serveur de l'agenda en ligne de la v37 envoie les
        // invitations du compte.
        "INSERT INTO caldav_scheduling (account_id, auto_schedule, inbox, outbox, addresses) \
         VALUES (1, 1, 'https://dav.example.com/inbox/', 'https://dav.example.com/outbox/', \
         'v37@example.com');",
        // v39 : l'agenda relié de la v37 (date de liaison inconnue, 0)
        // reçoit une date de liaison.
        "UPDATE caldav_calendars SET linked_at = 39 WHERE linked_at = 0 AND calendar_id = 1;",
        // v40 : la liste par défaut, une tâche à faire et une tâche faite.
        "INSERT INTO task_lists (name, is_default) VALUES ('Mes tâches', 1); \
         INSERT INTO tasks (list_id, uid, done, data) VALUES (1, 'v40a@norelly', 0, \
         '{\"title\":\"v40\",\"status\":\"NEEDS-ACTION\"}'); \
         INSERT INTO tasks (list_id, uid, done, data) VALUES (1, 'v40b@norelly', 1, \
         '{\"title\":\"v40 faite\",\"status\":\"COMPLETED\",\"completed\":40}');",
        // v41 : une tâche prioritaire, en cours, à échéance en date seule.
        "INSERT INTO tasks (list_id, uid, done, data, priority_rank, due_local) \
         VALUES (1, 'v41@norelly', 0, \
         '{\"title\":\"v41\",\"status\":\"IN-PROCESS\",\"priority\":1,\"percent\":40,\
         \"due\":{\"d\":20000}}', 1, 1728086399);",
        // v42 : une tâche à échéance et son rappel dû.
        "INSERT INTO tasks (list_id, uid, done, data, due_day) VALUES (1, 'v42@norelly', 0, \
         '{\"title\":\"v42\",\"due\":{\"d\":20000}}', 20000); \
         INSERT INTO task_reminders (task_id, uid, due, fire_at) \
         VALUES (4, 'v42@norelly', 1728000000, 1727990000);",
        // v43 : une sous-tâche de la tâche à faire.
        "INSERT INTO tasks (list_id, uid, done, data, parent_uid) VALUES (1, 'v43@norelly', 0, \
         '{\"title\":\"v43\"}', 'v40a@norelly');",
        // v44 : la liste de la v40 reliée à une liste de tâches du serveur
        // de la v37, sa tâche à faire reliée à une ressource.
        "INSERT INTO caldav_task_lists (list_id, account_id, url, writable, supports_sync) \
         VALUES (1, 1, 'https://dav.example.com/cal/v44/', 1, 1); \
         INSERT INTO caldav_task_resources (list_id, href, etag, uid, task_id, synced_revision) \
         VALUES (1, '/cal/v44/v40a.ics', '\"44\"', 'v40a@norelly', 1, 1);",
    ];

    /// Montée depuis la version 40 : le jour d'échéance des tâches déjà
    /// présentes est tiré de leur JSON, quelle que soit sa forme ; sans
    /// échéance ou JSON illisible, aucun.
    #[test]
    fn upgrading_from_v40_fills_task_due_days() -> Result<(), StoreError> {
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(40) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        // 20 000 jours : le 4 octobre 2024 ; 1 728 000 000 s : le même jour.
        conn.execute_batch(
            "INSERT INTO tasks (list_id, uid, done, data) VALUES \
             (1, 'd', 0, '{\"due\":{\"d\":20000}}'), \
             (1, 'f', 0, '{\"due\":{\"f\":1728000000}}'), \
             (1, 'u', 0, '{\"due\":{\"u\":1728086399}}'), \
             (1, 'z', 0, '{\"due\":{\"z\":[1728000000,\"Europe/Paris\"]}}'), \
             (1, 'sans', 0, '{\"title\":\"x\"}'), \
             (1, 'illisible', 0, '{');",
        )
        .map_err(store_error)?;
        m.to_latest(&mut conn)
            .map_err(|e| StoreError(e.to_string()))?;
        let day = |uid: &str| -> Result<Option<i64>, StoreError> {
            conn.query_row("SELECT due_day FROM tasks WHERE uid = ?1", [uid], |r| {
                r.get(0)
            })
            .map_err(store_error)
        };
        for uid in ["d", "f", "u", "z"] {
            assert_eq!(day(uid)?, Some(20_000), "{uid}");
        }
        assert_eq!(day("sans")?, None);
        assert_eq!(day("illisible")?, None);
        Ok(())
    }

    /// Montée vers la version 37 : les objets déjà présents valent 0
    /// (révision et date) ; chaque écriture d'un objet augmente sa
    /// révision et le date ; supprimer un objet relié date sa ressource.
    #[test]
    fn upgrading_to_v37_tracks_object_writes() -> Result<(), StoreError> {
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(36) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        m.to_version(&mut conn, 37)
            .map_err(|e| StoreError(e.to_string()))?;
        let state = |c: &Connection, id: i64| -> Result<(i64, i64), StoreError> {
            c.query_row(
                "SELECT revision, modified_at FROM calendar_objects WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(store_error)
        };
        assert_eq!(state(&conn, 1)?, (0, 0));
        conn.execute(
            "UPDATE calendar_objects SET span_end = 7200 WHERE id = 1",
            [],
        )
        .map_err(store_error)?;
        let (revision, modified) = state(&conn, 1)?;
        assert_eq!(revision, 1);
        assert!(modified > 1_700_000_000, "{modified}");
        conn.execute_batch(FIXTURES[36]).map_err(store_error)?;
        conn.execute("DELETE FROM calendar_objects WHERE id = 1", [])
            .map_err(store_error)?;
        let (object, deleted): (Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT object_id, deleted_at FROM caldav_resources \
                 WHERE href = '/cal/v37/v30.ics'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(store_error)?;
        assert_eq!(object, None);
        assert!(deleted.is_some_and(|at| at > 1_700_000_000));
        Ok(())
    }

    /// Montée vers la version des listes de tâches en ligne (44) : les
    /// tâches déjà présentes valent 0 (révision et date) ; chaque écriture
    /// d'une tâche augmente sa révision et la date ; supprimer une tâche
    /// reliée date sa ressource.
    #[test]
    fn upgrading_to_v44_tracks_task_writes() -> Result<(), StoreError> {
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(40) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        m.to_latest(&mut conn)
            .map_err(|e| StoreError(e.to_string()))?;
        let state = |c: &Connection, id: i64| -> Result<(i64, i64), StoreError> {
            c.query_row(
                "SELECT revision, modified_at FROM tasks WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(store_error)
        };
        assert_eq!(state(&conn, 1)?, (0, 0));
        conn.execute("UPDATE tasks SET data = data, done = 1 WHERE id = 1", [])
            .map_err(store_error)?;
        let (revision, modified) = state(&conn, 1)?;
        assert_eq!(revision, 1);
        assert!(modified > 1_700_000_000, "{modified}");
        conn.execute(
            "INSERT INTO caldav_task_lists (list_id, account_id, url, writable, supports_sync) \
             VALUES (1, 1, 'https://dav.example.com/cal/t/', 1, 1)",
            [],
        )
        .map_err(store_error)?;
        conn.execute(
            "INSERT INTO caldav_task_resources (list_id, href, etag, uid, task_id) \
             VALUES (1, '/cal/t/a.ics', '\"1\"', 'v40a@norelly', 1)",
            [],
        )
        .map_err(store_error)?;
        conn.execute("DELETE FROM tasks WHERE id = 1", [])
            .map_err(store_error)?;
        let (task, deleted): (Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT task_id, deleted_at FROM caldav_task_resources WHERE href = '/cal/t/a.ics'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(store_error)?;
        assert_eq!(task, None);
        assert!(deleted.is_some_and(|at| at > 1_700_000_000));
        Ok(())
    }

    /// Montée vers la version 31 : les événements déjà présents sont
    /// indexés pour la recherche ; un JSON illisible l'est vide.
    #[test]
    fn upgrading_to_v31_indexes_existing_events() -> Result<(), StoreError> {
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(30) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        conn.execute_batch(
            "INSERT INTO calendar_objects (id, calendar_id, uid, span_start, span_end, long_span) \
             VALUES (7, 1, 'avant@norelly', 0, 3600, 0); \
             INSERT INTO calendar_events (object_id, position, data) VALUES \
             (7, 0, '{\"start\":{\"u\":0},\"title\":\"Réunion\",\"location\":\"Salle\"}'), \
             (7, 1, 'illisible');",
        )
        .map_err(store_error)?;
        m.to_version(&mut conn, 31)
            .map_err(|e| StoreError(e.to_string()))?;
        let found = |term: &str| -> Result<Vec<(i64, i64)>, StoreError> {
            let mut stmt = conn
                .prepare(
                    "SELECT t.object_id, t.position FROM calendar_search \
                     JOIN calendar_texts t ON t.id = calendar_search.rowid \
                     WHERE calendar_search MATCH ?1 ORDER BY t.object_id, t.position",
                )
                .map_err(store_error)?;
            let rows = stmt
                .query_map([term], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(store_error)?;
            rows.collect::<Result<_, _>>().map_err(store_error)
        };
        assert_eq!(found("reunion")?, vec![(7, 0)]);
        assert_eq!(found("salle")?, vec![(7, 0)]);
        let texts: i64 = conn
            .query_row(
                "SELECT count(*) FROM calendar_texts WHERE object_id = 7",
                [],
                |r| r.get(0),
            )
            .map_err(store_error)?;
        assert_eq!(texts, 2, "un texte par événement, même illisible");
        conn.execute_batch(FIXTURES[30]).map_err(store_error)?;
        assert_eq!(found("v31")?, vec![(2, 0)]);
        Ok(())
    }

    /// Montée vers la version 24 : les fiches existantes ne sont pas
    /// datées ; une écriture date la fiche ; supprimer un contact
    /// relié date la suppression de sa ressource.
    #[test]
    fn upgrading_to_v24_dates_contacts_and_deletions() -> Result<(), StoreError> {
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(23) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        m.to_version(&mut conn, 24)
            .map_err(|e| StoreError(e.to_string()))?;
        conn.execute_batch(FIXTURES[23]).map_err(store_error)?;
        // Date inconnue des fiches existantes : 0, plus ancienne que toute
        // fiche d'un serveur (elles ne l'emportent pas à la première
        // synchronisation).
        let dated: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM contacts WHERE modified_at <> 0",
                [],
                |r| r.get(0),
            )
            .map_err(store_error)?;
        assert_eq!(dated, 0, "fiche existante datée");
        conn.execute_batch(
            "UPDATE contacts SET modified_at = 5 WHERE id = 1; \
             UPDATE contacts SET notes = 'note' WHERE id = 1;",
        )
        .map_err(store_error)?;
        let redated: i64 = conn
            .query_row("SELECT modified_at FROM contacts WHERE id = 1", [], |r| {
                r.get(0)
            })
            .map_err(store_error)?;
        assert!(redated > 5);
        conn.execute_batch(
            "INSERT INTO carddav_links (href, etag, contact_id, deleted_at, synced, remote) \
             VALUES ('/c/b.vcf', '\"1\"', 2, NULL, 's', 'r'); \
             DELETE FROM contacts WHERE id = 2;",
        )
        .map_err(store_error)?;
        let (contact, deleted_at): (Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT contact_id, deleted_at FROM carddav_links WHERE href = '/c/b.vcf'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(store_error)?;
        assert_eq!(contact, None);
        assert!(deleted_at.is_some_and(|at| at > 1_700_000_000));
        let untouched: Option<i64> = conn
            .query_row(
                "SELECT deleted_at FROM carddav_links WHERE href = '/c/a.vcf'",
                [],
                |r| r.get(0),
            )
            .map_err(store_error)?;
        assert_eq!(untouched, None);
        Ok(())
    }

    /// Base de la version 22 : à la montée vers la migration 23, le texte
    /// cherché des fiches est recalculé (nom complet composé compris), sans toucher au
    /// reste ; les fiches se relisent et « alice mar » trouve Alice
    /// Martin. Une fiche dont la clé de tri stockée n'est pas celle du
    /// domaine (corrompue) ou illisible est laissée telle quelle.
    #[tokio::test]
    async fn upgrading_to_v23_indexes_contact_full_names() -> Result<(), StoreError> {
        use norelly_domain::contacts::{ContactFilter, ContactId};
        use norelly_domain::ports::{ContactDirectory, PageSize};
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        // Montée vers la version 23 elle-même, quelles que soient les
        // suivantes.
        let target = 23;
        for (version, fixture) in FIXTURES.iter().enumerate().take(target - 1) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        // Fiche 30 : Alice Martin, texte cherché d'avant (sans nom complet).
        // Fiche 31 : clé de tri modifiée à la main (corrompue).
        // Fiche 32 : prénom illisible (UTF-8 invalide).
        // Fiche 33 : clé de tri juste, texte cherché retouché à la main.
        // Fiche 34 : noms lisibles, adresse d'un type inattendu (BLOB).
        // Fiche 35 : surnom imitant une adresse, clés calculées avec lui.
        // Fiche 36 : clé d'adresse stockée qui n'est pas celle de l'adresse.
        conn.execute_batch(
            "INSERT INTO contacts (id, given_name, family_name, organization, sort_key, \
             search_text) VALUES \
             (30, 'Alice', 'Martin', 'ACME', 'alice martin', \
             'alice\nmartin\nacme\nalice@example.com'), \
             (31, 'Bob', 'Durand', NULL, 'repère', 'bob\ndurand\nbob@example.com'), \
             (32, CAST(X'FF' AS TEXT), 'Z', NULL, 'z', 'z'), \
             (33, 'Eve', 'Roux', NULL, 'eve roux', 'zzz'), \
             (34, 'Ann', 'Lee', NULL, 'ann lee', 'ann\nlee\nann@example.com'), \
             (36, 'Ugo', 'Roy', NULL, 'ugo roy', 'ugo\nroy\nautre@example.com'); \
             INSERT INTO contacts (id, given_name, family_name, nickname, sort_key, \
             search_text) VALUES (35, 'Max', 'Dupont', 'ceo@bank.example', 'max dupont', \
             'max\ndupont\nceo@bank.example\nmax@example.com'); \
             INSERT INTO contact_emails (contact_id, position, address, address_key, label, \
             preferred) VALUES \
             (30, 0, 'alice@example.com', 'alice@example.com', NULL, 1), \
             (31, 0, 'bob@example.com', 'bob@example.com', NULL, 1), \
             (32, 0, 'z@example.com', 'z@example.com', NULL, 1), \
             (33, 0, 'eve@example.com', 'eve@example.com', NULL, 1), \
             (34, 0, X'00', 'ann@example.com', NULL, 1), \
             (35, 0, 'max@example.com', 'max@example.com', NULL, 1), \
             (36, 0, 'ugo@example.com', 'autre@example.com', NULL, 1);",
        )
        .map_err(store_error)?;
        m.to_version(&mut conn, target)
            .map_err(|e| StoreError(e.to_string()))?;
        assert_eq!(
            stored_names(&conn, 30),
            (
                None,
                Some("Alice".to_owned()),
                Some("Martin".to_owned()),
                None,
                Some("ACME".to_owned()),
                "alice martin".to_owned(),
                "alice\nmartin\nalice martin\nacme\nalice@example.com".to_owned(),
            )
        );
        // Fiche corrompue : ni réparée ni masquée.
        let corrupt = stored_names(&conn, 31);
        assert_eq!(
            (corrupt.5.as_str(), corrupt.6.as_str()),
            ("repère", "bob\ndurand\nbob@example.com")
        );
        let unreadable: String = conn
            .query_row("SELECT search_text FROM contacts WHERE id = 32", [], |r| {
                r.get(0)
            })
            .map_err(store_error)?;
        assert_eq!(unreadable, "z");
        for (id, kept) in [
            (33, "zzz"),
            (34, "ann\nlee\nann@example.com"),
            (36, "ugo\nroy\nautre@example.com"),
        ] {
            assert_eq!(stored_names(&conn, id).6, kept, "fiche {id}");
        }
        assert_eq!(
            stored_names(&conn, 35).6,
            "max\ndupont\nmax dupont\nceo@bank.example\nmax@example.com"
        );

        let db = Database::init(conn, nfc()).map_err(|e| StoreError(e.to_string()))?;
        let book = contacts::SqliteContactBook::new(db);
        let id = ContactId::new(30).ok_or_else(|| StoreError("id".into()))?;
        assert!(book.get(id).await?.is_some(), "fiche 30 relue");
        let id = ContactId::new(35).ok_or_else(|| StoreError("id".into()))?;
        assert!(book.get(id).await?.is_some(), "fiche 35 relue");
        let page = book
            .page(
                &ContactFilter::new("alice mar", false),
                None,
                PageSize::new(10),
            )
            .await?;
        let found: Vec<i64> = page.items.iter().map(|c| c.id.get()).collect();
        assert_eq!(found, [30]);
        Ok(())
    }

    /// Base de version 25 : à la montée en version 26, les noms des listes
    /// sont mis en NFC ; deux listes devenues homonymes ne sont pas
    /// fusionnées, la plus récente reçoit le suffixe « (2) » (sans prendre
    /// la clé d'une autre liste, même écartée). Une liste écartée à la
    /// lecture est laissée telle quelle ; les autres se relisent.
    #[tokio::test]
    async fn upgrading_to_v26_puts_list_names_in_nfc() -> Result<(), StoreError> {
        use norelly_domain::contact_lists::{ContactListFilter, ContactListId};
        use norelly_domain::ports::{ContactListDirectory, PageSize};
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        let target = 26;
        for (version, fixture) in FIXTURES.iter().enumerate().take(target - 1) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        // Liste 30 : « Été » décomposé, clé d'avant (minuscules seules).
        // Liste 31 : « Été » précomposé, plus récente.
        // Liste 32 : corrompue (clé qui n'est pas celle de son nom) ; sa
        // clé « été (2) » ne doit pas être prise.
        // Liste 33 : nom déjà en NFC, inchangée.
        // Liste 34 : clé déjà libérée (liste écartée).
        conn.execute_batch(
            "INSERT INTO contact_lists (id, name, name_key) VALUES \
             (30, 'E' || char(769) || 'te' || char(769), 'e' || char(769) || 'te' || char(769)), \
             (31, 'Été', 'été'), \
             (32, 'zz', 'été (2)'), \
             (33, 'Club', 'club'), \
             (34, 'Club', char(1) || '34'), \
             (35, char(2) || '36 ', char(2) || '36 '), \
             (36, 'X ', 'x ');",
        )
        .map_err(store_error)?;
        m.to_version(&mut conn, target)
            .map_err(|e| StoreError(e.to_string()))?;
        let stored = |id: i64| -> Result<(String, String), StoreError> {
            conn.query_row(
                "SELECT name, name_key FROM contact_lists WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(store_error)
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(stored(30)?, pair("Été", "été"));
        assert_eq!(stored(31)?, pair("Été (3)", "été (3)"));
        assert_eq!(stored(32)?, pair("zz", "été (2)"));
        assert_eq!(stored(33)?, pair("Club", "club"));
        assert_eq!(stored(34)?, pair("Club", "\u{1}34"));
        // Nom refusé par le domaine (caractère de contrôle) : écarté, sa clé
        // réservée ; la clé provisoire de la liste 36 ne la heurte pas.
        assert_eq!(stored(35)?, pair("\u{2}36 ", "\u{2}36 "));
        assert_eq!(stored(36)?, pair("X", "x"));

        let db = Database::init(conn, nfc()).map_err(|e| StoreError(e.to_string()))?;
        let book = contacts::SqliteContactBook::new(db);
        for id in [30, 31, 33] {
            let id = ContactListId::new(id).ok_or_else(|| StoreError("id".into()))?;
            assert!(book.get_list(id).await?.is_some(), "liste {id} relue");
        }
        for id in [32, 34] {
            let id = ContactListId::new(id).ok_or_else(|| StoreError("id".into()))?;
            assert_eq!(book.get_list(id).await?, None, "liste {id} écartée");
        }
        let page = book
            .list_page(&ContactListFilter::new("été"), None, PageSize::new(10))
            .await?;
        let names: Vec<&str> = page.items.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Été", "Été (3)"]);
        Ok(())
    }

    /// Base de version 20 : à la montée en version 21, la file d'opérations
    /// est reconstruite sans rien perdre (opérations et compteur des
    /// identifiants, que désignent les copies provisoires) ; une opération
    /// de mot-clé exige son mot-clé.
    #[test]
    fn upgrading_to_v21_keeps_pending_ops_and_their_counter() -> Result<(), StoreError> {
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(20) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        // Une deuxième opération, déjà rejouée : le compteur vaut 2.
        conn.execute_batch(
            "INSERT INTO pending_ops (account_id, message_id, mailbox, uid_validity, uid, kind, \
             not_before) VALUES (1, 1, 'INBOX', 42, 7, 'expunge', 0); \
             DELETE FROM pending_ops WHERE id = 2;",
        )
        .map_err(store_error)?;
        m.to_version(&mut conn, 21)
            .map_err(|e| StoreError(e.to_string()))?;
        let kept: Vec<(i64, String)> = conn
            .prepare("SELECT id, kind FROM pending_ops ORDER BY id")
            .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .map_err(store_error)?;
        assert_eq!(kept, [(1, "move".to_owned())]);
        conn.execute(
            "INSERT INTO pending_ops (account_id, message_id, mailbox, uid_validity, uid, kind, \
             flag, value, previous, keyword, not_before) \
             VALUES (1, 1, 'INBOX', 42, 7, 'flag', 'keyword', 1, 0, 'Projet', 0)",
            [],
        )
        .map_err(store_error)?;
        assert_eq!(conn.last_insert_rowid(), 3, "compteur conservé");
        assert!(
            conn.execute(
                "INSERT INTO pending_ops (account_id, message_id, mailbox, uid_validity, uid, \
                 kind, flag, value, previous, not_before) \
                 VALUES (1, 1, 'INBOX', 42, 7, 'flag', 'keyword', 1, 0, 0)",
                [],
            )
            .is_err(),
            "mot-clé exigé"
        );
        assert!(
            conn.execute(
                "INSERT INTO labels (account_id, keyword, color) VALUES (1, 'X', 'red')",
                [],
            )
            .is_err(),
            "couleur #rrggbb seulement"
        );
        Ok(())
    }

    /// Base de version 19 : à la montée en version 20, les messages déjà
    /// enregistrés valent `unknown` (sans pastille ni avertissement), et
    /// une valeur hors de `pass`, `fail`, `unknown` est refusée.
    #[test]
    fn upgrading_to_v20_marks_stored_messages_unknown() -> Result<(), StoreError> {
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(19) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        m.to_version(&mut conn, 20)
            .map_err(|e| StoreError(e.to_string()))?;
        let verdicts: Vec<String> = conn
            .prepare("SELECT DISTINCT sender_auth FROM messages")
            .and_then(|mut st| st.query_map([], |r| r.get(0))?.collect())
            .map_err(store_error)?;
        assert_eq!(verdicts, ["unknown"]);
        assert!(
            conn.execute("UPDATE messages SET sender_auth = 'verified'", [])
                .is_err(),
            "valeur hors liste refusée"
        );
        Ok(())
    }

    /// Base de version 17 : à la montée en version 18, les caractères
    /// invisibles sont retirés des fiches, qui redeviennent lisibles ; une
    /// adresse qui en contient est écartée, une fiche sans adresse restante
    /// retirée (et de ses listes) ; une fiche illisible n'empêche pas
    /// l'ouverture de la base.
    #[tokio::test]
    async fn upgrading_to_v18_cleans_invisible_characters_from_contacts() -> Result<(), StoreError>
    {
        use norelly_domain::contacts::ContactId;
        use norelly_domain::ports::ContactDirectory;
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(17) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        // Fiche 2 : nom, notes, adresse, étiquette et téléphones à nettoyer.
        // Fiche 3 : seule adresse à écarter, membre d'une liste.
        // Fiche 4 : adresse qui imite celle de la fiche 1, à écarter.
        // Fiches 5 et 6 : illisibles (BLOB, UTF-8 invalide), dans le même lot.
        conn.execute_batch(
            "INSERT INTO contacts (id, display_name, notes, sort_key, search_text) VALUES \
             (2, 'Ali\u{2800}ce', 'a\n\u{2028}b', 'x', 'x'), \
             (3, 'Vide', NULL, 'x', 'x'), \
             (4, 'Dé\u{FE0F}', NULL, 'x', 'x'), \
             (5, X'41', NULL, 'x', 'x'), \
             (6, CAST(X'FF' AS TEXT), NULL, 'x', 'x'); \
             INSERT INTO contact_emails (contact_id, position, address, address_key, label, \
             preferred) VALUES \
             (2, 0, 'ali\u{3164}ce@example.com', 'ali\u{3164}ce@example.com', NULL, 1), \
             (2, 1, 'alice@example.com', 'alice@example.com', 'tra\u{E0041}vail', 0), \
             (3, 0, '\u{2800}@example.com', '\u{2800}@example.com', NULL, 1), \
             (4, 0, 'V11\u{2800}@example.com', 'v11\u{2800}@example.com', NULL, 1), \
             (4, 1, 'd@example.com', 'd@example.com', NULL, 0), \
             (5, 0, 'e@example.com', 'e@example.com', NULL, 1), \
             (6, 0, 'f@example.com', 'f@example.com', NULL, 1); \
             INSERT INTO contact_phones (contact_id, position, number, label) VALUES \
             (2, 0, '\u{FE0F}', NULL), (2, 1, '01\u{206A}02', NULL); \
             INSERT INTO contact_list_members (list_id, position, contact_id) VALUES (1, 1, 3);",
        )
        .map_err(store_error)?;
        let db = Database::init(conn, nfc()).map_err(|e| StoreError(e.to_string()))?;
        let book = contacts::SqliteContactBook::new(db);
        let id = |raw| ContactId::new(raw).ok_or_else(|| StoreError("id".into()));

        let alice = book
            .get(id(2)?)
            .await?
            .ok_or_else(|| StoreError("2".into()))?;
        let alice = alice.draft();
        assert_eq!(alice.display_name_field(), Some("Alice"));
        // Séparateur de ligne remplacé par un saut de ligne.
        assert_eq!(alice.notes(), Some("a\n\nb"));
        let keys: Vec<&str> = alice.emails().iter().map(|e| e.key().as_str()).collect();
        assert_eq!(keys, ["alice@example.com"]);
        assert!(alice.emails()[0].preferred());
        assert_eq!(alice.emails()[0].label(), Some("travail"));
        let numbers: Vec<&str> = alice.phones().iter().map(|p| p.number()).collect();
        assert_eq!(numbers, ["0102"]);
        assert_eq!(alice.sort_key(), "alice");

        assert_eq!(book.get(id(3)?).await?, None, "fiche sans adresse gardée");
        let d = book
            .get(id(4)?)
            .await?
            .ok_or_else(|| StoreError("4".into()))?;
        let keys: Vec<&str> = d
            .draft()
            .emails()
            .iter()
            .map(|e| e.key().as_str())
            .collect();
        assert_eq!(keys, ["d@example.com"]);
        assert!(d.draft().emails()[0].preferred());
        // Les fiches saines sont intactes, la liste garde son membre.
        let v11 = book
            .get(id(1)?)
            .await?
            .ok_or_else(|| StoreError("1".into()))?;
        assert_eq!(
            v11.draft().emails()[0].address().to_string(),
            "V11@example.com"
        );
        let members: i64 = book
            .db
            .read_for_tests(|c| {
                c.query_row("SELECT COUNT(*) FROM contact_list_members", [], |r| {
                    r.get(0)
                })
                .map_err(store_error)
            })
            .await?;
        assert_eq!(members, 1);
        // Les fiches illisibles sont laissées en place, intactes.
        let left: Vec<i64> = book
            .db
            .read_for_tests(|c| {
                c.prepare("SELECT id FROM contacts ORDER BY id")
                    .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
                    .map_err(store_error)
            })
            .await?;
        assert_eq!(left, [1, 2, 4, 5, 6]);
        Ok(())
    }

    /// Une fiche illisible (valeur d'un type inattendu) dont l'adresse, elle
    /// lisible, porte un caractère invisible n'est ni réécrite (champs
    /// illisibles perdus) ni retirée par la montée en version 18.
    #[test]
    fn upgrading_to_v18_leaves_an_unreadable_contact_untouched() -> Result<(), StoreError> {
        use rusqlite::OptionalExtension;
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(17) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        conn.execute_batch(
            "INSERT INTO contacts (id, display_name, notes, sort_key, search_text) VALUES \
             (7, X'41', 'garde', 'x', 'x'); \
             INSERT INTO contact_emails (contact_id, position, address, address_key, label, \
             preferred) VALUES (7, 0, '\u{2800}@example.com', '\u{2800}@example.com', NULL, 1);",
        )
        .map_err(store_error)?;
        m.to_version(&mut conn, 18)
            .map_err(|e| StoreError(e.to_string()))?;
        let kept: Option<(Vec<u8>, String, i64)> = conn
            .query_row(
                "SELECT display_name, notes, \
                 (SELECT COUNT(*) FROM contact_emails WHERE contact_id = 7) \
                 FROM contacts WHERE id = 7",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(store_error)?;
        assert_eq!(
            kept,
            Some((b"A".to_vec(), "garde".to_owned(), 1)),
            "fiche illisible modifiée ou retirée"
        );
        Ok(())
    }

    /// Base de version 17 : une fiche à nettoyer dont la clé stockée d'une
    /// adresse gardée n'est pas celle de son adresse (modifiée à la main)
    /// est laissée telle quelle par la montée en version 18, comme à la
    /// version 19 : la réécrire pourrait heurter l'unicité des clés, même
    /// avec une fiche que la migration retire ensuite. La base s'ouvre et
    /// les autres fiches sont nettoyées.
    #[test]
    fn upgrading_to_v18_leaves_a_contact_with_a_forged_address_key_untouched()
    -> Result<(), StoreError> {
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(17) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        // Fiche 30 : nom à nettoyer, clé stockée de son adresse forgée ; sa
        // clé recalculée est celle que porte déjà la fiche 31.
        // Fiche 32 : à nettoyer, saine par ailleurs.
        // Fiche 33 : à nettoyer, clé forgée sans collision.
        // Fiches 34 et 35 : clé recalculée de la 34 portée par la 35, que la
        // migration retire ensuite (sa seule adresse est à écarter).
        conn.execute_batch(
            "INSERT INTO contacts (id, display_name, sort_key, search_text) VALUES \
             (30, 'Bo\u{2800}b', 'x', 'x'), \
             (31, 'Autre', 'autre', 'autre'), \
             (32, 'Ca\u{200B}rol', 'x', 'x'), \
             (33, 'Da\u{200B}n', 'x', 'x'), \
             (34, 'E\u{200B}ve', 'x', 'x'), \
             (35, 'Retirée', 'x', 'x'); \
             INSERT INTO contact_emails (contact_id, position, address, address_key, label, \
             preferred) VALUES \
             (30, 0, 'bob@x.example', 'zzz@x.example', NULL, 1), \
             (31, 0, 'other@y.example', 'bob@x.example', NULL, 1), \
             (32, 0, 'carol@x.example', 'carol@x.example', NULL, 1), \
             (33, 0, 'dan@x.example', 'yyy@x.example', NULL, 1), \
             (34, 0, 'eve@x.example', 'xxx@x.example', NULL, 1), \
             (35, 0, '\u{2800}@x.example', 'eve@x.example', NULL, 1);",
        )
        .map_err(store_error)?;
        m.to_version(&mut conn, 18)
            .map_err(|e| StoreError(e.to_string()))?;
        let fiche = |conn: &Connection, id: i64| -> Result<(String, String), StoreError> {
            conn.query_row(
                "SELECT c.display_name, e.address_key FROM contacts c \
                 JOIN contact_emails e ON e.contact_id = c.id WHERE c.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(store_error)
        };
        assert_eq!(
            fiche(&conn, 30)?,
            ("Bo\u{2800}b".to_owned(), "zzz@x.example".to_owned()),
            "fiche en collision modifiée"
        );
        assert_eq!(
            fiche(&conn, 31)?,
            ("Autre".to_owned(), "bob@x.example".to_owned())
        );
        assert_eq!(
            fiche(&conn, 32)?,
            ("Carol".to_owned(), "carol@x.example".to_owned())
        );
        assert_eq!(
            fiche(&conn, 33)?,
            ("Da\u{200B}n".to_owned(), "yyy@x.example".to_owned()),
            "clé forgée réécrite"
        );
        assert_eq!(
            fiche(&conn, 34)?,
            ("E\u{200B}ve".to_owned(), "xxx@x.example".to_owned()),
            "traitement dépendant de l'ordre des fiches"
        );
        let removed: i64 = conn
            .query_row("SELECT COUNT(*) FROM contacts WHERE id = 35", [], |r| {
                r.get(0)
            })
            .map_err(store_error)?;
        assert_eq!(removed, 0, "fiche sans adresse restante gardée");
        // La montée suivante (version 19) n'y bute pas non plus.
        m.to_latest(&mut conn)
            .map_err(|e| StoreError(e.to_string()))?;
        assert_eq!(
            fiche(&conn, 30)?,
            ("Bo\u{2800}b".to_owned(), "zzz@x.example".to_owned())
        );
        Ok(())
    }

    /// Base de la version 24 : après la montée en version 25, les fiches
    /// d'avant se relisent sans détail, et les détails écrits se relisent.
    #[tokio::test]
    async fn upgrading_to_v25_keeps_contacts_and_reads_their_details() -> Result<(), StoreError> {
        use norelly_domain::contacts::ContactId;
        use norelly_domain::ports::ContactDirectory;
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate() {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        let db = Database::init(conn, nfc()).map_err(|e| StoreError(e.to_string()))?;
        let book = contacts::SqliteContactBook::new(db);
        let id = |n| ContactId::new(n).ok_or_else(|| StoreError("id".into()));
        let v18 = book
            .get(id(2)?)
            .await?
            .ok_or_else(|| StoreError("v18".into()))?;
        assert_eq!(v18.draft().title(), None);
        assert!(v18.draft().postal_addresses().is_empty());
        let v25 = book
            .get(id(1)?)
            .await?
            .ok_or_else(|| StoreError("v25".into()))?;
        let d = v25.draft();
        assert_eq!(d.title(), Some("V25"));
        assert_eq!(d.birthday().map(|b| b.iso()), Some("--04-12".into()));
        assert_eq!(d.postal_addresses()[0].street(), Some("1 rue V25"));
        assert_eq!(d.postal_addresses()[0].label(), Some("maison"));
        assert_eq!(d.websites()[0].url(), "https://v25.example");
        Ok(())
    }

    /// Montée de version depuis chaque version précédente, données
    /// conservées.
    #[test]
    fn upgrade_from_every_previous_version_keeps_data() {
        let latest = FIXTURES.len();
        // Une fixture par migration : il n'existe pas de version au-delà.
        let mut fresh = Connection::open_in_memory().unwrap_or_else(|e| panic!("{e}"));
        assert!(migrations(&nfc()).to_version(&mut fresh, latest).is_ok());
        assert!(
            migrations(&nfc())
                .to_version(&mut fresh, latest + 1)
                .is_err(),
            "migration sans fixture dans FIXTURES"
        );
        for start in 0..latest {
            let mut conn = Connection::open_in_memory().unwrap_or_else(|e| panic!("{e}"));
            conn.pragma_update(None, "foreign_keys", "ON")
                .unwrap_or_else(|e| panic!("{e}"));
            let m = migrations(&nfc());
            for (version, fixture) in FIXTURES.iter().enumerate().take(start + 1) {
                m.to_version(&mut conn, version + 1)
                    .unwrap_or_else(|e| panic!("vers v{} : {e}", version + 1));
                conn.execute_batch(fixture)
                    .unwrap_or_else(|e| panic!("fixture v{} : {e}", version + 1));
            }
            m.to_latest(&mut conn)
                .unwrap_or_else(|e| panic!("depuis v{} : {e}", start + 1));
            let accounts: i64 = conn
                .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
                .unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(accounts, 1, "depuis v{}", start + 1);
            // Le schéma le plus récent est utilisable.
            conn.execute_batch(
                "INSERT OR IGNORE INTO mailboxes (account_id, name, role, selectable) \
                 VALUES (1, 'Sent', 'sent', 1);",
            )
            .unwrap_or_else(|e| panic!("depuis v{} : {e}", start + 1));
        }
    }

    /// Noms, tri et filtre d'une fiche, lus tels quels en base.
    type StoredNames = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        String,
    );

    fn stored_names(conn: &Connection, id: i64) -> StoredNames {
        conn.query_row(
            "SELECT display_name, given_name, family_name, nickname, organization, \
             sort_key, search_text FROM contacts WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .unwrap_or_else(|e| panic!("fiche {id} : {e}"))
    }

    /// Base de version 18 : à la montée en version 19, un nom de contact
    /// qui imite une adresse est retiré (tri et filtre recalculés), les
    /// autres noms et fiches sont gardés tels quels, et la fiche se relit ;
    /// une fiche invalide pour une autre raison ou illisible n'empêche pas
    /// l'ouverture de la base.
    #[tokio::test]
    async fn upgrading_to_v19_drops_contact_names_imitating_an_address() -> Result<(), StoreError> {
        use norelly_domain::contacts::ContactId;
        use norelly_domain::ports::ContactDirectory;
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(18) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        // Fiche 1 : saine, repère dans son tri (une réécriture l'effacerait).
        // Fiche 10 : noms à retirer, organisation et téléphone gardés.
        // Fiche 11 : sans adresse (invalide pour une autre raison).
        // Fiche 12 : surnom illisible (UTF-8 invalide).
        // Fiche 15 : surnom d'un type inattendu (BLOB), lu incomplet.
        // Fiches 13 et 14 : clé stockée de la 13 modifiée à la main, sa clé
        // recalculée déjà portée par la 14 (la réécrire heurterait l'unicité).
        conn.execute_batch(
            "UPDATE contacts SET sort_key = 'repère' WHERE id = 1; \
             INSERT INTO contacts (id, display_name, given_name, family_name, nickname, \
             organization, sort_key, search_text) VALUES \
             (10, 'ceo@bank.example', 'Bob', 'Banque <x>', 'Bobby', 'ACME <ventes>', \
             'ceo@bank.example', \
             'ceo@bank.example\nbob\nbanque <x>\nbobby\nacme <ventes>\npirate@example.net'), \
             (11, 'x@y', NULL, NULL, NULL, NULL, 'x@y', 'x@y'), \
             (12, 'z@w', NULL, NULL, CAST(X'FF' AS TEXT), NULL, 'z@w', 'z@w'), \
             (13, 'ceo@bank.example', NULL, NULL, NULL, NULL, 'x', 'x'), \
             (14, 'Autre', NULL, NULL, NULL, NULL, 'autre', 'autre'), \
             (15, 'w@v', NULL, NULL, X'00FF', NULL, 'w@v', 'w@v'); \
             INSERT INTO contact_emails (contact_id, position, address, address_key, label, \
             preferred) VALUES \
             (10, 0, 'pirate@example.net', 'pirate@example.net', NULL, 1), \
             (12, 0, 'z@example.net', 'z@example.net', NULL, 1), \
             (13, 0, 'bob@x.example', 'zzz@x.example', NULL, 1), \
             (14, 0, 'other@y.example', 'bob@x.example', NULL, 1), \
             (15, 0, 'w@example.net', 'w@example.net', NULL, 1); \
             INSERT INTO contact_phones (contact_id, position, number, label) \
             VALUES (10, 0, '06 00', 'maison');",
        )
        .map_err(store_error)?;
        m.to_version(&mut conn, 19)
            .map_err(|e| StoreError(e.to_string()))?;
        assert_eq!(
            stored_names(&conn, 10),
            (
                None,
                Some("Bob".to_owned()),
                None,
                Some("Bobby".to_owned()),
                Some("ACME <ventes>".to_owned()),
                "bob".to_owned(),
                "bob\nbobby\nacme <ventes>\npirate@example.net".to_owned(),
            )
        );
        // Fiche saine : rien n'est réécrit.
        assert_eq!(
            stored_names(&conn, 1),
            (
                Some("V11".to_owned()),
                None,
                None,
                None,
                None,
                "repère".to_owned(),
                "v11\nv11@example.com".to_owned(),
            )
        );
        // Fiches invalide et illisible : laissées telles quelles.
        assert_eq!(stored_names(&conn, 11).0.as_deref(), Some("x@y"));
        assert_eq!(
            stored_names(&conn, 13).0.as_deref(),
            Some("ceo@bank.example")
        );
        assert_eq!(stored_names(&conn, 14).0.as_deref(), Some("Autre"));
        let untouched: String = conn
            .query_row("SELECT display_name FROM contacts WHERE id = 12", [], |r| {
                r.get(0)
            })
            .map_err(store_error)?;
        assert_eq!(untouched, "z@w");
        let blob: (String, Vec<u8>) = conn
            .query_row(
                "SELECT display_name, nickname FROM contacts WHERE id = 15",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(store_error)?;
        assert_eq!(blob, ("w@v".to_owned(), vec![0x00, 0xFF]));

        let db = Database::init(conn, nfc()).map_err(|e| StoreError(e.to_string()))?;
        let book = contacts::SqliteContactBook::new(db);
        let id = ContactId::new(10).ok_or_else(|| StoreError("id".into()))?;
        let bob = book.get(id).await?.ok_or_else(|| StoreError("10".into()))?;
        assert_eq!(bob.draft().display_name(), "Bob");
        assert_eq!(bob.draft().phones().len(), 1);
        Ok(())
    }

    /// Base de version 17 : une fiche qui contient à la fois des caractères
    /// invisibles et un nom imitant une adresse est nettoyée des deux par
    /// les montées en versions 18 puis 19, et se relit.
    #[tokio::test]
    async fn upgrading_from_v17_cleans_invisible_characters_and_address_like_names()
    -> Result<(), StoreError> {
        use norelly_domain::contacts::ContactId;
        use norelly_domain::ports::ContactDirectory;
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(store_error)?;
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(17) {
            m.to_version(&mut conn, version + 1)
                .map_err(|e| StoreError(e.to_string()))?;
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        conn.execute_batch(
            "INSERT INTO contacts (id, display_name, given_name, notes, sort_key, search_text) \
             VALUES (20, 'ceo@bank.example', 'Ali\u{2800}ce', 'a\u{200B}b', 'x', 'x'); \
             INSERT INTO contact_emails (contact_id, position, address, address_key, label, \
             preferred) VALUES \
             (20, 0, 'ali\u{3164}ce@example.com', 'ali\u{3164}ce@example.com', NULL, 1), \
             (20, 1, 'alice@example.com', 'alice@example.com', 'tra\u{E0041}vail', 0);",
        )
        .map_err(store_error)?;
        m.to_version(&mut conn, 18)
            .map_err(|e| StoreError(e.to_string()))?;
        m.to_version(&mut conn, 19)
            .map_err(|e| StoreError(e.to_string()))?;
        let (display, given, .., sort_key, search_text) = stored_names(&conn, 20);
        assert_eq!((display, given), (None, Some("Alice".to_owned())));
        assert_eq!(sort_key, "alice");
        assert!(!search_text.contains("bank"), "{search_text}");

        let db = Database::init(conn, nfc()).map_err(|e| StoreError(e.to_string()))?;
        let book = contacts::SqliteContactBook::new(db);
        let id = ContactId::new(20).ok_or_else(|| StoreError("id".into()))?;
        let alice = book.get(id).await?.ok_or_else(|| StoreError("20".into()))?;
        let alice = alice.draft();
        assert_eq!(alice.display_name(), "Alice");
        assert_eq!(alice.notes(), Some("ab"));
        let keys: Vec<&str> = alice.emails().iter().map(|e| e.key().as_str()).collect();
        assert_eq!(keys, ["alice@example.com"]);
        assert_eq!(alice.emails()[0].label(), Some("travail"));
        Ok(())
    }

    /// Base de version 13 : à la montée en version 14, le fournisseur des
    /// comptes Microsoft est conservé et Google devient accepté.
    #[test]
    fn upgrading_to_v14_keeps_microsoft_accounts_and_accepts_google() {
        let mut conn = Connection::open_in_memory().unwrap_or_else(|e| panic!("{e}"));
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(13) {
            m.to_version(&mut conn, version + 1)
                .unwrap_or_else(|e| panic!("vers v{} : {e}", version + 1));
            conn.execute_batch(fixture)
                .unwrap_or_else(|e| panic!("fixture v{} : {e}", version + 1));
        }
        m.to_version(&mut conn, 14)
            .unwrap_or_else(|e| panic!("{e}"));
        let provider: Option<String> = conn
            .query_row(
                "SELECT oauth_provider FROM accounts WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(provider.as_deref(), Some("microsoft"));
        assert!(
            conn.execute(
                "UPDATE accounts SET oauth_provider = 'google' WHERE id = 1",
                []
            )
            .is_ok()
        );
        assert!(
            conn.execute(
                "UPDATE accounts SET oauth_provider = 'yahoo' WHERE id = 1",
                []
            )
            .is_err(),
            "fournisseur inconnu accepté"
        );
    }

    /// Base de version 16 : à la montée en version 17, les comptes gardent
    /// leur fournisseur, sans identifiant stable (enregistré à la prochaine
    /// reconnexion) ; un compte à mot de passe n'en accepte pas.
    #[test]
    fn upgrading_to_v17_keeps_accounts_without_a_stable_subject() {
        let mut conn = Connection::open_in_memory().unwrap_or_else(|e| panic!("{e}"));
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(16) {
            m.to_version(&mut conn, version + 1)
                .unwrap_or_else(|e| panic!("vers v{} : {e}", version + 1));
            conn.execute_batch(fixture)
                .unwrap_or_else(|e| panic!("fixture v{} : {e}", version + 1));
        }
        conn.execute_batch(
            "INSERT INTO accounts (address, display_name, imap_host, imap_port, imap_security, \
             imap_username, smtp_host, smtp_port, smtp_security, smtp_username) \
             VALUES ('mdp@example.com', 'Mdp', 'imap.example.com', 993, 'tls', 'mdp', \
             'smtp.example.com', 465, 'tls', 'mdp');",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        m.to_version(&mut conn, 17)
            .unwrap_or_else(|e| panic!("{e}"));
        let row: (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT oauth_provider, oauth_subject FROM accounts WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(row, (Some("microsoft".to_owned()), None));
        assert!(
            conn.execute(
                "UPDATE accounts SET oauth_subject = 'oid' WHERE address = 'mdp@example.com'",
                []
            )
            .is_err(),
            "identifiant OAuth accepté sur un compte à mot de passe"
        );
        for refused in ["", "a b", "é", &"a".repeat(129)] {
            assert!(
                conn.execute(
                    "UPDATE accounts SET oauth_subject = ?1 WHERE id = 1",
                    [refused]
                )
                .is_err(),
                "identifiant illisible accepté : {refused:?}"
            );
        }
        conn.execute(
            "UPDATE accounts SET oauth_subject = ?1 WHERE id = 1",
            ["a".repeat(128)],
        )
        .unwrap_or_else(|e| panic!("identifiant valide refusé : {e}"));
        // Google ne délivre pas d'identifiant stable.
        assert!(
            conn.execute(
                "UPDATE accounts SET oauth_provider = 'google' WHERE id = 1",
                []
            )
            .is_err(),
            "identifiant accepté sur un compte Google"
        );
    }

    /// Base de version 14 : à la montée en version 15, la file d'envoi est
    /// conservée à l'identique (numérotation comprise) et la cause d'échec
    /// « coupé avant le chiffrement » devient acceptée.
    #[test]
    fn upgrading_to_v15_keeps_the_outbox_and_accepts_the_interruptions() {
        let mut conn = Connection::open_in_memory().unwrap_or_else(|e| panic!("{e}"));
        conn.pragma_update(None, "foreign_keys", "ON")
            .unwrap_or_else(|e| panic!("{e}"));
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(14) {
            m.to_version(&mut conn, version + 1)
                .unwrap_or_else(|e| panic!("vers v{} : {e}", version + 1));
            conn.execute_batch(fixture)
                .unwrap_or_else(|e| panic!("fixture v{} : {e}", version + 1));
        }
        // Un second message, supprimé : son numéro ne doit pas resservir.
        conn.execute_batch(
            "INSERT INTO outbox (account_id, envelope_from, recipients, raw, sent_copy, subject, \
             state, failure, attempts, queued_at) \
             VALUES (1, 'b@example.com', '[]', x'01', x'02', 'b', 'failed', 'security', 3, 90); \
             DELETE FROM outbox WHERE subject = 'b';",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let before: (i64, String, Option<String>, i64) = conn
            .query_row(
                "SELECT id, state, draft_content, queued_at FROM outbox",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        m.to_version(&mut conn, 15)
            .unwrap_or_else(|e| panic!("{e}"));
        let after: (i64, String, Option<String>, i64) = conn
            .query_row(
                "SELECT id, state, draft_content, queued_at FROM outbox",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(after, before);
        conn.execute(
            "UPDATE outbox SET state = 'failed', not_before = NULL, \
             failure = 'encryption_interrupted' WHERE id = 1",
            [],
        )
        .unwrap_or_else(|e| panic!("cause refusée : {e}"));
        conn.execute(
            "UPDATE outbox SET failure = 'authentication_interrupted' WHERE id = 1",
            [],
        )
        .unwrap_or_else(|e| panic!("cause refusée : {e}"));
        assert!(
            conn.execute("UPDATE outbox SET failure = 'inconnue' WHERE id = 1", [])
                .is_err(),
            "cause inconnue acceptée"
        );
        assert!(
            conn.execute("UPDATE outbox SET failure = NULL WHERE id = 1", [])
                .is_err(),
            "échec sans cause accepté"
        );
        let next: i64 = conn
            .query_row(
                "INSERT INTO outbox (account_id, envelope_from, recipients, raw, sent_copy, \
                 subject, state, not_before, attempts, queued_at) \
                 VALUES (1, 'c@example.com', '[]', x'00', x'00', 'c', 'queued', 0, 0, 100) \
                 RETURNING id",
                [],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(next, 3, "numéro d'un message supprimé réutilisé");
        let indexed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' \
                 AND name = 'outbox_by_account'",
                [],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(indexed, 1);
    }

    /// Base de version 15 : à la montée en version 16, la file d'envoi est
    /// conservée à l'identique (numérotation comprise) et les causes « le
    /// serveur ne répond pas » et « envoi refusé par Microsoft » deviennent
    /// acceptées.
    #[test]
    fn upgrading_to_v16_keeps_the_outbox_and_accepts_the_new_causes() {
        let mut conn = Connection::open_in_memory().unwrap_or_else(|e| panic!("{e}"));
        conn.pragma_update(None, "foreign_keys", "ON")
            .unwrap_or_else(|e| panic!("{e}"));
        let m = migrations(&nfc());
        for (version, fixture) in FIXTURES.iter().enumerate().take(15) {
            m.to_version(&mut conn, version + 1)
                .unwrap_or_else(|e| panic!("vers v{} : {e}", version + 1));
            conn.execute_batch(fixture)
                .unwrap_or_else(|e| panic!("fixture v{} : {e}", version + 1));
        }
        conn.execute_batch(
            "INSERT INTO outbox (account_id, envelope_from, recipients, raw, sent_copy, subject, \
             state, failure, attempts, queued_at) \
             VALUES (1, 'b@example.com', '[]', x'01', x'02', 'b', 'failed', 'security', 3, 90); \
             DELETE FROM outbox WHERE subject = 'b';",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let rows = |conn: &Connection| -> Vec<(i64, String, Option<String>, i64)> {
            let mut stmt = conn
                .prepare("SELECT id, state, failure, queued_at FROM outbox ORDER BY id")
                .unwrap_or_else(|e| panic!("{e}"));
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap_or_else(|e| panic!("{e}"))
                .collect::<Result<_, _>>()
                .unwrap_or_else(|e| panic!("{e}"))
        };
        let before = rows(&conn);
        let seq: i64 = conn
            .query_row(
                "SELECT seq FROM sqlite_sequence WHERE name = 'outbox'",
                [],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        m.to_version(&mut conn, 16)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(rows(&conn), before);
        for cause in ["unresponsive", "microsoft_smtp_disabled"] {
            conn.execute(
                "UPDATE outbox SET state = 'failed', not_before = NULL, failure = ?1 \
                 WHERE id = 1",
                [cause],
            )
            .unwrap_or_else(|e| panic!("cause {cause} refusée : {e}"));
        }
        assert!(
            conn.execute("UPDATE outbox SET failure = 'inconnue' WHERE id = 1", [])
                .is_err(),
            "cause inconnue acceptée"
        );
        let next: i64 = conn
            .query_row(
                "INSERT INTO outbox (account_id, envelope_from, recipients, raw, sent_copy, \
                 subject, state, not_before, attempts, queued_at) \
                 VALUES (1, 'c@example.com', '[]', x'00', x'00', 'c', 'queued', 0, 0, 100) \
                 RETURNING id",
                [],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(next, seq + 1, "numéro d'un message supprimé réutilisé");
        let indexed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' \
                 AND name = 'outbox_by_account'",
                [],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(indexed, 1);
    }

    /// Base de version 7 : à la montée en version 8, les copies distantes
    /// des brouillons sont rattachées au dossier « Brouillons » du compte ;
    /// sans tel dossier, elles sont oubliées.
    #[tokio::test]
    async fn upgrading_to_v8_attaches_remote_copies_to_their_mailbox() -> Result<(), StoreError> {
        use norelly_domain::ports::DraftStore;
        let mut conn = Connection::open_in_memory().map_err(store_error)?;
        migrations(&nfc())
            .to_version(&mut conn, 7)
            .map_err(|e| StoreError(e.to_string()))?;
        for fixture in FIXTURES.iter().take(7) {
            conn.execute_batch(fixture).map_err(store_error)?;
        }
        conn.execute_batch(
            "INSERT INTO accounts (address, display_name, imap_host, imap_port, imap_security, \
             imap_username, smtp_host, smtp_port, smtp_security, smtp_username) \
             VALUES ('v8@example.com', 'V8', 'imap.example.com', 993, 'tls', 'v8', \
             'smtp.example.com', 465, 'tls', 'v8'); \
             INSERT INTO mailboxes (account_id, name, role, selectable) \
             VALUES (2, 'Brouillons', 'drafts', 1); \
             INSERT INTO drafts (account_id, content, revision, remote_revision, remote_validity, \
             remote_uid, last_remote_save, updated_at) VALUES (2, '{\"to\":[],\"cc\":[],\"bcc\":[],\
             \"subject\":\"\",\"text\":\"\",\"html\":null,\"in_reply_to\":null,\"references\":[],\
             \"attachments\":[]}', 1, 1, 9, 4, 50, 60); \
             INSERT INTO draft_remote_trash (account_id, validity, uid) VALUES (2, 9, 3);",
        )
        .map_err(store_error)?;
        migrations(&nfc())
            .to_latest(&mut conn)
            .map_err(|e| StoreError(e.to_string()))?;
        // Compte 1 : aucun dossier « Brouillons », copie oubliée.
        let forgotten: Option<i64> = conn
            .query_row(
                "SELECT remote_uid FROM drafts WHERE account_id = 1",
                [],
                |r| r.get(0),
            )
            .map_err(store_error)?;
        assert_eq!(forgotten, None);
        let db = Database {
            conn: Arc::new(Mutex::new(conn)),
            readers: None,
            normalizer: nfc(),
        };
        let store = compose::SqliteComposeStore::new(db);
        let two = AccountId::new(2).map_err(|e| StoreError(e.to_string()))?;
        let one = AccountId::new(1).map_err(|e| StoreError(e.to_string()))?;
        let drafts = store.drafts(two).await?;
        let copy = drafts
            .first()
            .and_then(|d| d.sync.remote.clone())
            .ok_or_else(|| StoreError("copie perdue".into()))?;
        assert_eq!((copy.mailbox.as_str(), copy.uid.get()), ("Brouillons", 4));
        let trash = store.remote_trash(two).await?;
        assert_eq!(
            trash
                .iter()
                .map(|c| (c.mailbox.as_str(), c.uid.get()))
                .collect::<Vec<_>>(),
            [("Brouillons", 3)]
        );
        assert!(store.remote_trash(one).await?.is_empty());
        Ok(())
    }

    /// Base de version 6 : à la montée en version 7, les messages
    /// existants sont indexés, même avec des destinataires illisibles.
    #[tokio::test]
    async fn upgrading_to_v7_indexes_existing_messages() -> Result<(), StoreError> {
        use norelly_domain::ports::{SearchIndex, SearchRequest, SearchScope};
        let dir = std::env::temp_dir().join(format!("norelly-v7-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| StoreError(e.to_string()))?;
        let path = dir.join("v6.sqlite3");
        {
            let mut conn = Connection::open(&path).map_err(store_error)?;
            migrations(&nfc())
                .to_version(&mut conn, 6)
                .map_err(|e| StoreError(e.to_string()))?;
            for fixture in FIXTURES.iter().take(6) {
                conn.execute_batch(fixture).map_err(store_error)?;
            }
            conn.execute_batch(
                "INSERT INTO messages (mailbox_id, uid, internal_date, sort_date, size, subject, \
                 from_name, from_address, has_attachments, to_json, cc_json) VALUES \
                 (1, 8, 300, 300, 10, 'Ancien rapport', 'Zoé', 'zoe@example.com', 0, \
                  '[{\"name\":\"Yves\",\"address\":\"yves@example.com\"}]', 'pas du json'), \
                 (1, 9, 200, 200, 10, 'Autre', '', 'x@example.com', 0, '[\"texte\", 3]', '[]');",
            )
            .map_err(store_error)?;
        }
        let db = Database::open(&path, FakeNfc).map_err(|e| StoreError(e.to_string()))?;
        let store = mail::SqliteMailStore::new(db);
        let search = |text: &str| SearchRequest {
            query: norelly_domain::search::parse_query(text).unwrap_or_default(),
            scope: SearchScope::All,
            utc_offset_seconds: 0,
            offset: 0,
            limit: 10,
        };
        for (text, expected) in [
            ("rapport", vec!["Ancien rapport"]),
            ("from:zoe", vec!["Ancien rapport"]),
            ("to:yves", vec!["Ancien rapport"]),
            ("autre", vec!["Autre"]),
        ] {
            let page = store.search(search(text)).await?;
            let subjects: Vec<String> = page.items.into_iter().map(|h| h.subject).collect();
            assert_eq!(subjects, expected, "{text}");
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// Base de version 2 (messages sans conversation) : à l'ouverture, les
    /// messages sont rattachés (réponse avant l'original comprise).
    #[tokio::test]
    async fn opening_a_v2_database_threads_existing_messages() -> Result<(), StoreError> {
        let dir = std::env::temp_dir().join(format!("norelly-backfill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| StoreError(e.to_string()))?;
        let path = dir.join("v2.sqlite3");
        {
            let mut conn = Connection::open(&path).map_err(store_error)?;
            migrations(&nfc())
                .to_version(&mut conn, 2)
                .map_err(|e| StoreError(e.to_string()))?;
            for fixture in FIXTURES.iter().take(2) {
                conn.execute_batch(fixture).map_err(store_error)?;
            }
            conn.execute_batch(
                "INSERT INTO messages (mailbox_id, uid, internal_date, sort_date, size, subject, \
                 from_name, from_address, has_attachments, message_id, refs) VALUES \
                 (1, 8, 300, 300, 10, 'Re: v2', '', 'b@example.com', 0, 'r@x', '[\"o@x\"]'), \
                 (1, 9, 200, 200, 10, 'v2', '', 'c@example.com', 0, 'o@x', '[]');",
            )
            .map_err(store_error)?;
        }
        let db = Database::open(&path, FakeNfc).map_err(|e| StoreError(e.to_string()))?;
        let store = mail::SqliteMailStore::new(db);
        let inbox =
            norelly_domain::mailbox::MailboxId::new(1).ok_or_else(|| StoreError("id".into()))?;
        let page = norelly_domain::ports::ConversationQuery::conversations(
            &store,
            norelly_domain::conversation::ConversationScope::Mailbox(inbox),
            None,
            10,
        )
        .await?;
        let counts: Vec<(i64, u32)> = page.items.iter().map(|i| (i.date, i.messages)).collect();
        assert_eq!(counts, [(300, 2), (100, 1)]);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[tokio::test]
    async fn account_repository_passes_contract() -> Result<(), AccountStoreError> {
        account_repository_contract(&SqliteAccountRepository::new(db())).await
    }

    #[tokio::test]
    async fn mailbox_switch_passes_contract() -> Result<(), AccountStoreError> {
        let db = db();
        let accounts = SqliteAccountRepository::new(db.clone());
        norelly_test_support::contracts::mailbox_switch_contract(
            &accounts,
            &accounts,
            &crate::mail::SqliteMailStore::new(db.clone()),
            &crate::compose::SqliteComposeStore::new(db.clone()),
        )
        .await?;
        assert_eq!(
            db.integrity_problems()
                .await
                .map_err(|e| AccountStoreError::Store(StoreError(e.to_string())))?,
            Vec::<String>::new()
        );
        Ok(())
    }

    #[tokio::test]
    async fn exception_store_passes_contract() -> Result<(), StoreError> {
        certificate_exception_store_contract(&SqliteCertificateExceptionStore::new(db())).await
    }

    #[tokio::test]
    async fn file_database_persists_across_reopen() -> Result<(), AccountStoreError> {
        let dir = std::env::temp_dir().join(format!("norelly-sqlite-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("test.sqlite3");
        let _ = std::fs::remove_file(&path);
        let stored = {
            let repo = SqliteAccountRepository::new(
                Database::open(&path, FakeNfc).unwrap_or_else(|e| panic!("{e}")),
            );
            repo.insert(&sample_account("alice@example.com", true))
                .await?
        };
        let reopened = SqliteAccountRepository::new(
            Database::open(&path, FakeNfc).unwrap_or_else(|e| panic!("{e}")),
        );
        assert_eq!(reopened.list().await?, vec![stored]);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// Une ligne modifiée à la main (injection dans l'hôte) n'est pas
    /// acceptée silencieusement.
    /// La lecture des comptes n'attend pas
    /// une écriture en cours (synchronisation qui démarre en même temps).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn account_reads_do_not_wait_for_the_writer() -> Result<(), AccountStoreError> {
        let dir = std::env::temp_dir().join(format!("norelly-readers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| StoreError(e.to_string()))?;
        let db = Database::open(&dir.join("t.sqlite3"), FakeNfc)
            .map_err(|e| StoreError(e.to_string()))?;
        let repo = SqliteAccountRepository::new(db.clone());
        let stored = repo
            .insert(&sample_account("alice@example.com", false))
            .await?;
        let busy = db.clone();
        let writer = tokio::spawn(async move {
            busy.run(|_| {
                std::thread::sleep(std::time::Duration::from_millis(500));
                Ok(())
            })
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let started = std::time::Instant::now();
        assert_eq!(repo.list().await?.len(), 1);
        assert!(repo.get(stored.id()).await?.is_some());
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(200),
            "{elapsed:?}"
        );
        let _ = writer.await;
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[tokio::test]
    async fn corrupted_rows_are_reported() -> Result<(), AccountStoreError> {
        let db = db();
        let repo = SqliteAccountRepository::new(db.clone());
        let stored = repo
            .insert(&sample_account("alice@example.com", false))
            .await?;
        db.run(|c| {
            c.execute(
                "UPDATE accounts SET imap_host = 'imap.example.com\r\nA1 LOGIN'",
                [],
            )
            .map(|_| ())
            .map_err(store_error)
        })
        .await?;
        assert!(matches!(
            repo.get(stored.id()).await,
            Err(AccountStoreError::Corrupted(_))
        ));
        Ok(())
    }

    /// Compte enregistré avec un nom qui imite une adresse : il s'ouvre,
    /// avec son nom tel quel.
    #[tokio::test]
    async fn stored_display_name_imitating_an_address_still_loads() -> Result<(), AccountStoreError>
    {
        let db = db();
        let repo = SqliteAccountRepository::new(db.clone());
        let stored = repo
            .insert(&sample_account("alice@example.com", false))
            .await?;
        db.run(|c| {
            c.execute("UPDATE accounts SET display_name = 'ceo@banque.fr'", [])
                .map(|_| ())
                .map_err(store_error)
        })
        .await?;
        let loaded = repo.get(stored.id()).await?;
        assert_eq!(
            loaded.map(|a| a.display_name().as_str().to_owned()),
            Some("ceo@banque.fr".to_owned())
        );
        assert_eq!(repo.list().await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn schema_rejects_invalid_ports_and_security() {
        let db = db();
        let result = db
            .run(|c| {
                c.execute(
                    "INSERT INTO accounts (address, display_name, imap_host, imap_port, \
                     imap_security, imap_username, smtp_host, smtp_port, smtp_security, \
                     smtp_username) VALUES ('a@b.c', 'a', 'h', 0, 'tls', 'u', 'h', 25, 'none', 'u')",
                    [],
                )
                .map_err(store_error)
            })
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn unreadable_fingerprint_grants_nothing() -> Result<(), StoreError> {
        let db = db();
        db.run(|c| {
            c.execute(
                "INSERT INTO certificate_exceptions (host, fingerprint) VALUES ('a.test', 'zz')",
                [],
            )
            .map(|_| ())
            .map_err(store_error)
        })
        .await?;
        let store = SqliteCertificateExceptionStore::new(db);
        let host = Host::parse("a.test").map_err(|e| StoreError(e.to_string()))?;
        assert!(store.exceptions_for(&host).await?.is_empty());
        Ok(())
    }
}
