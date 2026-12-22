//! Ports (traits) implémentés par les adaptateurs.
//!
//! Les ports asynchrones renvoient `impl Future + Send` (dispatch statique,
//! ADR-008) ; une enveloppe `dyn` pourra être ajoutée au point d'assemblage.

use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::time::Duration;

use crate::account::{Account, AccountDraft, AccountId};
use crate::actions::{
    FlagChange, FolderRef, LocalMessage, Member, PendingOp, QueueChange, StoreOutcome,
};
use crate::address::EmailAddress;
use crate::auth::{AuthError, AuthMechanism};
use crate::calendar::agenda::{Calendar, CalendarId, CalendarName, StoredCalendar};
use crate::calendar::codec::{CalendarCodecError, DecodedCalendar};
use crate::calendar::counter::CounterDecision;
use crate::calendar::expansion::{Expansion, ExpansionError, ExpansionRange, OccurrenceLimit};
use crate::calendar::imip::ItipMail;
use crate::calendar::itip::{Method, RawInvitation};
use crate::calendar::object::CalendarObject;
use crate::calendar::reminder::{DueReminder, PendingReminder, ReminderKey};
use crate::calendar::reply::RecordedResponse;
use crate::calendar::search::EventQuery;
use crate::calendar::subscription::{FeedFailure, FeedUrl, FeedValidators, Subscription};
use crate::calendar::time::{DateTime, Instant, TimeZoneId};
use crate::calendar::zone::{LocalResolution, LocalTime, TimeZoneError};
use crate::capabilities::ServerCapabilities;
use crate::compose::ReplySource;
use crate::compose::draft::{ComposeError, Draft, DraftSync, Recipient, RemoteCopy};
use crate::compose::outbox::OutboxEntry;
use crate::connection::ConnectionError;
use crate::contact_duplicates::DismissedPair;
use crate::contact_export::{ContactSelection, ExportCard, ExportFormat, ExportList, ExportMember};
use crate::contact_import::{ContactCompletion, DecodedContacts, ListImport, PlacedPhoto};
use crate::contact_lists::{ContactList, ContactListDraft, ContactListFilter, ContactListId};
use crate::contact_photo::{PhotoFormat, PhotoRefusal};
use crate::contacts::{
    AddressKey, Contact, ContactDraft, ContactFilter, ContactId, MAX_CONTACT_NAME_CHARS,
};
use crate::conversation::ConversationScope;
use crate::credentials::{Credentials, Secret, SecretBytes, Username};
use crate::discovery::{
    AutoconfigRequest, DiscoveredServers, ServerCandidate, SrvRecord, SrvService,
};
use crate::endpoint::{Host, Protocol, ServerEndpoint};
use crate::fetch_policy::{BodyFetch, MimePart, PartPath};
use crate::labels::{KeywordPermission, LabelColor, LabelRewrite, StoredLabel};
use crate::mailbox::{
    Correspondent, Flags, Keyword, ListedMailbox, MailboxId, MailboxName, MailboxRole, MessageMeta,
    ModSeq, RemoteMailbox, Uid,
};
use crate::search::Query;
use crate::security::{CertificateException, PlaintextPolicy};
use crate::sender_auth::SenderAuth;
use crate::settings::Settings;
use crate::sync::{
    FlagUpdate, LocalMailbox, MailboxSyncState, SelectRequest, SelectedMailbox, ServerQuery,
    SyncExtensions,
};
use crate::tasks::agenda::{DueCursor, DueDays, DueScope, DueTasks};
use crate::tasks::list::{StoredTaskList, TaskList, TaskListId, TaskListName};
use crate::tasks::page::{StoredTask, TaskCursor, TaskId, TaskPage, TaskPageSize, TaskView};
use crate::tasks::subtasks::TaskLink;
use crate::tasks::task::Task;

// ---------------------------------------------------------------------------
// Authentification
// ---------------------------------------------------------------------------

/// Mécanisme SASL côté client. Implémentations pures dans
/// [`crate::auth`] : PLAIN, LOGIN, et XOAUTH2 qui renvoie
/// [`AuthError::Unsupported`].
pub trait Authenticator: fmt::Debug + Send + Sync {
    fn mechanism(&self) -> AuthMechanism;

    /// Vrai si la première réponse peut être envoyée avec la commande
    /// (SASL-IR), sans attendre de défi.
    fn supports_initial_response(&self) -> bool;

    /// Réponse au défi n° `step` (0 pour le premier ; `challenge` est déjà
    /// décodé du base64).
    fn respond(
        &self,
        credentials: &Credentials,
        step: usize,
        challenge: &[u8],
    ) -> Result<SecretBytes, AuthError>;
}

// ---------------------------------------------------------------------------
// OAuth
// ---------------------------------------------------------------------------

/// Jetons délivrés par un fournisseur OAuth. `Debug` masque les jetons.
#[derive(Debug, Clone)]
pub struct OAuthGrant {
    pub access_token: crate::credentials::Secret,
    /// Durée de validité du jeton d'accès, en secondes.
    pub expires_in: u64,
    /// Nouveau jeton de rafraîchissement, quand le fournisseur en délivre
    /// un (connexion, rotation au rafraîchissement).
    pub refresh_token: Option<crate::credentials::Secret>,
    /// Identité du compte connecté, quand le fournisseur l'a fournie
    /// (connexion interactive).
    pub identity: Option<crate::oauth::OAuthIdentity>,
    /// Scopes accordés, tels que renvoyés par le fournisseur (séparés par
    /// des espaces) ; absents : ceux demandés.
    pub granted_scopes: Option<String>,
}

/// Obtention et rafraîchissement des jetons OAuth (navigateur du système,
/// redirection locale, HTTPS).
pub trait OAuthClient: Send + Sync {
    /// Connexion interactive : ouvre le navigateur du système et attend le
    /// retour de l'utilisateur.
    fn authorize(
        &self,
        config: &crate::oauth::OAuthConfig,
        login_hint: &crate::address::EmailAddress,
    ) -> impl Future<Output = Result<OAuthGrant, crate::oauth::TokenError>> + Send;

    /// Nouveau jeton d'accès à partir du jeton de rafraîchissement.
    fn refresh(
        &self,
        config: &crate::oauth::OAuthConfig,
        refresh_token: &crate::credentials::Secret,
    ) -> impl Future<Output = Result<OAuthGrant, crate::oauth::TokenError>> + Send;
}

// ---------------------------------------------------------------------------
// Trousseau
// ---------------------------------------------------------------------------

/// Erreur de clé de trousseau.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("clé de trousseau invalide")]
pub struct SecretKeyError;

/// Clé d'un secret dans le trousseau, par exemple
/// `imap:alice@example.com@imap.example.com`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SecretKey(String);

impl SecretKey {
    /// Clé du secret d'un utilisateur sur un serveur.
    #[must_use]
    pub fn for_server(protocol: Protocol, username: &Username, host: &Host) -> Self {
        Self(format!("{}:{}@{}", protocol.as_str(), username, host))
    }

    /// Clé du secret d'un compte pour un protocole : `account:7:imap`.
    /// Propre au compte, elle ne peut pas être partagée par deux comptes
    /// (alias utilisant le même identifiant sur le même serveur).
    #[must_use]
    pub fn for_account(id: AccountId, protocol: Protocol) -> Self {
        Self(format!("account:{}:{}", id.get(), protocol.as_str()))
    }

    /// Clé du lien (adresse complète, jeton compris) d'un abonnement, par
    /// l'identifiant de ce lien, jamais repris : `calendar-feed-link:12`.
    #[must_use]
    pub fn for_calendar_feed(link: crate::calendar::subscription::FeedLinkId) -> Self {
        Self(format!("calendar-feed-link:{}", link.get()))
    }

    /// Clé du mot de passe de l'agenda en ligne d'un compte (ADR-019) :
    /// `caldav:7:password`.
    #[must_use]
    pub fn for_caldav(id: AccountId) -> Self {
        Self(format!("caldav:{}:password", id.get()))
    }

    /// Clé libre : non vide, sans caractère de contrôle, 1024 octets au plus.
    pub fn parse(raw: &str) -> Result<Self, SecretKeyError> {
        if raw.is_empty() || raw.len() > 1024 || raw.chars().any(char::is_control) {
            return Err(SecretKeyError);
        }
        Ok(Self(raw.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Erreur du trousseau. Ne contient jamais le secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretStoreError {
    #[error("trousseau du système indisponible : {0}")]
    Unavailable(String),
    #[error("accès au trousseau refusé : {0}")]
    AccessDenied(String),
    #[error("erreur du trousseau : {0}")]
    Backend(String),
}

impl SecretStoreError {
    /// L'erreur vaut pour tout le trousseau (indisponible, accès refusé :
    /// chaque nouvel essai pourrait rouvrir l'invite de déverrouillage),
    /// et non pour la seule clé visée.
    #[must_use]
    pub fn concerns_whole_keyring(&self) -> bool {
        matches!(self, Self::Unavailable(_) | Self::AccessDenied(_))
    }
}

/// Stockage des secrets (trousseau du système). Seul endroit où un mot de
/// passe est conservé.
pub trait SecretStore: Send + Sync {
    /// Secret associé à la clé, `None` s'il n'existe pas.
    fn get(
        &self,
        key: &SecretKey,
    ) -> impl Future<Output = Result<Option<Secret>, SecretStoreError>> + Send;

    /// Enregistre ou remplace le secret.
    fn set(
        &self,
        key: &SecretKey,
        secret: &Secret,
    ) -> impl Future<Output = Result<(), SecretStoreError>> + Send;

    /// Supprime le secret ; sans effet s'il n'existe pas.
    fn delete(&self, key: &SecretKey) -> impl Future<Output = Result<(), SecretStoreError>> + Send;
}

/// Un trousseau partagé est aussi un trousseau (gestionnaire de jetons et
/// commandes).
impl<T: SecretStore> SecretStore for std::sync::Arc<T> {
    fn get(
        &self,
        key: &SecretKey,
    ) -> impl Future<Output = Result<Option<Secret>, SecretStoreError>> + Send {
        (**self).get(key)
    }

    fn set(
        &self,
        key: &SecretKey,
        secret: &Secret,
    ) -> impl Future<Output = Result<(), SecretStoreError>> + Send {
        (**self).set(key, secret)
    }

    fn delete(&self, key: &SecretKey) -> impl Future<Output = Result<(), SecretStoreError>> + Send {
        (**self).delete(key)
    }
}

// ---------------------------------------------------------------------------
// Exceptions de certificats
// ---------------------------------------------------------------------------

/// Erreur d'un dépôt.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("erreur de stockage : {0}")]
pub struct StoreError(pub String);

/// Exceptions de certificats acceptées par l'utilisateur (hôte + empreinte).
pub trait CertificateExceptionStore: Send + Sync {
    /// Exceptions enregistrées pour cet hôte.
    fn exceptions_for(
        &self,
        host: &Host,
    ) -> impl Future<Output = Result<Vec<CertificateException>, StoreError>> + Send;

    /// Enregistre une exception (idempotent).
    fn add(
        &self,
        exception: &CertificateException,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Retire une exception ; sans effet si elle n'existe pas.
    fn remove(
        &self,
        exception: &CertificateException,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// Un dépôt emprunté est aussi un dépôt (partage entre cas d'usage).
impl<T: CertificateExceptionStore> CertificateExceptionStore for &T {
    fn exceptions_for(
        &self,
        host: &Host,
    ) -> impl Future<Output = Result<Vec<CertificateException>, StoreError>> + Send {
        (**self).exceptions_for(host)
    }

    fn add(
        &self,
        exception: &CertificateException,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        (**self).add(exception)
    }

    fn remove(
        &self,
        exception: &CertificateException,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        (**self).remove(exception)
    }
}

// ---------------------------------------------------------------------------
// Connexion aux serveurs
// ---------------------------------------------------------------------------

/// Tout ce qu'il faut pour ouvrir une connexion authentifiée.
///
/// `Debug` ne montre pas le secret (voir [`Credentials`]).
#[derive(Debug, Clone)]
pub struct ConnectRequest {
    pub endpoint: ServerEndpoint,
    pub credentials: Credentials,
    /// Exceptions de certificats valables pour l'hôte de `endpoint`.
    pub certificate_exceptions: Vec<CertificateException>,
    /// Consentements au clair ; l'adaptateur vérifie à nouveau avant toute
    /// connexion (défense en profondeur).
    pub plaintext: PlaintextPolicy,
}

impl ConnectRequest {
    /// Refuse d'envoyer un jeton OAuth hors des serveurs de son
    /// fournisseur ou en clair ([`crate::oauth::token_destination_allowed`]).
    /// Les adaptateurs l'appellent avant toute authentification.
    pub fn authorize_credentials(&self) -> Result<(), AuthError> {
        match self.credentials.oauth() {
            Some(binding) => {
                crate::oauth::token_destination_allowed(binding.provider, &self.endpoint)
            }
            None => Ok(()),
        }
    }
}

/// Nombre maximal d'UID par requête `FETCH` d'en-têtes.
pub const MAX_FETCH_BATCH: usize = 500;

/// Corps téléchargé d'un message.
#[derive(Clone, PartialEq, Eq)]
pub enum FetchedBody {
    /// Message brut complet.
    Full(Vec<u8>),
    /// En-têtes bruts et parties demandées, chacune sous forme d'entité
    /// MIME autonome : ses en-têtes MIME (`BODY[n.MIME]`), une ligne vide,
    /// puis son contenu encodé tel que reçu.
    Partial {
        header: Vec<u8>,
        parts: Vec<(PartPath, Vec<u8>)>,
    },
}

impl fmt::Debug for FetchedBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full(raw) => f.debug_tuple("Full").field(&raw.len()).finish(),
            Self::Partial { header, parts } => f
                .debug_struct("Partial")
                .field("header_len", &header.len())
                .field(
                    "parts",
                    &parts
                        .iter()
                        .map(|(p, b)| (p.to_string(), b.len()))
                        .collect::<Vec<_>>(),
                )
                .finish(),
        }
    }
}

/// Fin d'une attente IDLE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleOutcome {
    /// Le serveur a signalé un changement (`EXISTS`, `EXPUNGE`, `FETCH`,
    /// `VANISHED`) : la boîte est à resynchroniser.
    Changed,
    /// Durée maximale atteinte sans changement : IDLE à renouveler.
    Timeout,
}

/// Session IMAP authentifiée.
pub trait RemoteMailboxSession: Send {
    /// Capacités relues après TLS et authentification.
    fn capabilities(&self) -> &ServerCapabilities;

    /// Active CONDSTORE et QRESYNC si le serveur les annonce (`ENABLE`) ;
    /// renvoie les extensions effectivement utilisables.
    fn enable_sync_extensions(
        &mut self,
    ) -> impl Future<Output = Result<SyncExtensions, ConnectionError>> + Send;

    /// Toutes les boîtes (`LIST "" "*"`), avec leurs attributs.
    fn list_mailboxes(
        &mut self,
    ) -> impl Future<Output = Result<Vec<ListedMailbox>, ConnectionError>> + Send;

    /// Sélectionne une boîte en lecture seule (`EXAMINE`), avec les
    /// paramètres CONDSTORE/QRESYNC demandés.
    fn select(
        &mut self,
        mailbox: &MailboxName,
        request: &SelectRequest,
    ) -> impl Future<Output = Result<SelectedMailbox, ConnectionError>> + Send;

    /// Drapeaux de la boîte sélectionnée.
    fn fetch_flags(
        &mut self,
        query: ServerQuery,
    ) -> impl Future<Output = Result<Vec<FlagUpdate>, ConnectionError>> + Send;

    /// UID de tous les messages de la boîte sélectionnée.
    fn search_all_uids(
        &mut self,
    ) -> impl Future<Output = Result<BTreeSet<Uid>, ConnectionError>> + Send;

    /// Métadonnées (drapeaux, taille, dates, en-têtes, structure) ; au plus
    /// [`MAX_FETCH_BATCH`] UID. Résultat par UID croissant, sans doublon ;
    /// les messages disparus entre-temps en sont absents.
    fn fetch_meta(
        &mut self,
        uids: &[Uid],
    ) -> impl Future<Output = Result<Vec<MessageMeta>, ConnectionError>> + Send;

    /// Corps d'un message, sans le marquer comme lu (`BODY.PEEK`) ;
    /// `None` s'il a disparu.
    fn fetch_body(
        &mut self,
        uid: Uid,
        fetch: &BodyFetch,
    ) -> impl Future<Output = Result<Option<FetchedBody>, ConnectionError>> + Send;

    /// Sélectionne une boîte en lecture-écriture (`SELECT`, avec CONDSTORE
    /// s'il est activé), pour y appliquer des actions.
    fn select_writable(
        &mut self,
        mailbox: &MailboxName,
    ) -> impl Future<Output = Result<SelectedMailbox, ConnectionError>> + Send;

    /// Drapeaux d'un message de la boîte sélectionnée ; `None` s'il a
    /// disparu.
    fn message_flags(
        &mut self,
        uid: Uid,
    ) -> impl Future<Output = Result<Option<Flags>, ConnectionError>> + Send;

    /// Ajoute ou retire un drapeau (`UID STORE … +FLAGS.SILENT` /
    /// `-FLAGS.SILENT`), sous condition `UNCHANGEDSINCE` si `unchanged_since`
    /// est fourni et CONDSTORE actif sur la boîte.
    fn store_flag(
        &mut self,
        uid: Uid,
        change: FlagChange,
        unchanged_since: Option<ModSeq>,
    ) -> impl Future<Output = Result<StoreOutcome, ConnectionError>> + Send;

    /// UID des messages de la boîte sélectionnée qui portent `keyword`
    /// (`UID SEARCH KEYWORD`).
    fn search_keyword(
        &mut self,
        keyword: &Keyword,
    ) -> impl Future<Output = Result<BTreeSet<Uid>, ConnectionError>> + Send;

    /// Ajoute ou retire `keyword` sur les messages `uids` de la boîte
    /// sélectionnée, en une commande (`UID STORE <ensemble>
    /// ±FLAGS.SILENT (keyword)`) ; au plus
    /// [`crate::labels::REWRITE_BATCH`] UID. Les messages disparus
    /// entre-temps sont ignorés par le serveur.
    fn store_keyword(
        &mut self,
        uids: &[Uid],
        keyword: &Keyword,
        add: bool,
    ) -> impl Future<Output = Result<(), ConnectionError>> + Send;

    /// Marque un message `\Deleted` (`UID STORE +FLAGS.SILENT (\Deleted)`).
    fn mark_deleted(
        &mut self,
        uid: Uid,
    ) -> impl Future<Output = Result<(), ConnectionError>> + Send;

    /// `UID MOVE` (RFC 6851).
    fn move_to(
        &mut self,
        uid: Uid,
        to: &MailboxName,
    ) -> impl Future<Output = Result<(), ConnectionError>> + Send;

    /// `APPEND` d'un message dans `mailbox` (sélection inutile), marqué
    /// `\Seen`, et `\Draft` pour un brouillon. Renvoie la copie
    /// (UIDVALIDITY et UID) quand le serveur la donne (UIDPLUS, code
    /// `APPENDUID`). Boîte absente : [`ConnectionError::Rejected`].
    fn append(
        &mut self,
        mailbox: &MailboxName,
        raw: &[u8],
        draft: bool,
    ) -> impl Future<Output = Result<Option<RemoteCopy>, ConnectionError>> + Send;

    /// Crée une boîte (`CREATE`). Nom refusé par le serveur (déjà pris,
    /// interdit, quota) : [`ConnectionError::Rejected`].
    fn create_mailbox(
        &mut self,
        mailbox: &MailboxName,
    ) -> impl Future<Output = Result<(), ConnectionError>> + Send;

    /// Renomme une boîte et ses sous-boîtes (`RENAME`). Refus du serveur
    /// (boîte absente, nom pris, droits) : [`ConnectionError::Rejected`].
    fn rename_mailbox(
        &mut self,
        from: &MailboxName,
        to: &MailboxName,
    ) -> impl Future<Output = Result<(), ConnectionError>> + Send;

    /// Nombre de boîtes que le serveur liste directement sous `parent`
    /// (`LIST "" "<parent><délim>%"`), noms illisibles ou refusés compris,
    /// ainsi que les niveaux intermédiaires d'un sous-dossier plus profond :
    /// zéro seulement si `parent` n'a aucun sous-dossier. Relu juste avant
    /// une suppression, sans la borne de [`list_mailboxes`](Self::list_mailboxes).
    fn count_subfolders(
        &mut self,
        parent: &MailboxName,
        delimiter: char,
    ) -> impl Future<Output = Result<usize, ConnectionError>> + Send;

    /// Supprime une boîte et ses messages (`DELETE`). Refus du serveur :
    /// [`ConnectionError::Rejected`].
    fn delete_mailbox(
        &mut self,
        mailbox: &MailboxName,
    ) -> impl Future<Output = Result<(), ConnectionError>> + Send;

    /// `UID COPY`.
    fn copy_to(
        &mut self,
        uid: Uid,
        to: &MailboxName,
    ) -> impl Future<Output = Result<(), ConnectionError>> + Send;

    /// `UID EXPUNGE` (UIDPLUS) : supprime ce seul message s'il est marqué
    /// `\Deleted`.
    fn expunge_uid(&mut self, uid: Uid)
    -> impl Future<Output = Result<(), ConnectionError>> + Send;

    /// `EXPUNGE` : supprime tous les messages marqués `\Deleted` de la
    /// boîte (voir [`crate::actions::expunge_is_safe`]). Renvoie le nombre
    /// de messages supprimés (réponses `* n EXPUNGE`).
    fn expunge_all(&mut self) -> impl Future<Output = Result<u32, ConnectionError>> + Send;

    /// UID des messages marqués `\Deleted` (`UID SEARCH DELETED`).
    fn deleted_uids(
        &mut self,
    ) -> impl Future<Output = Result<BTreeSet<Uid>, ConnectionError>> + Send;

    /// Attend un changement sur la boîte sélectionnée (`IDLE`), au plus
    /// `max`. Sans IDLE côté serveur, attend `max` puis renvoie
    /// [`IdleOutcome::Changed`] (sondage).
    fn idle(
        &mut self,
        max: Duration,
    ) -> impl Future<Output = Result<IdleOutcome, ConnectionError>> + Send;

    /// Ferme proprement la session (`LOGOUT`).
    fn logout(self) -> impl Future<Output = Result<(), ConnectionError>> + Send;
}

/// Ouverture de sessions IMAP.
pub trait RemoteMailboxConnector: Send + Sync {
    type Session: RemoteMailboxSession;

    /// Connexion, TLS (implicite ou STARTTLS), authentification.
    fn connect(
        &self,
        request: &ConnectRequest,
    ) -> impl Future<Output = Result<Self::Session, ConnectionError>> + Send;
}

/// Message prêt à l'envoi : enveloppe SMTP et message RFC 5322 brut.
#[derive(Clone, PartialEq, Eq)]
pub struct OutgoingMessage {
    pub from: String,
    pub recipients: Vec<String>,
    pub raw: Vec<u8>,
}

impl OutgoingMessage {
    /// Message relu d'un stockage (`None` : valeur illisible) : enveloppe
    /// revalidée et rendue sous sa forme normalisée (une base altérée ne
    /// transmet jamais au transport une adresse hors des invariants). Le second membre vaut `false` dès qu'une
    /// adresse n'est pas valide, qu'aucun destinataire n'est donné ou que le
    /// contenu manque : le message ne porte alors aucune adresse, pour ne
    /// partir ni vide, ni à une partie de ses destinataires.
    #[must_use]
    pub fn reread(
        from: Option<&str>,
        recipients: Option<&[String]>,
        raw: Option<Vec<u8>>,
    ) -> (Self, bool) {
        let address = |raw: &str| EmailAddress::parse(raw).ok().map(|a| a.to_string());
        let recipients = recipients
            .filter(|r| !r.is_empty())
            .and_then(|r| r.iter().map(|a| address(a)).collect::<Option<Vec<_>>>());
        match (from.and_then(address), recipients, raw) {
            (Some(from), Some(recipients), Some(raw)) => (
                Self {
                    from,
                    recipients,
                    raw,
                },
                true,
            ),
            (_, _, raw) => (
                Self {
                    from: String::new(),
                    recipients: Vec::new(),
                    raw: raw.unwrap_or_default(),
                },
                false,
            ),
        }
    }
}

impl fmt::Debug for OutgoingMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutgoingMessage")
            .field("from", &self.from)
            .field("recipients", &self.recipients)
            .field("raw_len", &self.raw.len())
            .finish()
    }
}

/// Échec d'un envoi.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error("adresse invalide : {0}")]
    InvalidAddress(String),
    /// Refus définitif (réponse SMTP 5xx).
    #[error("message refusé par le serveur : {0}")]
    Rejected(String),
    /// Refus temporaire (réponse SMTP 4xx) : à retenter plus tard.
    #[error("message différé par le serveur : {0}")]
    Deferred(String),
    /// Connexion perdue ou délai dépassé pendant la transmission, sans
    /// réponse du serveur : le message est peut-être parti.
    #[error("transmission interrompue, issue incertaine : {0}")]
    Interrupted(String),
}

impl SendError {
    /// Texte pour le journal : la réponse du serveur, qui cite souvent un
    /// destinataire, y perd ses adresses (remplacées par « … »).
    #[must_use]
    pub fn for_log(&self) -> String {
        if matches!(self, Self::InvalidAddress(_)) {
            return "adresse invalide".to_owned();
        }
        let separator = |c: char| {
            c.is_whitespace()
                || matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | '"' | ',' | ';' | ':')
        };
        self.to_string()
            .split_inclusive(separator)
            .map(|part| {
                let word = part.trim_end_matches(separator);
                if word.contains('@') {
                    format!("…{}", &part[word.len()..])
                } else {
                    part.to_owned()
                }
            })
            .collect()
    }
}

/// Envoi de messages (SMTP).
pub trait MailSender: Send + Sync {
    /// Connexion, TLS, authentification, puis fermeture : vérifie que
    /// l'envoi est possible. Renvoie les capacités relues après TLS.
    fn verify(
        &self,
        request: &ConnectRequest,
    ) -> impl Future<Output = Result<ServerCapabilities, ConnectionError>> + Send;

    /// Envoie un message.
    fn send(
        &self,
        request: &ConnectRequest,
        message: &OutgoingMessage,
    ) -> impl Future<Output = Result<(), SendError>> + Send;
}

// ---------------------------------------------------------------------------
// Autodécouverte
// ---------------------------------------------------------------------------

/// Échec d'une source d'autodécouverte. Sans gravité : on passe à la
/// source suivante.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiscoveryError {
    #[error("erreur réseau : {0}")]
    Network(String),
    #[error("délai dépassé")]
    Timeout,
    #[error("réponse invalide : {0}")]
    Invalid(String),
}

/// Client autoconfig (fichiers `config-v1.1.xml` du fournisseur ou de
/// l'ISPDB).
pub trait AutoconfigClient: Send + Sync {
    /// Télécharge et analyse le fichier. `Ok(None)` : aucun fichier à cette
    /// adresse (404, nom inconnu…).
    fn fetch(
        &self,
        request: &AutoconfigRequest,
    ) -> impl Future<Output = Result<Option<DiscoveredServers>, DiscoveryError>> + Send;
}

/// Résolution DNS SRV.
pub trait SrvResolver: Send + Sync {
    /// Enregistrements de `<service>.<domaine>` ; liste vide si aucun.
    fn lookup(
        &self,
        service: SrvService,
        domain: &Host,
    ) -> impl Future<Output = Result<Vec<SrvRecord>, DiscoveryError>> + Send;
}

/// Sondage de serveurs (connexion TCP et salutation, délai court).
pub trait PortProber: Send + Sync {
    /// Candidats qui répondent, dans l'ordre d'entrée.
    fn probe(
        &self,
        candidates: Vec<ServerCandidate>,
    ) -> impl Future<Output = Vec<ServerCandidate>> + Send;
}

// ---------------------------------------------------------------------------
// Comptes
// ---------------------------------------------------------------------------

/// Erreur du dépôt de comptes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccountStoreError {
    #[error("un compte existe déjà pour {0}")]
    Duplicate(EmailAddress),
    #[error("données de compte corrompues : {0}")]
    Corrupted(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Dépôt des comptes (sans secret).
pub trait AccountRepository: Send + Sync {
    /// Comptes, par ordre de création.
    fn list(&self) -> impl Future<Output = Result<Vec<Account>, AccountStoreError>> + Send;

    fn get(
        &self,
        id: AccountId,
    ) -> impl Future<Output = Result<Option<Account>, AccountStoreError>> + Send;

    fn find_by_address(
        &self,
        address: &EmailAddress,
    ) -> impl Future<Output = Result<Option<Account>, AccountStoreError>> + Send;

    /// Enregistre un compte ; une adresse déjà présente est refusée
    /// ([`AccountStoreError::Duplicate`]).
    fn insert(
        &self,
        draft: &AccountDraft,
    ) -> impl Future<Output = Result<Account, AccountStoreError>> + Send;

    /// Supprime un compte et ses données en base ; `false` s'il n'existait
    /// pas.
    fn delete(&self, id: AccountId)
    -> impl Future<Output = Result<bool, AccountStoreError>> + Send;

    /// Enregistre l'identifiant stable du compte `id` chez son fournisseur
    /// OAuth, s'il n'en a pas encore ; `false` si le compte est absent ou en
    /// a déjà un (gardé tel quel).
    fn record_oauth_subject(
        &self,
        id: AccountId,
        subject: &crate::oauth::OAuthSubject,
    ) -> impl Future<Output = Result<bool, AccountStoreError>> + Send;

    /// Enregistre les serveurs de réception et d'envoi de `account`
    /// ([`Account::with_servers`]) pour le compte de même identifiant ;
    /// `false` s'il est absent ou connecté par OAuth (gardé tel quel).
    fn update_servers(
        &self,
        account: &Account,
    ) -> impl Future<Output = Result<bool, AccountStoreError>> + Send;
}

/// Passage d'un compte à une autre boîte aux lettres
/// ([`Account::mailbox_changed`]).
pub trait MailboxSwitch: Send + Sync {
    /// D'un bloc : enregistre les serveurs de `account`
    /// ([`AccountRepository::update_servers`]), oublie la copie locale de
    /// l'ancienne boîte ([`MailStore::forget_account_mail`]) et les copies
    /// distantes de ses brouillons ([`DraftStore::forget_remote_copies`]).
    /// `false`, sans rien toucher, si le compte est absent ou connecté par
    /// OAuth.
    fn switch_mailbox(
        &self,
        account: &Account,
    ) -> impl Future<Output = Result<bool, AccountStoreError>> + Send;
}

/// Données locales d'un compte hors base (messages bruts, caches).
pub trait AccountDataStore: Send + Sync {
    /// Supprime toutes les données locales du compte ; sans effet s'il n'y
    /// en a pas.
    fn purge(&self, id: AccountId) -> impl Future<Output = Result<(), StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Messages bruts
// ---------------------------------------------------------------------------

/// Identifiant d'un message brut stocké : empreinte SHA-256 de son
/// contenu, en hexadécimal minuscule (64 caractères).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlobId(String);

impl BlobId {
    /// `None` si ce n'est pas exactement 64 chiffres hexadécimaux
    /// minuscules (l'identifiant sert de nom de fichier).
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let valid = raw.len() == 64 && raw.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        valid.then(|| Self(raw.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Stockage des messages bruts, par compte et par empreinte de contenu.
pub trait BlobStore: Send + Sync {
    /// Enregistre un contenu (idempotent : même contenu, même
    /// identifiant) ; écriture atomique.
    fn put(
        &self,
        account: AccountId,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<BlobId, StoreError>> + Send;

    /// Contenu, `None` s'il n'existe pas. Un contenu corrompu (empreinte
    /// différente) est une erreur.
    fn get(
        &self,
        account: AccountId,
        id: &BlobId,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send;

    /// Supprime un contenu ; sans effet s'il n'existe pas.
    fn delete(
        &self,
        account: AccountId,
        id: &BlobId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Stockage de la synchronisation
// ---------------------------------------------------------------------------

/// Où trouver le corps d'un message localement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum StoredBody {
    /// Pas encore téléchargé.
    #[default]
    Missing,
    /// Message brut complet.
    Full(BlobId),
    /// En-têtes et parties téléchargées ; `deferred` : parties à
    /// télécharger à la demande.
    Partial {
        header: BlobId,
        parts: Vec<(PartPath, BlobId)>,
        deferred: Vec<PartPath>,
    },
}

/// Message à enregistrer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    pub meta: MessageMeta,
    pub body: StoredBody,
}

/// Lot de changements d'une boîte, enregistré atomiquement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncBatch {
    /// Supprimer d'abord tous les messages de la boîte.
    pub reset: bool,
    pub removed: Vec<Uid>,
    pub flag_changes: Vec<FlagUpdate>,
    /// Nouveaux messages (remplacent un message de même UID).
    pub new: Vec<StoredMessage>,
    pub state: MailboxSyncState,
}

/// Message connu dont le corps n'est pas encore téléchargé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingBody {
    pub uid: Uid,
    pub size: u32,
    pub structure: Option<MimePart>,
    /// Identifiant Gmail (`X-GM-MSGID`), s'il a été reçu.
    pub gmail_id: Option<crate::gmail::GmailMessageId>,
}

/// Boîte locale d'un compte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMailbox {
    pub id: MailboxId,
    pub mailbox: RemoteMailbox,
}

/// Stockage de la synchronisation (côté écriture).
pub trait MailStore: Send + Sync {
    /// Remplace la liste des boîtes d'un compte : ajoute les nouvelles, met
    /// à jour rôle et attributs, supprime (avec leurs messages) celles qui
    /// ont disparu. Renvoie les boîtes avec leur identifiant local, dans
    /// l'ordre reçu ; un identifiant est stable tant que le nom ne change
    /// pas.
    fn replace_mailboxes(
        &self,
        account: AccountId,
        mailboxes: &[RemoteMailbox],
    ) -> impl Future<Output = Result<Vec<StoredMailbox>, StoreError>> + Send;

    /// Le dossier `from` du compte vient d'être renommé (ou déplacé) en `to`
    /// sur le serveur. En une seule transaction :
    ///
    /// - la boîte locale et ses sous-boîtes (selon le séparateur enregistré
    ///   pour `from`, [`crate::mailbox::MailboxName::relocated`]) prennent
    ///   leur nouveau nom, en gardant identifiant, état de synchronisation
    ///   et messages : la synchronisation suivante vérifie l'UIDVALIDITY au
    ///   lieu de tout télécharger à nouveau ;
    /// - une boîte locale qui portait déjà un des nouveaux noms (périmée :
    ///   le serveur vient de l'attribuer) est supprimée avec ses messages,
    ///   et les opérations en attente qui la visent, en source ou en
    ///   destination, sont abandonnées comme par [`PendingOpStore::revert`] ;
    /// - les opérations en attente du compte qui visent les boîtes
    ///   renommées, en source ou en destination, suivent le nouveau nom
    ///   ([`crate::actions::PendingOp::follow_folder`]).
    ///
    /// Rien n'est touché dans les autres comptes. Renvoie le nombre de
    /// boîtes renommées (0 si `from` est inconnu localement).
    fn rename_mailboxes(
        &self,
        account: AccountId,
        from: &MailboxName,
        to: &MailboxName,
    ) -> impl Future<Output = Result<usize, StoreError>> + Send;

    /// État et messages connus d'une boîte.
    fn local_mailbox(
        &self,
        mailbox: MailboxId,
    ) -> impl Future<Output = Result<LocalMailbox, StoreError>> + Send;

    /// Applique un lot, d'un bloc (tout ou rien).
    fn apply_sync(
        &self,
        mailbox: MailboxId,
        batch: &SyncBatch,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Messages dont le corps reste à télécharger (synchronisation
    /// interrompue), par UID décroissant, au plus `limit`.
    fn missing_bodies(
        &self,
        mailbox: MailboxId,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<PendingBody>, StoreError>> + Send;

    /// Enregistre le corps d'un message déjà connu, avec son texte
    /// cherchable (`None` : texte inchangé) ; sans effet s'il a disparu.
    fn set_body(
        &self,
        mailbox: MailboxId,
        uid: Uid,
        body: &StoredBody,
        text: Option<&str>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Recopie sur le message `uid` de `mailbox`, encore sans corps, le
    /// corps et le texte cherchable d'un autre message que `reuse` accepte
    /// ([`crate::gmail::BodyReuse::accepts`]) : même compte, même
    /// identifiant Gmail, même taille, corps déjà téléchargé, pas une copie
    /// provisoire. Renvoie vrai si un corps a été recopié ; faux (sans
    /// effet) si aucun message ne convient, si le message a disparu ou a
    /// déjà son corps, ou si `mailbox` n'est pas du compte `reuse.account`.
    fn reuse_body(
        &self,
        mailbox: MailboxId,
        uid: Uid,
        reuse: &crate::gmail::BodyReuse,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Oublie la copie locale de la boîte aux lettres du compte, d'un bloc :
    /// dossiers, messages, conversations, opérations et réécritures
    /// d'étiquettes en attente, dossier d'archives choisi. Les étiquettes
    /// (nom, couleur) restent. Pour un compte qui pointe désormais vers une
    /// autre boîte ([`crate::account::Account::mailbox_changed`]) : rien de
    /// l'ancienne ne doit s'appliquer à la nouvelle.
    fn forget_account_mail(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Requêtes d'écran (CQRS léger)
// ---------------------------------------------------------------------------

/// Nœud de l'arborescence des dossiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderNode {
    pub id: MailboxId,
    pub name: MailboxName,
    pub delimiter: Option<char>,
    pub role: MailboxRole,
    pub selectable: bool,
    pub total: u32,
    pub unread: u32,
}

/// Arborescence des dossiers d'un compte.
pub trait FolderTreeQuery: Send + Sync {
    /// Dossiers du compte dans l'ordre d'affichage, en arbre
    /// ([`crate::mailbox::folder_display_order`]).
    fn tree(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<FolderNode>, StoreError>> + Send;
}

/// Identifiant local d'un message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MessageId(i64);

impl MessageId {
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Position dans une liste triée par date décroissante (pagination par
/// curseur : stable même si des messages arrivent entre deux pages).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageCursor {
    pub date: i64,
    pub id: MessageId,
}

/// Ligne de la liste des messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageListItem {
    pub id: MessageId,
    pub uid: Uid,
    pub date: i64,
    pub from: Option<Correspondent>,
    pub subject: String,
    pub flags: Flags,
    pub has_attachments: bool,
    pub size: u32,
}

/// Une page de messages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessagePage {
    pub items: Vec<MessageListItem>,
    /// Curseur de la page suivante ; `None` à la fin.
    pub next: Option<PageCursor>,
}

/// Taille maximale d'une page.
pub const MAX_PAGE_SIZE: u32 = 500;

/// Nombre d'éléments demandés pour une page, borné à [`MAX_PAGE_SIZE`] dès
/// la construction : une demande plus grande est ramenée au plafond. Zéro
/// reste permis (page vide).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PageSize(u32);

impl PageSize {
    /// La plus grande page.
    pub const MAX: Self = Self(MAX_PAGE_SIZE);

    #[must_use]
    pub const fn new(requested: u32) -> Self {
        if requested > MAX_PAGE_SIZE {
            Self::MAX
        } else {
            Self(requested)
        }
    }

    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Liste paginée des messages d'un dossier.
pub trait MessageListQuery: Send + Sync {
    /// Au plus `limit` messages (borné à [`MAX_PAGE_SIZE`]) après
    /// `cursor`, du plus récent au plus ancien.
    fn page(
        &self,
        mailbox: MailboxId,
        cursor: Option<PageCursor>,
        limit: u32,
    ) -> impl Future<Output = Result<MessagePage, StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Conversations (CQRS léger)
// ---------------------------------------------------------------------------

/// Identifiant local d'une conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConversationId(i64);

impl ConversationId {
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Position dans une liste de conversations (date du message le plus
/// récent décroissante, puis identifiant décroissant).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationCursor {
    pub date: i64,
    pub id: ConversationId,
}

/// Nombre maximal d'expéditeurs affichés par conversation.
pub const MAX_LISTED_SENDERS: usize = 3;

/// Vrai si deux correspondants désignent le même expéditeur : même adresse
/// (casse ignorée), ou même nom si l'un n'a pas d'adresse.
#[must_use]
pub fn same_sender(a: &Correspondent, b: &Correspondent) -> bool {
    if a.address.is_empty() || b.address.is_empty() {
        a.address.is_empty() && b.address.is_empty() && a.name == b.name
    } else {
        a.address.eq_ignore_ascii_case(&b.address)
    }
}

/// Ligne de la liste des conversations. Les compteurs et la date portent
/// sur les messages de la conversation présents dans le dossier de la
/// ligne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationListItem {
    pub id: ConversationId,
    pub account: AccountId,
    pub mailbox: MailboxId,
    /// Date du message le plus récent.
    pub date: i64,
    /// Sujet du message le plus récent.
    pub subject: String,
    /// Expéditeurs distincts, du plus récent au plus ancien, au plus
    /// [`MAX_LISTED_SENDERS`].
    pub senders: Vec<Correspondent>,
    pub messages: u32,
    pub unread: u32,
    pub flagged: bool,
    pub has_attachments: bool,
    /// Mots-clés des messages de la conversation dans le dossier (les plus
    /// récents), réunis : étiquettes de la ligne.
    pub keywords: BTreeSet<Keyword>,
}

/// Une page de conversations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationPage {
    pub items: Vec<ConversationListItem>,
    pub next: Option<ConversationCursor>,
}

/// Message d'une conversation (vue empilée).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationMessage {
    pub id: MessageId,
    pub account: AccountId,
    pub mailbox: MailboxId,
    pub uid: Uid,
    pub date: i64,
    pub from: Option<Correspondent>,
    /// Authentification de l'expéditeur, telle qu'enregistrée à la
    /// réception.
    pub sender_auth: SenderAuth,
    pub to: Vec<Correspondent>,
    pub cc: Vec<Correspondent>,
    pub subject: String,
    pub flags: Flags,
    pub has_attachments: bool,
    /// Plus grand identifiant parmi les exemplaires de ce message (même
    /// `Message-ID`, tous dossiers) présents à la lecture : repère de
    /// l'ouverture pour le marquage comme lu.
    pub newest_copy: MessageId,
}

/// Nombre maximal de messages renvoyés pour une conversation.
pub const MAX_CONVERSATION_MESSAGES: usize = 500;

/// Nombre maximal d'exemplaires d'une conversation examinés pour choisir
/// ceux qui s'affichent : les premiers remis par le serveur, pour qu'un
/// afflux de messages ne fasse jamais sortir un original au profit d'un
/// exemplaire forgé arrivé après lui.
pub const MAX_CONVERSATION_COPIES: usize = MAX_CONVERSATION_MESSAGES * 20;

/// Listes de conversations, précalculées (ADR-003).
pub trait ConversationQuery: Send + Sync {
    /// Au plus `limit` conversations (borné à [`MAX_PAGE_SIZE`]) après
    /// `cursor`, de la plus récente à la plus ancienne.
    fn conversations(
        &self,
        scope: ConversationScope,
        cursor: Option<ConversationCursor>,
        limit: u32,
    ) -> impl Future<Output = Result<ConversationPage, StoreError>> + Send;

    /// Messages d'une conversation, tous dossiers confondus, du plus
    /// ancien au plus récent ; un même message présent dans plusieurs
    /// dossiers (même `Message-ID`) n'apparaît qu'une fois, par l'exemplaire
    /// que choisit [`crate::conversation::shown_copies`]. Au plus
    /// [`MAX_CONVERSATION_MESSAGES`] (les plus récents).
    fn conversation_messages(
        &self,
        conversation: ConversationId,
    ) -> impl Future<Output = Result<Vec<ConversationMessage>, StoreError>> + Send;
}

/// Emplacement local d'un message et de son corps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageLocation {
    pub id: MessageId,
    pub account: AccountId,
    pub mailbox: MailboxId,
    pub mailbox_name: MailboxName,
    pub uid: Uid,
    pub from: Option<Correspondent>,
    /// `RFC822.SIZE`, en octets.
    pub size: u32,
    /// Structure annoncée par le serveur (parties différées).
    pub structure: Option<MimePart>,
    pub body: StoredBody,
}

/// Accès à l'emplacement d'un message (lecture du corps).
pub trait MessageLocator: Send + Sync {
    fn locate(
        &self,
        message: MessageId,
    ) -> impl Future<Output = Result<Option<MessageLocation>, StoreError>> + Send;

    /// Message `message_id` (`Message-ID` sans chevrons) du compte
    /// `account`, pour rouvrir un mail désigné durablement (lien d'un
    /// événement vers son mail d'origine) : parmi les exemplaires visibles,
    /// l'original que choisit [`crate::conversation::original_copy`] (le
    /// premier remis par le serveur, pas le plus récent selon son en-tête
    /// `Date`, que choisit l'expéditeur) ; `None` s'il n'y est plus. Le
    /// passage du texte (`snippet`) reste vide.
    fn find_message(
        &self,
        account: AccountId,
        message_id: &str,
    ) -> impl Future<Output = Result<Option<SearchHit>, StoreError>> + Send;
}

/// Téléchargement à la demande d'un corps (parties différées), par la
/// connexion IMAP du compte.
pub trait RemoteBodyFetcher: Send + Sync {
    /// Corps du message `uid` de la boîte `mailbox` ; `None` s'il a
    /// disparu.
    fn fetch(
        &self,
        account: AccountId,
        mailbox: &MailboxName,
        uid: Uid,
        fetch: &BodyFetch,
    ) -> impl Future<Output = Result<Option<FetchedBody>, ConnectionError>> + Send;
}

// ---------------------------------------------------------------------------
// Actions et file d'opérations
// ---------------------------------------------------------------------------

/// Identifiant d'une opération en attente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PendingOpId(i64);

impl PendingOpId {
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// File durable des opérations (`pending_ops`) et application locale de
/// leurs effets. Chaque méthode qui touche la file applique l'effet local
/// correspondant dans la même transaction : la base ne montre jamais une
/// action sans l'opération qui la porte, ni l'inverse.
pub trait PendingOpStore: Send + Sync {
    /// Message visé par une action, avec l'état de sa boîte ; `None` s'il
    /// n'existe pas ou est déjà masqué (action en attente).
    fn action_target(
        &self,
        message: MessageId,
    ) -> impl Future<Output = Result<Option<LocalMessage>, StoreError>> + Send;

    /// Messages visibles d'une conversation, tous dossiers et exemplaires
    /// compris (sans dédoublonnage par `Message-ID`), au plus
    /// [`crate::actions::MAX_ACTION_TARGETS`].
    fn conversation_members(
        &self,
        conversation: ConversationId,
    ) -> impl Future<Output = Result<Vec<Member>, StoreError>> + Send;

    /// Dossiers d'un compte (résolution des actions).
    fn action_folders(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<FolderRef>, StoreError>> + Send;

    /// Applique un lot de changements de la file
    /// ([`crate::actions::plan_queue`]) en une seule transaction : tout ou
    /// rien. Renvoie les identifiants des opérations enfilées, dans l'ordre.
    ///
    /// - [`QueueChange::Push`] enfile l'opération et applique son effet
    ///   local ([`crate::actions::local_effect`]). Un déplacement crée
    ///   aussi une copie provisoire du message dans le dossier de
    ///   destination, que [`PendingOpStore::revert`] et
    ///   [`PendingOpStore::cancel`] retirent ; ces copies sont ignorées par
    ///   la synchronisation et par les actions.
    /// - [`QueueChange::CancelOrPush`] annule l'opération existante comme
    ///   [`PendingOpStore::cancel`] ; si elle est réservée par le rejeu,
    ///   enfile la nouvelle à la place.
    fn record_all(
        &self,
        changes: &[QueueChange],
    ) -> impl Future<Output = Result<Vec<PendingOpId>, StoreError>> + Send;

    /// Opérations en attente d'un compte, dans l'ordre d'enregistrement.
    fn pending(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<(PendingOpId, PendingOp)>, StoreError>> + Send;

    /// Opération rejouée avec succès : retirée de la file (l'état local
    /// reflète déjà l'action). `false` si elle n'existait plus.
    ///
    /// Comme pour [`PendingOpStore::revert`] et [`PendingOpStore::claim`]
    /// (écritures du rejeu, propres à un compte), seule une opération du compte `account` est touchée
    /// (`false` ou `None` sinon).
    fn complete(
        &self,
        account: AccountId,
        id: PendingOpId,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Opération abandonnée par le rejeu (conflit, refus, trop d'essais) :
    /// retirée de la file et effet local inversé
    /// ([`crate::actions::revert_effect`]), qu'elle soit réservée ou non.
    /// `false` si elle n'existait plus.
    fn revert(
        &self,
        account: AccountId,
        id: PendingOpId,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Annulation par l'utilisateur (ou fusion) : comme
    /// [`PendingOpStore::revert`], mais seulement si l'opération n'est pas
    /// réservée par le rejeu (`false` sinon : trop tard). Sans compte :
    /// l'annulation vient de l'interface, qui ne connaît que les
    /// identifiants rendus par l'action.
    fn cancel(&self, id: PendingOpId) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Réserve l'opération pour le rejeu, avant tout envoi au serveur, et
    /// compte un essai : renvoie le nombre d'essais (celui-ci compris),
    /// `None` si l'opération n'existe plus.
    fn claim(
        &self,
        account: AccountId,
        id: PendingOpId,
    ) -> impl Future<Output = Result<Option<u32>, StoreError>> + Send;

    /// Retire les copies provisoires des déplacements déjà rejoués (leur
    /// opération a quitté la file), dans `mailbox` ou dans tout le compte.
    /// À appeler juste après la synchronisation de la destination, qui
    /// apporte le vrai message : ni trou ni doublon visible.
    fn purge_placeholders(
        &self,
        account: AccountId,
        mailbox: Option<MailboxId>,
    ) -> impl Future<Output = Result<usize, StoreError>> + Send;

    /// Réapplique les effets locaux des opérations en attente d'un compte
    /// (après une synchronisation qui a rapporté l'état du serveur).
    fn reapply(&self, account: AccountId) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// [`Self::reapply`] limité aux opérations sur des messages de
    /// `mailbox` (après l'écriture d'un lot de ce dossier).
    fn reapply_mailbox(
        &self,
        account: AccountId,
        mailbox: MailboxId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Dossier de repli de « archiver » (compte sans `\Archive`).
    fn archive_fallback(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Option<MailboxId>, StoreError>> + Send;

    fn set_archive_fallback(
        &self,
        account: AccountId,
        mailbox: Option<MailboxId>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Étiquettes
// ---------------------------------------------------------------------------

/// Identifiant d'une réécriture d'étiquette en attente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LabelRewriteId(i64);

impl LabelRewriteId {
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Étiquettes d'un compte (couleurs locales, masquage), réécritures en
/// attente (renommage, retrait de tous les messages) et mots-clés
/// permanents des dossiers.
pub trait LabelStore: Send + Sync {
    /// Étiquettes enregistrées du compte.
    fn stored_labels(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<StoredLabel>, StoreError>> + Send;

    /// Mots-clés portés par les messages visibles du compte (bornés à
    /// [`crate::labels::MAX_LABELS`] fois deux).
    fn seen_keywords(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<BTreeSet<Keyword>, StoreError>> + Send;

    /// Crée ou remplace l'étiquette enregistrée `label.keyword`.
    fn save_label(
        &self,
        account: AccountId,
        label: &StoredLabel,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Enregistre une réécriture et l'applique tout de suite en local, dans
    /// la même transaction : mots-clés des messages du compte, étiquette
    /// enregistrée (`from` retirée, `to` créée avec la couleur de `from`),
    /// opérations en attente sur `from` ([`LabelRewrite::follow`]).
    fn record_rewrite(
        &self,
        account: AccountId,
        rewrite: &LabelRewrite,
    ) -> impl Future<Output = Result<LabelRewriteId, StoreError>> + Send;

    /// Réécritures en attente du compte, dans l'ordre d'enregistrement.
    fn label_rewrites(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<(LabelRewriteId, LabelRewrite)>, StoreError>> + Send;

    /// Compte un essai de la réécriture avant de la jouer ; renvoie le
    /// nombre d'essais, `None` si elle n'existe pas (ou pas sur ce compte).
    fn claim_rewrite(
        &self,
        account: AccountId,
        id: LabelRewriteId,
    ) -> impl Future<Output = Result<Option<u32>, StoreError>> + Send;

    /// Retire une réécriture terminée (ou abandonnée).
    fn complete_rewrite(
        &self,
        account: AccountId,
        id: LabelRewriteId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Abandonne une réécriture (trop d'essais) : retirée, et tous les
    /// dossiers du compte marqués à relire entièrement (la copie locale,
    /// réécrite d'avance, est corrigée par le serveur), dans la même
    /// transaction. Sans effet pour une réécriture d'un autre compte.
    fn abandon_rewrite(
        &self,
        account: AccountId,
        id: LabelRewriteId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Mots-clés permanents connus des dossiers du compte.
    fn keyword_permissions(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<(MailboxId, KeywordPermission)>, StoreError>> + Send;

    /// Oublie le `HIGHESTMODSEQ` d'un dossier du compte : la prochaine
    /// synchronisation relit tous ses drapeaux (copie locale corrigée après
    /// une réécriture qui n'a pas pu s'y faire). Sans effet pour un dossier
    /// inconnu.
    fn forget_flag_state(
        &self,
        account: AccountId,
        mailbox: &MailboxName,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Note les mots-clés permanents d'un dossier, lus au `SELECT` ; sans
    /// effet pour un dossier inconnu.
    fn set_keyword_permission(
        &self,
        account: AccountId,
        mailbox: &MailboxName,
        permission: &KeywordPermission,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Rédaction : brouillons et file d'envoi
// ---------------------------------------------------------------------------

/// Identifiant local d'un brouillon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DraftId(i64);

impl DraftId {
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Brouillon enregistré.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredDraft {
    pub id: DraftId,
    pub draft: Draft,
    pub sync: DraftSync,
    /// Dernier enregistrement (secondes Unix).
    pub updated_at: i64,
}

/// Brouillons locaux et copies distantes à supprimer.
pub trait DraftStore: Send + Sync {
    /// Enregistre un brouillon (le crée si `id` est absent) et incrémente
    /// sa révision ([`DraftSync::edited`]). Un brouillon inconnu, ou d'un
    /// autre compte, est une erreur.
    fn save_draft(
        &self,
        id: Option<DraftId>,
        draft: &Draft,
        now: i64,
    ) -> impl Future<Output = Result<StoredDraft, StoreError>> + Send;

    fn draft(
        &self,
        id: DraftId,
    ) -> impl Future<Output = Result<Option<StoredDraft>, StoreError>> + Send;

    /// Brouillons d'un compte, du plus récent au plus ancien.
    fn drafts(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<StoredDraft>, StoreError>> + Send;

    /// Copie distante faite : n'écrit que l'état distant de `sync`
    /// (révision copiée, copie, instant), jamais la révision locale. Si
    /// `replaced` est donnée (ancienne copie), elle rejoint les copies à
    /// supprimer dans la même transaction. `false` si le brouillon de
    /// `account` n'existe plus : la nouvelle copie rejoint alors aussi les
    /// copies à supprimer. Les copies à supprimer forment un ensemble.
    fn set_remote(
        &self,
        account: AccountId,
        id: DraftId,
        sync: DraftSync,
        replaced: Option<RemoteCopy>,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Supprime un brouillon ; sa copie distante rejoint les copies à
    /// supprimer, dans la même transaction. Renvoie le brouillon retiré.
    fn delete_draft(
        &self,
        id: DraftId,
    ) -> impl Future<Output = Result<Option<StoredDraft>, StoreError>> + Send;

    /// Copies distantes (dossier « Brouillons ») à supprimer du serveur.
    fn remote_trash(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<RemoteCopy>, StoreError>> + Send;

    /// Copie supprimée du serveur (ou disparue) : oubliée.
    fn forget_remote(
        &self,
        account: AccountId,
        copy: RemoteCopy,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Le compte pointe vers une autre boîte aux lettres : ses copies
    /// distantes (brouillons et copies à supprimer) désignent des messages
    /// de l'ancienne et sont oubliées, d'un bloc. Le contenu des brouillons
    /// reste ; chacun sera copié à nouveau.
    fn forget_remote_copies(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// Pièce jointe relue du stockage, à joindre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedAttachment {
    pub file_name: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// Message à construire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composition {
    pub from: Recipient,
    pub draft: Draft,
    pub attachments: Vec<ComposedAttachment>,
    /// Date, secondes Unix.
    pub date: i64,
    /// `Message-ID`, sans chevrons ([`MessageComposer::new_message_id`]).
    pub message_id: String,
}

/// Message construit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedMessage {
    /// Enveloppe (Cci compris) et message transmis, sans `Bcc`.
    pub outgoing: OutgoingMessage,
    /// Copie locale (brouillon, Envoyés), avec `Bcc`.
    pub local_copy: Vec<u8>,
}

/// Échec de construction d'un message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ComposeBuildError {
    #[error("adresse refusée : {0}")]
    Address(String),
    #[error("construction MIME impossible : {0}")]
    Mime(String),
    #[error("aléa du système indisponible")]
    Random,
}

/// Écriture et lecture MIME pour la rédaction (adaptateur `render`).
pub trait MessageComposer: Send + Sync {
    /// `Message-ID` aléatoire dans le domaine de l'expéditeur.
    fn new_message_id(&self, from: &EmailAddress) -> Result<String, ComposeBuildError>;

    /// Construit le message (HTML réassaini, version texte, pièces
    /// jointes).
    fn compose(&self, composition: &Composition) -> Result<ComposedMessage, ComposeBuildError>;

    /// Relit un message reçu pour y répondre ou le transférer (en-têtes
    /// assainis, `Reply-To`, texte). `None` s'il est illisible.
    fn reply_source(&self, raw: &[u8]) -> Option<ReplySource>;

    /// Pièces jointes d'un message reçu, décodées, pour le transférer :
    /// nom assaini, type, contenu ; corps texte et HTML exclus. Vide s'il
    /// est illisible. Mêmes bornes que l'envoi, vérifiées pendant
    /// l'itération : au-delà de `MAX_ATTACHMENTS` pièces ou de
    /// `MAX_ATTACHMENTS_BYTES` octets décodés, l'analyse s'arrête sur
    /// `TooManyAttachments` ou `AttachmentsTooLarge`.
    fn forwarded_attachments(&self, raw: &[u8]) -> Result<Vec<ComposedAttachment>, ComposeError>;

    /// HTML d'un texte brut (échappé, paragraphes), pour reprendre un
    /// brouillon dans l'éditeur.
    fn text_html(&self, text: &str) -> String;

    /// HTML d'éditeur d'une citation : `attribution` puis `text` dans un
    /// `<blockquote>`, échappés.
    fn quote_html(&self, text: &str, attribution: &str) -> String;
}

/// Nom du fichier iCalendar joint à un message iTIP, celui qu'emploient
/// Google et Outlook.
pub const ITIP_FILE_NAME: &str = "invite.ics";

/// Message iTIP à construire (iMIP, RFC 6047).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItipComposition {
    pub mail: ItipMail,
    /// Fichier iCalendar du message ([`CalendarCodec::encode_itip`]).
    pub icalendar: Vec<u8>,
    /// Date, secondes Unix.
    pub date: i64,
}

/// Construction MIME des messages iTIP (adaptateur `render`).
pub trait ItipComposer: Send + Sync {
    /// Message iMIP lisible par Gmail, Outlook et Apple : `From`
    /// (l'expéditeur), `To` (les destinataires), sujet, date,
    /// `Message-ID` aléatoire ; corps `multipart/mixed` portant un
    /// `multipart/alternative` (le texte lisible en `text/plain`, puis le
    /// fichier iCalendar en `text/calendar; method=<METHOD>`) et le même
    /// fichier joint ([`ITIP_FILE_NAME`], `application/ics`). Enveloppe :
    /// l'expéditeur et les destinataires ; copie locale (Envoyés)
    /// identique au message transmis.
    fn compose_itip(
        &self,
        composition: &ItipComposition,
    ) -> Result<ComposedMessage, ComposeBuildError>;
}

/// Suggestions au plus, quelle que soit la demande.
pub const MAX_CONTACT_SUGGESTIONS: usize = 20;

/// Adresses connues, pour l'autocomplétion des destinataires.
pub trait ContactQuery: Send + Sync {
    /// Correspondants d'un compte dont le nom ou l'adresse contient `text`
    /// (sans distinction de casse ; texte vide : aucun), les plus
    /// fréquents d'abord, une seule fois par adresse ; au plus `limit`
    /// (borné à [`MAX_CONTACT_SUGGESTIONS`]). Sources : expéditeurs des
    /// messages reçus, hors Indésirables et Corbeille (un inconnu ne peut
    /// pas s'inviter dans les suggestions), destinataires (À, Cc) des
    /// messages du dossier Envoyés.
    fn suggest(
        &self,
        account: AccountId,
        text: &str,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Correspondent>, StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Carnet d'adresses (ADR-012)
// ---------------------------------------------------------------------------

/// Erreur du carnet d'adresses.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContactStoreError {
    /// L'adresse (à la casse près) appartient déjà à un autre contact.
    #[error("adresse déjà dans le carnet : {0}")]
    DuplicateAddress(EmailAddress),
    #[error("contact inconnu")]
    NotFound,
    /// Une fiche a changé depuis sa lecture (fusion, import).
    #[error("contact modifié entre-temps")]
    Conflict,
    /// L'écriture porterait le carnet au-delà de
    /// [`crate::contacts::MAX_CONTACTS`] fiches
    /// ([`crate::contacts::fits_in_book`]) : rien n'est écrit.
    #[error("carnet plein")]
    BookFull,
    #[error("données de contact corrompues : {0}")]
    Corrupted(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Écritures du carnet d'adresses (unique, commun à tous les comptes).
///
/// Une adresse n'appartient qu'à un contact du carnet, à la casse près
/// ([`AddressKey`]) : l'écriture qui la donnerait à un second contact est
/// refusée sans effet.
pub trait ContactBook: Send + Sync {
    /// Enregistre une nouvelle fiche ; `BookFull`, sans effet, si le
    /// carnet compte déjà [`crate::contacts::MAX_CONTACTS`] fiches.
    fn create(
        &self,
        draft: &ContactDraft,
    ) -> impl Future<Output = Result<Contact, ContactStoreError>> + Send;

    /// Remplace le contenu de la fiche `id` (adresses et téléphones
    /// compris). `NotFound` si elle n'existe pas.
    fn update(
        &self,
        id: ContactId,
        draft: &ContactDraft,
    ) -> impl Future<Output = Result<Contact, ContactStoreError>> + Send;

    /// Supprime une fiche ; `false` si elle n'existait pas.
    fn delete(&self, id: ContactId)
    -> impl Future<Output = Result<bool, ContactStoreError>> + Send;

    /// Supprime des fiches en une fois (inconnues ignorées) ; renvoie le
    /// nombre de fiches supprimées.
    fn delete_many(
        &self,
        ids: &[ContactId],
    ) -> impl Future<Output = Result<usize, ContactStoreError>> + Send;

    /// Importe en une transaction : enregistre les fiches `create`,
    /// remplace le contenu des contacts `complete` par leur nouveau
    /// contenu, puis crée les listes `lists`, leurs membres créés désignés
    /// par leur rang dans `create` ([`ListImport::resolve`]), et donne à
    /// chaque contact visé par `photos` sa photo (enregistrée au préalable
    /// dans le [`ContactPhotoStore`]). Tout ou rien : une adresse déjà
    /// portée par un autre contact (`DuplicateAddress`), un contact inconnu
    /// (`NotFound`, membre compris), un contact qui a changé depuis sa
    /// lecture ([`ContactCompletion::read`], photo comprise, `Conflict`),
    /// un nom de liste pris entre-temps (`Conflict`), ou des fiches
    /// `create` qui porteraient le carnet au-delà de
    /// [`crate::contacts::MAX_CONTACTS`] (`BookFull`) annule tout
    /// l'import. Une photo destinée à un contact du carnet qui n'est pas
    /// complété, ou à une fiche hors de `create`, est ignorée.
    fn import(
        &self,
        create: &[ContactDraft],
        complete: &[ContactCompletion],
        lists: &[ListImport],
        photos: &[PlacedPhoto],
    ) -> impl Future<Output = Result<ImportOutcome, ContactStoreError>> + Send;

    /// Fusionne en une transaction ([`crate::contact_duplicates`]) : la
    /// fiche `keep` prend le contenu `draft`, elle remplace chaque fiche
    /// `absorbed` dans ses listes de diffusion (à sa place, sauf si `keep`
    /// y figure déjà), puis les fiches `absorbed` sont supprimées. `keep`
    /// et `absorbed` sont les fiches telles que lues pour calculer
    /// `draft`. Tout ou rien : une fiche inconnue (`NotFound`), une fiche
    /// qui a changé depuis (`Conflict`) ou une adresse de `draft` portée
    /// par un contact étranger à la fusion (`DuplicateAddress`) annule
    /// tout.
    fn merge(
        &self,
        keep: &Contact,
        draft: &ContactDraft,
        absorbed: &[Contact],
    ) -> impl Future<Output = Result<Contact, ContactStoreError>> + Send;
}

/// Bilan d'un import écrit dans le carnet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportOutcome {
    /// Fiches créées.
    pub created: usize,
    /// Contacts existants complétés.
    pub completed: usize,
    /// Listes créées.
    pub lists_created: usize,
}

/// Fichier de contacts refusé en entier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ContactCodecError {
    /// Plus de [`crate::contact_import::MAX_IMPORT_FILE_BYTES`] octets.
    #[error("fichier de contacts trop gros")]
    TooLarge,
    /// Plus de [`crate::contact_import::MAX_IMPORT_CARDS`] fiches.
    #[error("trop de fiches dans le fichier")]
    TooManyCards,
    /// Ni vCard, ni LDIF, ni CSV d'un format reconnu.
    #[error("format de fichier de contacts inconnu")]
    UnknownFormat,
    /// Écriture par pages : une fiche ne tient pas dans ce qui a été
    /// repéré ([`ContactEncoder::survey`] ; colonnes CSV), par exemple
    /// modifiée depuis le repérage.
    #[error("fiche différente de celle repérée")]
    NotSurveyed,
}

/// Traduction d'un fichier de contacts (vCard, CSV, LDIF) en fiches à
/// importer, et de fiches à exporter en fichier (adaptateur
/// `contacts-io`). Ne décide rien : les fiches lues sont revalidées,
/// dédoublonnées et normalisées par
/// [`crate::contact_import::plan_import`] ; les fiches écrites sont
/// préparées par [`crate::contact_export::export_card`].
pub trait ContactCodec: Send + Sync {
    /// Fiches du fichier, dans son ordre ; une fiche illisible est rendue
    /// comme telle (sans arrêter la lecture des suivantes).
    fn decode(&self, bytes: &[u8]) -> Result<DecodedContacts, ContactCodecError>;

    /// Fichier des fiches `cards` (préparées par
    /// [`crate::contact_export::export_card`] pour `format`), dans leur
    /// ordre. Refusé au-delà de
    /// [`crate::contact_export::MAX_EXPORT_CONTACTS`] fiches
    /// (`TooManyCards`) ou de
    /// [`crate::contact_export::MAX_EXPORT_FILE_BYTES`] octets (`TooLarge`,
    /// sans produire plus).
    /// Les listes `lists` suivent les fiches, leurs membres désignés par
    /// leur rang dans `cards` ; le format qui ne sait pas les porter (CSV)
    /// les ignore ([`crate::contact_export::exports_lists`]). Fiches et
    /// listes comptent ensemble dans la borne `TooManyCards`.
    fn encode(
        &self,
        cards: &[ExportCard],
        lists: &[ExportList],
        format: ExportFormat,
    ) -> Result<Vec<u8>, ContactCodecError>;

    /// Écriture par pages d'un fichier au format `format`
    /// ([`ContactEncoder`]) : un export n'a jamais toutes ses fiches en
    /// mémoire.
    type Encoder: ContactEncoder + 'static;

    /// Nouvelle écriture par pages au format `format`.
    fn encoder(&self, format: ExportFormat) -> Self::Encoder;
}

/// Écriture d'un fichier de contacts par pages ([`ContactCodec::encoder`]).
///
/// Les fiches sont d'abord toutes repérées ([`Self::survey`] : le CSV y
/// fixe ses colonnes), puis écrites page par page ([`Self::cards`]), dans
/// le même ordre ; les listes suivent ([`Self::lists`]), puis la fin du
/// fichier ([`Self::finish`]). Les octets rendus, mis bout à bout, sont
/// ceux de [`ContactCodec::encode`] pour les mêmes fiches et listes, quel
/// que soit le découpage en pages. Les bornes de `encode` portent sur le
/// fichier entier : au-delà de
/// [`crate::contact_export::MAX_EXPORT_CONTACTS`] fiches et listes
/// (`TooManyCards`) ou de [`crate::contact_export::MAX_EXPORT_FILE_BYTES`]
/// octets (`TooLarge`), l'écriture est refusée ; le fichier est alors à
/// abandonner.
pub trait ContactEncoder: Send {
    /// Repère les fiches `cards` (suivantes) avant toute écriture.
    fn survey(&mut self, cards: &[ExportCard]);

    /// Octets des fiches `cards`, qui suivent celles déjà écrites (avec le
    /// début du fichier pour les premières). Une fiche que le format ne
    /// peut pas écrire telle quelle avec ce qu'il a repéré (une adresse de
    /// plus que les colonnes CSV) est refusée (`NotSurveyed`), jamais
    /// tronquée.
    fn cards(&mut self, cards: &[ExportCard]) -> Result<Vec<u8>, ContactCodecError>;

    /// Octets des listes `lists`, après toutes les fiches : leurs membres
    /// désignent leur rang dans `members` (ce que le format écrit de leurs
    /// fiches) ; le format qui ne sait pas les porter (CSV) les ignore.
    fn lists(
        &mut self,
        lists: &[ExportList],
        members: &[ExportMember],
    ) -> Result<Vec<u8>, ContactCodecError>;

    /// Derniers octets du fichier (son début s'il n'a aucune fiche).
    fn finish(&mut self) -> Result<Vec<u8>, ContactCodecError>;
}

/// Normalisation Unicode d'un texte (formes NFC et NFD), fournie au
/// domaine qui n'embarque pas les tables Unicode.
pub trait TextNormalizer: Send + Sync {
    /// Le texte en forme normalisée NFC (composée).
    fn nfc(&self, text: &str) -> String;
    /// Le texte en forme normalisée NFD (décomposée) : une lettre
    /// accentuée devient la lettre de base suivie de ses accents
    /// combinants.
    fn nfd(&self, text: &str) -> String;
}

/// Fuseaux horaires (ADR-018) : conversion entre heure murale d'un fuseau
/// IANA et instant, d'après une base des fuseaux que le domaine
/// n'embarque pas. Calcul pur, synchrone.
///
/// La règle qui choisit l'instant d'une heure dans un trou ou en double
/// reste dans le domaine ([`crate::calendar::zone::zoned_instant`]).
pub trait TimeZones: Send + Sync {
    /// Ce qu'est l'heure murale `local` dans le fuseau `zone` : unique,
    /// dans un trou ou en double. Fuseau absent de la base : `UnknownZone`.
    fn resolve(&self, zone: &TimeZoneId, local: DateTime)
    -> Result<LocalResolution, TimeZoneError>;

    /// Heure murale de l'instant `instant` dans le fuseau `zone`, avec le
    /// décalage en vigueur. Fuseau absent de la base : `UnknownZone` ;
    /// heure murale hors des années 1 à 9999 : `OutOfRange`.
    fn to_local(&self, zone: &TimeZoneId, instant: Instant) -> Result<LocalTime, TimeZoneError>;
}

/// Calcul des occurrences d'un objet d'agenda sur une période (ADR-018,
/// dérogation à l'ADR-008 : l'expansion des récurrences est confiée à un
/// adaptateur). Calcul pur, synchrone.
pub trait RecurrenceExpander: Send + Sync {
    /// Occurrences de `object` qui recoupent `range`
    /// ([`ExpansionRange::overlaps`]) : celles de la règle, des `RDATE` et
    /// du début, moins les `EXDATE`, chaque occurrence modifiée à la place
    /// de celle qu'elle remplace (à sa nouvelle date). Une date seule et
    /// une heure flottante sont lues dans `floating_zone` ; une heure dans
    /// un trou ou en double suit RFC 5545 (§ 3.3.5). Au plus `limit`
    /// occurrences, dans l'ordre de leur début, troncature signalée
    /// ([`Expansion::bounded`]) ; le calcul s'arrête à la fin de la
    /// période, même pour une série sans fin.
    fn expand(
        &self,
        object: &CalendarObject,
        range: ExpansionRange,
        limit: OccurrenceLimit,
        floating_zone: &TimeZoneId,
    ) -> Result<Expansion, ExpansionError>;
}

/// Lecture et écriture iCalendar (RFC 5545) : import d'un fichier,
/// invitations, CalDAV (ADR-018). Calcul pur, synchrone.
pub trait CalendarCodec: Send + Sync {
    /// Objets d'agenda d'un fichier iCalendar : les VEVENT regroupés par
    /// `UID`, les propriétés inconnues gardées en données opaques ; un
    /// événement que le domaine refuse est écarté et compté. Les tâches
    /// (VTODO) sont lues à part ([`DecodedCalendar::tasks`]) : une par
    /// `UID`, propriétés et sous-composants inconnus gardés en données
    /// opaques, au plus [`crate::calendar::codec::MAX_ICALENDAR_TASKS`] ;
    /// une tâche refusée, en double ou de trop est écartée et comptée. Les
    /// autres composants (journaux) sont ignorés. Fichier de plus de
    /// [`crate::calendar::codec::MAX_ICALENDAR_BYTES`] octets : `TooLarge`,
    /// avant toute analyse ; plus de
    /// [`crate::calendar::codec::MAX_ICALENDAR_EVENTS`] événements :
    /// `TooManyEvents`.
    fn decode(&self, bytes: &[u8]) -> Result<DecodedCalendar, CalendarCodecError>;

    /// Fichier iCalendar (un VCALENDAR) portant `objects`, propriétés
    /// inconnues réécrites ; relu par [`Self::decode`], il rend les mêmes
    /// objets.
    fn encode(&self, objects: &[CalendarObject]) -> Result<Vec<u8>, CalendarCodecError>;

    /// Export d'un agenda entier : un fichier iCalendar (RFC 5545, sans
    /// méthode iTIP) que les autres agendas savent importer, nommé `name`
    /// (`X-WR-CALNAME`), portant `objects` et la description (VTIMEZONE)
    /// de chaque fuseau utilisé ; un événement qui n'a pas d'horodatage
    /// (`DTSTAMP`, obligatoire) reçoit `stamp`. Propriétés inconnues
    /// réécrites, marques propres au poste jamais écrites, lignes pliées à
    /// 75 octets. Relu par [`Self::decode`], il rend les mêmes objets (à
    /// l'horodatage près, gardé parmi les propriétés inconnues). Plus de
    /// [`crate::calendar::codec::MAX_ICALENDAR_EVENTS`] événements :
    /// `TooManyEvents`.
    fn encode_calendar(
        &self,
        name: &CalendarName,
        objects: &[CalendarObject],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError>;

    /// Message iTIP (RFC 5546) : un VCALENDAR de méthode `method`
    /// (`METHOD`) portant `object`, chaque événement horodaté de l'envoi
    /// `stamp` (`DTSTAMP`, à la place de celui qu'il portait) ; relu par
    /// [`Self::decode`], il rend cette méthode et cet objet (l'horodatage
    /// gardé parmi les propriétés inconnues). Les marques propres au poste
    /// (lien vers un mail, invitation reçue) ne sont jamais écrites.
    fn encode_itip(
        &self,
        method: Method,
        object: &CalendarObject,
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError>;

    /// Ressource d'un agenda en ligne (ADR-019) : un VCALENDAR sans
    /// méthode portant `object` (déjà sans marque propre au poste,
    /// [`crate::calendar::remote::server_copy`]), chaque événement
    /// horodaté et daté de modification `stamp` (`DTSTAMP`,
    /// `LAST-MODIFIED`, à la place de ceux qu'il portait), avec la
    /// description de chaque fuseau utilisé. Avec
    /// [`crate::calendar::remote::ScheduleAgent::Client`], l'organisateur
    /// et les participants portent `SCHEDULE-AGENT=CLIENT` : le serveur
    /// n'envoie aucune invitation. Propriétés et paramètres inconnus
    /// réécrits ; relu par [`Self::decode`], il rend le même objet (à
    /// l'horodatage et à ce paramètre près).
    fn encode_resource(
        &self,
        object: &CalendarObject,
        stamp: Instant,
        agent: crate::calendar::remote::ScheduleAgent,
    ) -> Result<Vec<u8>, CalendarCodecError>;

    /// Ressource d'une tâche (agenda en ligne, fichier d'une tâche) : un
    /// VCALENDAR sans méthode portant un VTODO, horodaté et daté de
    /// modification `stamp` (`DTSTAMP`, `LAST-MODIFIED`, à la place de
    /// ceux qu'il portait), avec la description du fuseau de son échéance.
    /// Propriétés et sous-composants inconnus réécrits ; relu par
    /// [`Self::decode`], il rend la même tâche (à l'horodatage près, gardé
    /// parmi les propriétés inconnues).
    fn encode_task(&self, task: &Task, stamp: Instant) -> Result<Vec<u8>, CalendarCodecError>;

    /// Export d'une liste de tâches : un fichier iCalendar (sans méthode)
    /// nommé `name` (`X-WR-CALNAME`), portant un VTODO par tâche de
    /// `tasks` et la description de chaque fuseau utilisé ; une tâche sans
    /// horodatage (`DTSTAMP`, obligatoire) reçoit `stamp`. Relu par
    /// [`Self::decode`], il rend les mêmes tâches (à l'horodatage près).
    /// Plus de [`crate::calendar::codec::MAX_ICALENDAR_TASKS`] tâches :
    /// `TooManyEvents`.
    fn encode_task_list(
        &self,
        name: &TaskListName,
        tasks: &[Task],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError>;
}

/// Écriture d'agenda refusée, sans effet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalendarStoreError {
    #[error("agenda inconnu")]
    UnknownCalendar,
    /// Le propriétaire a déjà un agenda principal.
    #[error("agenda principal déjà présent")]
    DuplicatePrimary,
    /// Un agenda principal ne se supprime pas
    /// ([`StoredCalendar::can_be_deleted`]).
    #[error("agenda principal non supprimable")]
    PrimaryCalendar,
    /// Un objet de même `UID` est déjà dans l'agenda.
    #[error("UID déjà présent dans l'agenda")]
    DuplicateUid,
    /// Aucun objet de ce `UID` dans l'agenda.
    #[error("objet d'agenda inconnu")]
    UnknownObject,
    /// Agenda abonné : ses événements ne viennent que de son flux
    /// ([`CalendarSubscriptionStore`]).
    #[error("agenda en lecture seule")]
    ReadOnlyCalendar,
    /// L'agenda n'est pas un abonnement.
    #[error("agenda non abonné")]
    NotSubscribed,
    /// Un agenda est déjà abonné à cette adresse.
    #[error("déjà abonné à ce lien")]
    AlreadySubscribed,
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Écritures des agendas et de leurs objets (ADR-018). Une série est
/// enregistrée comme règle et exceptions ; ses occurrences sont calculées
/// à la lecture ([`RecurrenceExpander`]). Un objet est désigné par son
/// `UID` dans son agenda. Supprimer un compte supprime ses agendas ;
/// supprimer un agenda abonné supprime son abonnement. Les objets d'un
/// agenda abonné ne s'écrivent que par son rafraîchissement
/// ([`CalendarSubscriptionStore::replace_feed`]) : créer, remplacer,
/// supprimer ou importer un de ses objets est refusé (`ReadOnlyCalendar`).
pub trait CalendarStore: Send + Sync {
    /// Enregistre un agenda, principal de son propriétaire si `primary`
    /// (`DuplicatePrimary` s'il en a déjà un).
    fn create_calendar(
        &self,
        calendar: &Calendar,
        primary: bool,
    ) -> impl Future<Output = Result<StoredCalendar, CalendarStoreError>> + Send;

    fn rename_calendar(
        &self,
        id: CalendarId,
        name: &CalendarName,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send;

    fn set_calendar_color(
        &self,
        id: CalendarId,
        color: LabelColor,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send;

    /// Affiche ou masque l'agenda.
    fn set_calendar_visible(
        &self,
        id: CalendarId,
        visible: bool,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send;

    /// Supprime l'agenda et ses objets ; renvoie le nombre d'objets
    /// supprimés. Agenda principal : `PrimaryCalendar`.
    fn delete_calendar(
        &self,
        id: CalendarId,
    ) -> impl Future<Output = Result<usize, CalendarStoreError>> + Send;

    /// Enregistre un nouvel objet dans l'agenda `calendar`
    /// (`DuplicateUid` si son `UID` y est déjà).
    fn create_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send;

    /// Remplace l'objet de même `UID` de l'agenda `calendar`, série,
    /// occurrences modifiées et propriétés inconnues comprises
    /// (`UnknownObject` s'il n'y est pas).
    fn replace_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send;

    /// Supprime l'objet `uid` de l'agenda `calendar` ; `false` s'il n'y
    /// était pas.
    fn delete_object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> impl Future<Output = Result<bool, CalendarStoreError>> + Send;

    /// Import d'un agenda ([`crate::calendar::import`]) : enregistre dans
    /// l'agenda `calendar` les nouveaux objets `create` et remplace par
    /// chaque objet de `replace` l'objet de même `UID`, d'un seul tenant
    /// (rien n'est écrit en cas de refus). `UnknownCalendar` ;
    /// `DuplicateUid` si un objet de `create` y est déjà (ou y figure deux
    /// fois) ; `UnknownObject` si un objet de `replace` n'y est pas.
    fn import_objects(
        &self,
        calendar: CalendarId,
        create: &[CalendarObject],
        replace: &[CalendarObject],
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send;
}

/// Flux iCalendar récupéré.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedFetch {
    /// Inchangé depuis les validateurs envoyés (`304 Not Modified`).
    NotModified,
    /// Contenu du flux (au plus
    /// [`crate::calendar::subscription::MAX_FEED_BYTES`] octets) et ses
    /// validateurs.
    Fetched {
        body: Vec<u8>,
        validators: FeedValidators,
    },
}

/// Récupération d'un flux refusée. Ne contient jamais l'adresse du flux
/// (elle porte souvent un jeton).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FeedError {
    /// Certificat du serveur refusé (raison brute).
    #[error("certificat refusé : {0}")]
    Certificate(String),
    /// Serveur injoignable (erreur brute, sans l'adresse).
    #[error("serveur injoignable : {0}")]
    Network(String),
    #[error("délai dépassé")]
    Timeout,
    #[error("flux introuvable")]
    NotFound,
    #[error("accès refusé")]
    Unauthorized,
    /// Réponse d'erreur du serveur (code HTTP).
    #[error("réponse du serveur : {0}")]
    Server(u16),
    #[error("flux trop gros")]
    TooLarge,
    /// Redirection hors HTTPS, ou trop de redirections.
    #[error("redirection refusée")]
    Redirect,
}

impl FeedError {
    /// Cause gardée de l'échec.
    #[must_use]
    pub const fn failure(&self) -> FeedFailure {
        match self {
            Self::Certificate(_) => FeedFailure::Certificate,
            Self::Network(_) => FeedFailure::Unreachable,
            Self::Timeout => FeedFailure::Timeout,
            Self::NotFound => FeedFailure::NotFound,
            Self::Unauthorized => FeedFailure::Unauthorized,
            Self::Server(_) => FeedFailure::Server,
            Self::TooLarge => FeedFailure::TooLarge,
            Self::Redirect => FeedFailure::Redirect,
        }
    }
}

/// Récupération conditionnelle d'un flux iCalendar publié par lien, en
/// HTTPS : certificats vérifiés sans exception, ni cookie ni `Referer`,
/// identifiant de logiciel neutre, taille bornée, redirections suivies en
/// HTTPS seulement et limitées ([`FeedUrl::redirect`]).
pub trait CalendarFeedFetcher: Send + Sync {
    /// Flux de `url` ; `NotModified` s'il n'a pas changé depuis
    /// `validators` (`If-None-Match`, `If-Modified-Since`).
    fn fetch(
        &self,
        url: &FeedUrl,
        validators: &FeedValidators,
    ) -> impl Future<Output = Result<FeedFetch, FeedError>> + Send;
}

/// Abonnements aux agendas publiés par lien : un agenda « Sur cet
/// ordinateur », en lecture seule, rempli par son flux. Supprimer l'agenda
/// ([`CalendarStore::delete_calendar`]) supprime l'abonnement.
///
/// L'adresse complète du flux (souvent un jeton d'accès) n'est jamais
/// stockée ici : elle va au trousseau ([`SecretStore`], clé
/// [`SecretKey::for_calendar_feed`] de l'identifiant de son lien,
/// [`FeedLinkId`], jamais repris). Le stockage n'en garde que l'origine
/// (affichage) et une empreinte, qui suffit à reconnaître une adresse
/// déjà abonnée. Il retient aussi les liens des abonnements supprimés qui
/// restent à effacer du trousseau, quel que soit le chemin de la
/// suppression.
///
/// [`FeedLinkId`]: crate::calendar::subscription::FeedLinkId
pub trait CalendarSubscriptionStore: Send + Sync {
    /// Enregistre l'agenda `calendar` (pas principal) abonné à `url`,
    /// jamais rafraîchi, d'un seul tenant ; rend l'agenda et l'identifiant
    /// de son lien, que n'a jamais porté aucun autre abonnement.
    /// `AlreadySubscribed` si un agenda l'est déjà à cette adresse ; rien
    /// n'est écrit.
    fn create_subscription(
        &self,
        calendar: &Calendar,
        url: &FeedUrl,
    ) -> impl Future<
        Output = Result<
            (StoredCalendar, crate::calendar::subscription::FeedLinkId),
            CalendarStoreError,
        >,
    > + Send;

    /// Un agenda est abonné à l'adresse `url`.
    fn is_subscribed_to(
        &self,
        url: &FeedUrl,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Abonnements, par agenda.
    fn subscriptions(&self) -> impl Future<Output = Result<Vec<Subscription>, StoreError>> + Send;

    /// Liens des abonnements supprimés pas encore effacés du trousseau, par
    /// identifiant ; jamais celui d'un abonnement existant.
    fn forgotten_feed_links(
        &self,
    ) -> impl Future<Output = Result<Vec<crate::calendar::subscription::FeedLinkId>, StoreError>> + Send;

    /// Le lien `link` d'un abonnement supprimé a été effacé du trousseau ;
    /// sans effet s'il n'était pas en attente.
    fn feed_link_forgotten(
        &self,
        link: crate::calendar::subscription::FeedLinkId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Rafraîchissement réussi à l'instant `at`, d'un seul tenant : le
    /// contenu de l'agenda devient `objects` (un par `UID` ; ceux qui n'y
    /// sont plus sont supprimés), les validateurs `validators`, dernier
    /// essai et dernier succès `at`, échec effacé. `NotSubscribed` pour un
    /// agenda qui n'est pas abonné ; rien n'est écrit.
    fn replace_feed(
        &self,
        calendar: CalendarId,
        objects: &[CalendarObject],
        validators: &FeedValidators,
        at: Instant,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send;

    /// Flux inchangé à l'instant `at` : dernier essai et dernier succès
    /// `at`, échec effacé, contenu gardé.
    fn record_feed_unchanged(
        &self,
        calendar: CalendarId,
        at: Instant,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send;

    /// Échec `failure` à l'instant `at` : dernier essai `at`, cause
    /// gardée ; le contenu (dernière version reçue) et les validateurs
    /// restent.
    fn record_feed_failure(
        &self,
        calendar: CalendarId,
        failure: FeedFailure,
        at: Instant,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send;
}

/// Ligne de la liste des agendas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarSummary {
    pub stored: StoredCalendar,
    /// Nombre d'objets (événements et séries) de l'agenda.
    pub objects: usize,
}

/// Objet d'agenda lu, avec son agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarEntry {
    pub calendar: CalendarId,
    pub object: CalendarObject,
}

/// Lectures d'écran de l'agenda (ADR-018, CQRS léger). Un agenda ou un
/// objet illisible (base modifiée à la main) est écarté.
pub trait CalendarQuery: Send + Sync {
    /// Agendas : cet ordinateur d'abord, puis les comptes par identifiant ;
    /// pour chacun, le principal d'abord, puis par ordre de création.
    fn calendars(&self) -> impl Future<Output = Result<Vec<CalendarSummary>, StoreError>> + Send;

    /// Objets des agendas affichés dont la plage possible
    /// ([`CalendarObject::span`]) recoupe `range` : événements de la
    /// période et séries qui peuvent y avoir une occurrence, dans un ordre
    /// quelconque. Les occurrences sont calculées ensuite
    /// ([`RecurrenceExpander`]) ; un objet rendu peut n'en avoir aucune.
    fn objects_in(
        &self,
        range: ExpansionRange,
    ) -> impl Future<Output = Result<Vec<CalendarEntry>, StoreError>> + Send;

    /// Objets de l'agenda `calendar`, affiché ou masqué, au plus
    /// `limit`, dans un ordre quelconque (de quoi l'exporter) ;
    /// liste vide pour un agenda inconnu.
    fn calendar_objects(
        &self,
        calendar: CalendarId,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<CalendarObject>, StoreError>> + Send;

    /// Objet `uid` de l'agenda `calendar`, s'il y est.
    fn object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> impl Future<Output = Result<Option<CalendarObject>, StoreError>> + Send;

    /// Objets dont l'`UID` est l'un de `uids`, dans tous les agendas,
    /// affichés ou masqués, dans un ordre quelconque : ceux qu'un import
    /// compare au fichier ([`crate::calendar::import`]).
    fn entries_with_uids(
        &self,
        uids: &[String],
    ) -> impl Future<Output = Result<Vec<CalendarEntry>, StoreError>> + Send;

    /// Objet `uid` dans les agendas du compte `account`, affichés ou
    /// masqués (l'événement d'une invitation reçue par ce compte) : celui
    /// de l'agenda principal d'abord, sinon du premier agenda créé ;
    /// `None` s'il n'y est pas.
    fn account_object(
        &self,
        account: AccountId,
        uid: &str,
    ) -> impl Future<Output = Result<Option<CalendarEntry>, StoreError>> + Send;
}

/// Index plein texte des événements de l'agenda (ADR-003, ADR-018), tenu
/// à jour dans la transaction de chaque écriture de [`CalendarStore`].
pub trait CalendarSearchIndex: Send + Sync {
    /// Objets des agendas affichés dont un même événement (principal ou
    /// occurrence modifiée) contient tous les termes de `query` dans son
    /// titre, son lieu ou sa description : accents et casse indifférents,
    /// un mot cherché en préfixe (à partir de deux lettres), une phrase
    /// comme une suite de mots. Les termes ne sont jamais interprétés
    /// comme une syntaxe du moteur ; une requête vide ne trouve rien.
    ///
    /// Au plus `limit` objets (et au plus
    /// [`crate::calendar::search::MAX_EVENT_SEARCH_MATCHES`]), choisis
    /// d'après leur plage ([`CalendarObject::span`]) : ceux dont la plage
    /// n'est pas finie à l'instant `now` d'abord, par début de plage
    /// (ramené à `now`), puis les autres, par fin de plage décroissante.
    fn search_events(
        &self,
        query: &EventQuery,
        now: Instant,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<CalendarEntry>, StoreError>> + Send;
}

/// État des rappels de l'agenda (ADR-018) : rappels dus pas encore
/// acquittés, un par occurrence (présentés, ou reportés), et instant du
/// dernier passage du planificateur, d'où repartir pour retrouver au
/// lancement les rappels manqués. Supprimer un agenda supprime ses
/// rappels.
pub trait ReminderStore: Send + Sync {
    /// Instant du dernier passage ; `None` avant le premier.
    fn reminder_watermark(
        &self,
    ) -> impl Future<Output = Result<Option<Instant>, StoreError>> + Send;

    /// Enregistre les rappels `due` et fixe le dernier passage à `until`,
    /// d'un seul tenant. Le rappel d'une occurrence déjà enregistrée la
    /// remplace s'il est plus tardif (et lève son report) ; sinon il est
    /// ignoré. Renvoie les rappels enregistrés, à signaler.
    fn record_due_reminders(
        &self,
        due: &[DueReminder],
        until: Instant,
    ) -> impl Future<Output = Result<Vec<DueReminder>, StoreError>> + Send;

    /// Rappels enregistrés, dans un ordre quelconque.
    fn pending_reminders(
        &self,
    ) -> impl Future<Output = Result<Vec<PendingReminder>, StoreError>> + Send;

    /// Reporte le rappel de l'occurrence `key` jusqu'à `until` ; `false`
    /// s'il n'est pas enregistré.
    fn snooze_reminder(
        &self,
        key: &ReminderKey,
        until: Instant,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Acquitte (retire) le rappel de l'occurrence `key` ; `false` s'il
    /// n'est pas enregistré.
    fn dismiss_reminder(
        &self,
        key: &ReminderKey,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Retire les rappels dus avant `before`, reportés ou non ; renvoie
    /// leur nombre.
    fn forget_reminders_before(
        &self,
        before: Instant,
    ) -> impl Future<Output = Result<usize, StoreError>> + Send;
}

/// Position dans la liste des contacts, triée par [`ContactDraft::sort_key`]
/// puis par identifiant (pagination par curseur).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactCursor {
    pub sort_key: String,
    pub id: ContactId,
}

/// Longueur maximale d'une clé de tri reçue dans un curseur, en
/// caractères : celle d'un prénom et d'un nom de longueur maximale, que
/// le passage en minuscules peut allonger.
pub const MAX_CONTACT_SORT_KEY_CHARS: usize = 4 * MAX_CONTACT_NAME_CHARS + 1;

impl ContactCursor {
    /// Curseur reçu de l'interface : identifiant valide, clé de tri
    /// bornée à [`MAX_CONTACT_SORT_KEY_CHARS`] ; sinon `None`.
    #[must_use]
    pub fn parse(sort_key: String, id: i64) -> Option<Self> {
        let id = ContactId::new(id)?;
        (sort_key.chars().count() <= MAX_CONTACT_SORT_KEY_CHARS).then_some(Self { sort_key, id })
    }

    /// Position du contact dans la liste.
    #[must_use]
    pub fn of(contact: &Contact) -> Self {
        Self {
            sort_key: contact.draft().sort_key(),
            id: contact.id(),
        }
    }
}

/// Ligne de la liste des contacts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactListItem {
    pub id: ContactId,
    /// Nom à afficher ([`ContactDraft::display_name`]).
    pub name: String,
    /// Adresse préférée.
    pub address: EmailAddress,
    pub organization: Option<String>,
    pub favorite: bool,
}

impl From<&Contact> for ContactListItem {
    fn from(contact: &Contact) -> Self {
        let draft = contact.draft();
        Self {
            id: contact.id(),
            name: draft.display_name(),
            address: draft.preferred_email().address().clone(),
            organization: draft.organization().map(str::to_owned),
            favorite: draft.favorite(),
        }
    }
}

/// Une page de contacts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactPage {
    pub items: Vec<ContactListItem>,
    /// Curseur de la page suivante ; `None` à la fin.
    pub next: Option<ContactCursor>,
}

/// Adresses cherchées au plus par [`ContactDirectory::by_addresses`], et
/// fiches lues au plus par [`ContactDirectory::get_many`].
pub const MAX_CONTACT_LOOKUP: usize = 500;

/// Lectures d'écran du carnet d'adresses.
pub trait ContactDirectory: Send + Sync {
    /// Au plus `limit` contacts ([`PageSize`], donc au plus
    /// [`MAX_PAGE_SIZE`]) qui passent `filter` ([`ContactFilter::matches`]),
    /// après `cursor`, dans l'ordre de [`ContactCursor`].
    fn page(
        &self,
        filter: &ContactFilter,
        cursor: Option<ContactCursor>,
        limit: PageSize,
    ) -> impl Future<Output = Result<ContactPage, StoreError>> + Send;

    /// Fiche complète.
    fn get(
        &self,
        id: ContactId,
    ) -> impl Future<Output = Result<Option<Contact>, StoreError>> + Send;

    /// Fiches complètes des contacts `ids`, en une seule lecture : chacune
    /// une fois, dans l'ordre de leur première apparition dans `ids`,
    /// inconnues omises ([`crate::contacts::lookup_ids`] : seuls les
    /// [`MAX_CONTACT_LOOKUP`] premiers identifiants distincts sont lus, le
    /// reste est ignoré ; à l'appelant de découper une demande plus
    /// longue). Comme [`Self::get`], une fiche demandée invalide fait
    /// échouer la lecture : elle n'est jamais omise en silence.
    fn get_many(
        &self,
        ids: &[ContactId],
    ) -> impl Future<Output = Result<Vec<Contact>, StoreError>> + Send;

    /// Contacts qui portent l'une des adresses (les
    /// [`MAX_CONTACT_LOOKUP`] premières), chacun une fois, dans l'ordre de
    /// la liste.
    fn by_addresses(
        &self,
        keys: &[AddressKey],
    ) -> impl Future<Output = Result<Vec<Contact>, StoreError>> + Send;

    /// Fiches complètes de `selection` (inconnues omises), dans l'ordre
    /// de [`ContactCursor`], au plus `limit` (export).
    fn contacts(
        &self,
        selection: &ContactSelection,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Contact>, StoreError>> + Send;

    /// Identifiants de `selection` (inconnus omis), dans l'ordre de
    /// [`ContactCursor`], au plus `limit`, fiches invalides comprises :
    /// les fiches complètes d'une page d'export sont ensuite lues par
    /// [`Self::contacts`], qui écarte celles-ci (export par pages).
    fn contact_ids(
        &self,
        selection: &ContactSelection,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<ContactId>, StoreError>> + Send;

    /// Photos portées par au moins un contact du carnet (ménage du
    /// [`ContactPhotoStore`]).
    fn photo_ids(&self) -> impl Future<Output = Result<BTreeSet<BlobId>, StoreError>> + Send;

    /// Nombre de fiches du carnet, illisibles comprises : celui que
    /// [`crate::contacts::MAX_CONTACTS`] borne.
    fn count(&self) -> impl Future<Output = Result<usize, StoreError>> + Send;
}

/// Échec du réencodage d'une photo de contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PhotoCodecError {
    /// Refusée par une règle du domaine (dimensions).
    #[error(transparent)]
    Refused(#[from] PhotoRefusal),
    /// Contenu illisible pour le décodeur de son format (tronqué, piégé).
    #[error("photo illisible")]
    Undecodable,
}

/// Réencodage des photos de contact (adaptateur `contacts-io`), selon les
/// règles de [`crate::contact_photo`].
pub trait PhotoCodec: Send + Sync {
    /// Dimensions annoncées par l'en-tête de la photo `bytes` au format
    /// `format`, lu par le seul décodeur de ce format, sans décoder ses
    /// pixels ; refusées par [`crate::contact_photo::check_dimensions`]
    /// au-delà des bornes. Sert au budget de décodage d'un import
    /// ([`crate::contact_photo::DecodeBudget`]).
    fn dimensions(&self, bytes: &[u8], format: PhotoFormat) -> Result<(u32, u32), PhotoCodecError>;

    /// Photo `bytes`, déjà acceptée par
    /// [`crate::contact_photo::check_embedded`] au format `format`,
    /// décodée par le seul décodeur de ce format, dimensions contrôlées par
    /// [`crate::contact_photo::check_dimensions`] avant le décodage des
    /// pixels, réduite à [`crate::contact_photo::thumbnail_size`] et
    /// réencodée en JPEG ([`crate::contact_photo::PHOTO_JPEG_QUALITY`],
    /// transparence sur [`crate::contact_photo::PHOTO_BACKGROUND`]), sans
    /// aucune métadonnée. Calcul lourd : à appeler hors des fils
    /// asynchrones.
    fn thumbnail(&self, bytes: &[u8], format: PhotoFormat) -> Result<Vec<u8>, PhotoCodecError>;
}

/// Magasin des photos de contact réencodées (adaptateur `blobs`), commun à
/// tous les comptes comme le carnet, adressé par l'empreinte SHA-256 du
/// contenu.
pub trait ContactPhotoStore: Send + Sync {
    /// Enregistre une photo (idempotent : même contenu, même identifiant) ;
    /// écriture atomique. Refusée au-delà de
    /// [`crate::contact_photo::MAX_PHOTO_BYTES`] octets.
    fn put(&self, bytes: Vec<u8>) -> impl Future<Output = Result<BlobId, StoreError>> + Send;

    /// Photo `id` ; `None` si elle est absente. Un contenu dont
    /// l'empreinte n'est pas `id` est une erreur.
    fn get(&self, id: &BlobId) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send;

    /// Supprime les photos absentes de `keep` enregistrées depuis au moins
    /// `min_age` (âge inconnu : gardée) ; renvoie leur nombre.
    fn retain(
        &self,
        keep: &BTreeSet<BlobId>,
        min_age: Duration,
    ) -> impl Future<Output = Result<usize, StoreError>> + Send;
}

/// Groupes de doublons passés par l'utilisateur
/// ([`crate::contact_duplicates::Dismissal`]), retenus pour ne plus les
/// proposer.
///
/// Une paire est oubliée dès que l'une de ses deux fiches est modifiée
/// (fusion et import compris) ou supprimée : le groupe peut alors être
/// proposé de nouveau. Au plus
/// [`MAX_DISMISSED_PAIRS`](crate::contact_duplicates::MAX_DISMISSED_PAIRS)
/// paires sont retenues : au-delà, les paires des plus anciens appels à
/// [`Self::dismiss`] sont oubliées, chaque appel (un groupe passé) en
/// entier, pour qu'un groupe ne revienne jamais en partie.
pub trait DuplicateDismissals: Send + Sync {
    /// Retient les paires `pairs`, ensemble (un groupe passé). Une paire
    /// déjà retenue redevient la plus récente, dans ce groupe ; une paire
    /// dont une fiche n'est pas (ou plus) dans le carnet est ignorée.
    fn dismiss(
        &self,
        pairs: &[DismissedPair],
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Paires retenues, dans n'importe quel ordre.
    fn dismissed(&self) -> impl Future<Output = Result<Vec<DismissedPair>, StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Listes de diffusion (ADR-012)
// ---------------------------------------------------------------------------

/// Erreur des listes de diffusion.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContactListStoreError {
    /// Une autre liste porte déjà ce nom, à la casse près (nom refusé
    /// cité tel que saisi).
    #[error("liste déjà dans le carnet : {0}")]
    DuplicateName(String),
    /// Un membre n'est pas (ou plus) dans le carnet.
    #[error("contact inconnu : {0}")]
    UnknownContact(ContactId),
    #[error("liste inconnue")]
    NotFound,
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Écritures des listes de diffusion du carnet.
///
/// Un nom n'appartient qu'à une liste, à la casse près
/// ([`ContactListDraft::name_key`]) ; les membres sont des contacts du
/// carnet. Une écriture refusée est sans effet. Supprimer un contact le
/// retire de toutes les listes ; supprimer une liste ne supprime aucun
/// contact.
pub trait ContactListBook: Send + Sync {
    /// Enregistre une nouvelle liste.
    fn create_list(
        &self,
        draft: &ContactListDraft,
    ) -> impl Future<Output = Result<ContactList, ContactListStoreError>> + Send;

    /// Remplace le contenu de la liste `id` (membres compris). `NotFound`
    /// si elle n'existe pas.
    fn update_list(
        &self,
        id: ContactListId,
        draft: &ContactListDraft,
    ) -> impl Future<Output = Result<ContactList, ContactListStoreError>> + Send;

    /// Supprime des listes en une fois (inconnues ignorées) ; renvoie le
    /// nombre de listes supprimées.
    fn delete_lists(
        &self,
        ids: &[ContactListId],
    ) -> impl Future<Output = Result<usize, ContactListStoreError>> + Send;
}

/// Position dans la liste des listes, triée par
/// [`ContactListDraft::name_key`] puis par identifiant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactListCursor {
    pub sort_key: String,
    pub id: ContactListId,
}

/// Longueur maximale d'une clé de tri de liste reçue dans un curseur, en
/// caractères (le passage en minuscules peut allonger le nom).
pub const MAX_CONTACT_LIST_SORT_KEY_CHARS: usize = 3 * MAX_CONTACT_NAME_CHARS;

impl ContactListCursor {
    /// Curseur reçu de l'interface : identifiant valide, clé de tri
    /// bornée à [`MAX_CONTACT_LIST_SORT_KEY_CHARS`] ; sinon `None`.
    #[must_use]
    pub fn parse(sort_key: String, id: i64) -> Option<Self> {
        let id = ContactListId::new(id)?;
        (sort_key.chars().count() <= MAX_CONTACT_LIST_SORT_KEY_CHARS)
            .then_some(Self { sort_key, id })
    }

    /// Position de la liste.
    #[must_use]
    pub fn of(list: &ContactList) -> Self {
        Self {
            sort_key: list.draft().name_key(),
            id: list.id(),
        }
    }
}

/// Ligne de la liste des listes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactListSummary {
    pub id: ContactListId,
    pub name: String,
    /// Nombre de membres.
    pub members: usize,
    pub bcc: bool,
}

impl From<&ContactList> for ContactListSummary {
    fn from(list: &ContactList) -> Self {
        let draft = list.draft();
        Self {
            id: list.id(),
            name: draft.name().to_owned(),
            members: draft.members().len(),
            bcc: draft.bcc(),
        }
    }
}

/// Une page de listes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactListPage {
    pub items: Vec<ContactListSummary>,
    /// Curseur de la page suivante ; `None` à la fin.
    pub next: Option<ContactListCursor>,
}

/// Lectures d'écran des listes de diffusion.
pub trait ContactListDirectory: Send + Sync {
    /// Au plus `limit` listes ([`PageSize`], donc au plus
    /// [`MAX_PAGE_SIZE`]) qui passent `filter`, après `cursor`, dans l'ordre
    /// de [`ContactListCursor`].
    fn list_page(
        &self,
        filter: &ContactListFilter,
        cursor: Option<ContactListCursor>,
        limit: PageSize,
    ) -> impl Future<Output = Result<ContactListPage, StoreError>> + Send;

    /// Listes proposées à la saisie d'un destinataire : au plus `limit`
    /// listes lisibles ([`PageSize`], donc au plus [`MAX_PAGE_SIZE`]) qui
    /// passent `filter` et ont au moins un membre, dans l'ordre de
    /// [`ContactListCursor`] ; une liste vide ou écartée (corrompue)
    /// n'entame pas la limite.
    fn suggested_lists(
        &self,
        filter: &ContactListFilter,
        limit: PageSize,
    ) -> impl Future<Output = Result<Vec<ContactListSummary>, StoreError>> + Send;

    /// Liste complète (membres dans leur ordre).
    fn get_list(
        &self,
        id: ContactListId,
    ) -> impl Future<Output = Result<Option<ContactList>, StoreError>> + Send;

    /// Listes lisibles dont la clé de nom ([`ContactListDraft::name_key`])
    /// est l'une de `keys` (au plus [`MAX_CONTACT_LOOKUP`] clés ; au-delà,
    /// les suivantes sont ignorées).
    fn lists_named(
        &self,
        keys: &[String],
    ) -> impl Future<Output = Result<Vec<ContactList>, StoreError>> + Send;

    /// Au plus `limit` listes lisibles, complètes, dans l'ordre de
    /// [`ContactListCursor`] (export du carnet).
    fn all_lists(
        &self,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<ContactList>, StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Recherche plein texte
// ---------------------------------------------------------------------------

/// Où chercher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    /// Tous les comptes. Un message du dossier `\All` (Gmail : « Tous les
    /// messages ») n'est listé que s'il n'a pas de copie (même
    /// `Message-ID`) dans un autre dossier du compte.
    All,
    /// Un compte (même règle pour `\All`).
    Account(AccountId),
    /// Un dossier.
    Mailbox(MailboxId),
}

/// Nombre maximal de résultats d'une recherche, toutes pages comprises.
pub const MAX_SEARCH_RESULTS: u32 = 1000;
/// Longueur maximale d'un extrait, en caractères.
pub const MAX_SNIPPET_CHARS: usize = 200;
/// Longueur maximale du texte indexé d'un message, en caractères (au-delà,
/// le texte est tronqué).
pub const MAX_INDEXED_TEXT_CHARS: usize = 100_000;

/// Recherche demandée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    pub query: Query,
    pub scope: SearchScope,
    /// Décalage du fuseau de l'utilisateur, pour `before:` et `after:`.
    pub utc_offset_seconds: i32,
    /// Résultats à sauter (pages précédentes).
    pub offset: u32,
    /// Au plus [`MAX_PAGE_SIZE`].
    pub limit: u32,
}

/// Message trouvé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub id: MessageId,
    pub account: AccountId,
    pub mailbox: MailboxId,
    pub conversation: Option<ConversationId>,
    pub uid: Uid,
    pub date: i64,
    pub from: Option<Correspondent>,
    pub subject: String,
    /// Passage du texte du message (au plus [`MAX_SNIPPET_CHARS`]
    /// caractères), vide si le texte n'est pas encore connu.
    pub snippet: String,
    pub flags: Flags,
    pub has_attachments: bool,
}

/// Une page de résultats.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchPage {
    pub items: Vec<SearchHit>,
    /// Décalage de la page suivante ; `None` à la fin (ou au-delà de
    /// [`MAX_SEARCH_RESULTS`]).
    pub next: Option<u32>,
}

/// Paramètres de l'application.
pub trait SettingsStore: Send + Sync {
    /// Paramètres enregistrés ; une valeur absente, illisible ou hors
    /// bornes reprend sa valeur par défaut.
    fn settings(&self) -> impl Future<Output = Result<Settings, StoreError>> + Send;

    /// Enregistre des paramètres ; refusés s'ils sont hors bornes
    /// ([`Settings::validate`]).
    fn save_settings(
        &self,
        settings: &Settings,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// Texte cherchable d'un corps téléchargé (adaptateur `render`). Appelé
/// de façon synchrone par les cas d'usage, au moment d'enregistrer le
/// corps ; le texte part avec lui dans [`MailStore::set_body`].
pub trait SearchTextExtractor: fmt::Debug + Send + Sync {
    /// Texte lisible du message (sa partie texte, sinon son HTML réduit
    /// au texte, sans scripts ni styles ; pièces jointes exclues), au plus
    /// [`MAX_INDEXED_TEXT_CHARS`] caractères ; vide s'il est illisible.
    fn searchable_text(&self, body: &FetchedBody, structure: Option<&MimePart>) -> String;
}

/// Partie iCalendar d'un corps téléchargé (adaptateur `render`) : une
/// invitation reçue par mail (iMIP, RFC 6047). Appelé de façon synchrone
/// par les cas d'usage, hors du runtime async et en temps borné.
pub trait CalendarPartExtractor: fmt::Debug + Send + Sync {
    /// Contenu décodé de la première partie `text/calendar` (ou
    /// `application/ics`) du message, qu'elle soit une alternative du
    /// corps ou une pièce jointe ; `None` s'il n'y en a pas, si elle n'est
    /// pas téléchargée ou si elle dépasse
    /// [`crate::calendar::itip::MAX_INVITATION_BYTES`] octets.
    fn calendar_part(&self, body: &FetchedBody, structure: Option<&MimePart>) -> Option<Vec<u8>>;
}

/// Invitation reçue, avec le message qui la porte : de quoi la vérifier
/// (expéditeur, authentification) et la relier à l'agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageInvitation {
    pub message: MessageId,
    pub account: AccountId,
    /// Rôle de la boîte où se trouve le message (une invitation rangée
    /// dans les indésirables n'entre pas d'elle-même dans l'agenda).
    pub mailbox_role: MailboxRole,
    /// Expéditeurs (`From`) du message.
    pub from: Vec<Correspondent>,
    pub sender_auth: SenderAuth,
    /// `Message-ID` du message, sans chevrons, s'il en a un.
    pub message_id: Option<String>,
    pub invitation: RawInvitation,
}

/// Lien entre un message reçu et l'invitation qu'il porte (son texte
/// iCalendar d'origine, sa méthode et son `UID`), enregistré à la
/// synchronisation du corps ; supprimé avec le message. Une invitation
/// est « appliquée » une fois son effet sur l'agenda décidé.
pub trait InvitationStore: Send + Sync {
    /// Lie au message `uid` de `mailbox` l'invitation `invitation` (en
    /// remplaçant celle qu'il portait, à appliquer de nouveau si elle en
    /// diffère : méthode, `UID` ou texte) ; `false` si le message est
    /// inconnu.
    fn record_invitation(
        &self,
        mailbox: MailboxId,
        uid: Uid,
        invitation: &RawInvitation,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Invitation du message `message`, s'il en porte une.
    fn message_invitation(
        &self,
        message: MessageId,
    ) -> impl Future<Output = Result<Option<MessageInvitation>, StoreError>> + Send;

    /// Invitations du compte `account` pas encore appliquées, au plus
    /// `limit`, dans l'ordre de leur enregistrement.
    fn unapplied_invitations(
        &self,
        account: AccountId,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<MessageInvitation>, StoreError>> + Send;

    /// Invitations du compte `account` pour l'événement `uid` (versions
    /// successives, annulation, copies d'un même mail), au plus `limit`,
    /// du dernier message reçu au premier.
    fn uid_invitations(
        &self,
        account: AccountId,
        uid: &str,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<MessageInvitation>, StoreError>> + Send;

    /// Marque l'invitation du message `message` comme appliquée (sans
    /// effet si elle n'existe pas).
    fn mark_invitation_applied(
        &self,
        message: MessageId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// Suite donnée par l'organisateur à une proposition d'horaire reçue
/// (iTIP `COUNTER`), gardée avec le message qui la porte et supprimée
/// avec lui.
pub trait CounterDecisionStore: Send + Sync {
    /// Suite donnée à la proposition du message `message`, s'il y en a
    /// une.
    fn counter_decision(
        &self,
        message: MessageId,
    ) -> impl Future<Output = Result<Option<CounterDecision>, StoreError>> + Send;

    /// Garde la suite `decision` de la proposition du message `message`
    /// (en remplaçant la précédente) ; `false` si le message est inconnu.
    fn record_counter_decision(
        &self,
        message: MessageId,
        decision: CounterDecision,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;
}

/// Réponse de l'utilisateur à une invitation reçue (Accepter, Peut-être,
/// Refuser) et commentaire envoyé avec elle, gardés avec le message qui
/// porte l'invitation et supprimés avec lui : une invitation refusée
/// quitte l'agenda, sa réponse reste montrée sur la carte du message.
pub trait InvitationResponseStore: Send + Sync {
    /// Réponse donnée à l'invitation du message `message`, s'il y en a
    /// une.
    fn invitation_response(
        &self,
        message: MessageId,
    ) -> impl Future<Output = Result<Option<RecordedResponse>, StoreError>> + Send;

    /// Garde la réponse `response` à l'invitation du message `message`
    /// (en remplaçant la précédente) ; `false` si le message est inconnu.
    fn record_invitation_response(
        &self,
        message: MessageId,
        response: &RecordedResponse,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;
}

/// Index plein texte des messages locaux (fonctionne hors ligne).
pub trait SearchIndex: Send + Sync {
    /// Messages visibles (ni masqués par une action en attente, ni
    /// `\Deleted`) qui satisfont toutes les clauses de la requête. Avec
    /// au moins un terme de texte : les plus pertinents d'abord (le sujet
    /// compte plus que l'expéditeur, puis les destinataires, puis le
    /// texte) ; sinon du plus récent au plus ancien. Une requête vide ne
    /// trouve rien. Les termes de l'utilisateur ne sont jamais interprétés
    /// comme une syntaxe du moteur.
    fn search(
        &self,
        request: SearchRequest,
    ) -> impl Future<Output = Result<SearchPage, StoreError>> + Send;
}

/// Identifiant d'un message de la file d'envoi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OutboxId(i64);

impl OutboxId {
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Message de la file d'envoi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxItem {
    pub id: OutboxId,
    pub account: AccountId,
    /// Enveloppe et message transmis (sans `Bcc`).
    pub message: OutgoingMessage,
    /// `false` : adresses ou contenu illisibles à la relecture (base altérée).
    /// `message` n'en porte alors aucune et ne doit jamais être transmis.
    pub readable: bool,
    /// Copie pour « Envoyés » (avec `Bcc`) ; vide : aucune copie à déposer.
    pub sent_copy: Vec<u8>,
    /// Sujet, pour l'affichage de la file.
    pub subject: String,
    pub entry: OutboxEntry,
    /// Mise en file (secondes Unix).
    pub queued_at: i64,
}

/// File d'envoi durable.
pub trait OutboxStore: Send + Sync {
    /// Met un message en file ; le brouillon `draft` éventuel est supprimé
    /// dans la même transaction (comme [`DraftStore::delete_draft`]).
    fn enqueue(
        &self,
        account: AccountId,
        message: &OutgoingMessage,
        sent_copy: &[u8],
        subject: &str,
        draft: Option<DraftId>,
        now: i64,
    ) -> impl Future<Output = Result<OutboxId, StoreError>> + Send;

    /// Met en file un message programmé (`entry` : en attente jusqu'à son
    /// échéance), en gardant son brouillon `content` pour pouvoir le
    /// modifier avant l'échéance ; le brouillon `draft` éventuel est
    /// supprimé dans la même transaction.
    #[allow(clippy::too_many_arguments)]
    fn schedule(
        &self,
        account: AccountId,
        message: &OutgoingMessage,
        sent_copy: &[u8],
        subject: &str,
        draft: Option<DraftId>,
        content: &Draft,
        entry: OutboxEntry,
        now: i64,
    ) -> impl Future<Output = Result<OutboxId, StoreError>> + Send;

    /// Retire de la file un message programmé encore en attente et recrée
    /// son brouillon, dans la même transaction. `None` s'il n'existe plus,
    /// n'est plus en attente (envoi en cours, envoyé, en échec) ou n'a pas
    /// de brouillon gardé (message mis en file sans échéance).
    fn unschedule(
        &self,
        id: OutboxId,
        now: i64,
    ) -> impl Future<Output = Result<Option<StoredDraft>, StoreError>> + Send;

    /// Messages d'un compte, dans l'ordre de mise en file. Un message aux
    /// adresses illisibles n'empêche pas de lire les autres : il est rendu
    /// dans son état réel, sans adresses ([`OutboxItem::readable`]).
    fn outbox(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<OutboxItem>, StoreError>> + Send;

    /// Remplace l'état `from` par `to` seulement si l'état courant est
    /// encore `from` (transitions décidées par le domaine, sans course
    /// entre deux appelants). `false` sinon, ou si le message n'existe
    /// plus.
    fn transition(
        &self,
        id: OutboxId,
        from: OutboxEntry,
        to: OutboxEntry,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Retire un message de la file. `false` s'il n'existait plus.
    fn remove(&self, id: OutboxId) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Retire un message seulement si son état courant est encore `entry`
    /// (annulation : jamais un envoi commencé entre-temps). `false` sinon,
    /// ou s'il n'existait plus.
    fn remove_if(
        &self,
        id: OutboxId,
        entry: OutboxEntry,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Préférences de lecture
// ---------------------------------------------------------------------------

/// Préférences de lecture : expéditeurs dont les images distantes sont
/// autorisées, préférence pour le texte brut.
pub trait ReadingPreferences: Send + Sync {
    fn remote_images_allowed(
        &self,
        sender: &EmailAddress,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Autorise les images distantes d'un expéditeur (idempotent).
    fn allow_remote_images(
        &self,
        sender: &EmailAddress,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Retire l'autorisation (sans effet si absente).
    fn revoke_remote_images(
        &self,
        sender: &EmailAddress,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Vrai si l'utilisateur préfère lire le texte brut (faux par défaut).
    fn prefer_plain_text(&self) -> impl Future<Output = Result<bool, StoreError>> + Send;

    fn set_prefer_plain_text(
        &self,
        prefer: bool,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Synchronisation CardDAV (ADR-014)
// ---------------------------------------------------------------------------

/// Échec d'un échange avec un serveur CardDAV. Ne contient jamais le mot
/// de passe ni le contenu d'une fiche.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CardDavError {
    #[error("serveur injoignable : {0}")]
    Network(String),
    #[error("délai dépassé")]
    Timeout,
    /// Certificat refusé (vérification de la plateforme, sans exception).
    #[error("certificat refusé : {0}")]
    Certificate(String),
    /// Identifiant ou mot de passe refusé (401, 403).
    #[error("identifiants refusés")]
    Unauthorized,
    /// Ressource ou carnet introuvable (404, 410).
    #[error("introuvable")]
    NotFound,
    /// Ressource changée depuis sa lecture (412).
    #[error("ressource modifiée entre-temps")]
    PreconditionFailed,
    /// Réponse au-delà des bornes (taille, nombre, profondeur).
    #[error("réponse trop volumineuse")]
    TooLarge,
    /// Aucun carnet d'adresses à cette adresse.
    #[error("aucun carnet d'adresses")]
    NoAddressBook,
    /// Réponse illisible ou contraire au protocole.
    #[error("réponse invalide : {0}")]
    Protocol(String),
    /// Erreur du serveur (statut HTTP).
    #[error("erreur du serveur : HTTP {0}")]
    Server(u16),
}

/// Client CardDAV (adaptateur `webdav`) : HTTPS seulement, HTTP Basic,
/// vérification des certificats de la plateforme. Toute ressource citée
/// par le serveur est revalidée par le domaine
/// ([`crate::carddav::DavUrl::join`]) : jamais hors de l'origine du
/// carnet.
pub trait CardDavClient: Send + Sync {
    /// Carnets d'adresses du compte (au plus
    /// [`crate::carddav::MAX_ADDRESS_BOOKS`]), découverts depuis l'adresse
    /// `server` ([`crate::carddav::discovery_candidates`]) ;
    /// `NoAddressBook` s'il n'y en a aucun.
    fn address_books(
        &self,
        server: &crate::carddav::DavUrl,
        credentials: &crate::carddav::DavCredentials,
    ) -> impl Future<Output = Result<Vec<crate::carddav::AddressBook>, CardDavError>> + Send;

    /// Fiches du carnet et leur ETag (au plus
    /// [`crate::carddav::MAX_REMOTE_CARDS`], sinon `TooLarge`) ; une
    /// réponse illisible (sans ETag, hors du carnet) est omise et comptée.
    fn entries(
        &self,
        book: &crate::carddav::DavUrl,
        credentials: &crate::carddav::DavCredentials,
    ) -> impl Future<Output = Result<RemoteListing, CardDavError>> + Send;

    /// Fiches `hrefs` du carnet (au plus
    /// [`crate::carddav::MAX_MULTIGET_HREFS`]) ; une fiche absente ou plus
    /// grosse que [`crate::carddav::MAX_CARD_BYTES`] est omise.
    fn cards(
        &self,
        book: &crate::carddav::DavUrl,
        credentials: &crate::carddav::DavCredentials,
        hrefs: &[crate::carddav::Href],
    ) -> impl Future<Output = Result<Vec<crate::carddav::RemoteCard>, CardDavError>> + Send;

    /// Crée la fiche `href` (refusé par `PreconditionFailed` si elle
    /// existe) ; renvoie son ETag si le serveur la donne.
    fn create(
        &self,
        book: &crate::carddav::DavUrl,
        credentials: &crate::carddav::DavCredentials,
        href: &crate::carddav::Href,
        card: &str,
    ) -> impl Future<Output = Result<Option<crate::carddav::ETag>, CardDavError>> + Send;

    /// Remplace la fiche `href` si elle est toujours à la version `etag`
    /// (sinon `PreconditionFailed`) ; renvoie sa nouvelle ETag si le
    /// serveur la donne.
    fn update(
        &self,
        book: &crate::carddav::DavUrl,
        credentials: &crate::carddav::DavCredentials,
        href: &crate::carddav::Href,
        etag: &crate::carddav::ETag,
        card: &str,
    ) -> impl Future<Output = Result<Option<crate::carddav::ETag>, CardDavError>> + Send;

    /// Supprime la fiche `href` si elle est toujours à la version `etag`
    /// (sinon `PreconditionFailed`) ; une fiche déjà absente est un succès.
    fn delete(
        &self,
        book: &crate::carddav::DavUrl,
        credentials: &crate::carddav::DavCredentials,
        href: &crate::carddav::Href,
        etag: &crate::carddav::ETag,
    ) -> impl Future<Output = Result<(), CardDavError>> + Send;

    /// UID aléatoire d'une fiche créée ici.
    fn new_uid(&self) -> crate::carddav::CardUid;
}

/// Liste d'un carnet distant.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteListing {
    pub entries: Vec<crate::carddav::RemoteEntry>,
    /// Réponses omises (illisibles, hors du carnet) : la liste est
    /// incomplète, aucune fiche ne doit être tenue pour supprimée.
    pub omitted: usize,
}

/// Synchronisation enregistrée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardDavSyncRecord {
    /// Date de la fin de la synchronisation.
    pub at: i64,
    pub outcome: Result<crate::carddav::SyncReport, crate::carddav::SyncFailure>,
}

/// État de la synchronisation CardDAV (adaptateur `sqlite`) : compte,
/// ressources connues, dernière synchronisation. Le mot de passe n'y est
/// jamais : il est dans le trousseau ([`SecretStore`]).
pub trait CardDavStore: Send + Sync {
    /// Compte enregistré.
    fn account(
        &self,
    ) -> impl Future<Output = Result<Option<crate::carddav::CardDavAccount>, StoreError>> + Send;

    /// Enregistre le compte ; un autre carnet (ou un autre serveur) fait
    /// oublier les ressources connues et la dernière synchronisation.
    fn save_account(
        &self,
        account: &crate::carddav::CardDavAccount,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Oublie le compte, les ressources connues et la dernière
    /// synchronisation (les contacts restent).
    fn remove_account(&self) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Ressources connues, **sans** leur fiche distante
    /// ([`crate::carddav::SyncLink::remote`] vide : lue à la demande par
    /// [`Self::link_remote`], pour ne pas charger tout le carnet distant).
    fn links(
        &self,
    ) -> impl Future<Output = Result<Vec<crate::carddav::SyncLink>, StoreError>> + Send;

    /// Fiche distante enregistrée d'une ressource connue.
    fn link_remote(
        &self,
        href: &crate::carddav::Href,
    ) -> impl Future<Output = Result<Option<String>, StoreError>> + Send;

    /// Enregistre ou remplace une ressource connue. Un contact supprimé du
    /// carnet fait passer sa ressource à
    /// [`crate::carddav::LinkState::Deleted`], datée.
    fn save_link(
        &self,
        link: &crate::carddav::SyncLink,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Oublie une ressource (sans effet si inconnue).
    fn forget_link(
        &self,
        href: &crate::carddav::Href,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Date de la dernière modification de chaque contact du carnet.
    fn modification_times(
        &self,
    ) -> impl Future<Output = Result<Vec<(ContactId, i64)>, StoreError>> + Send;

    /// Enregistre la fin d'une synchronisation.
    fn record_sync(
        &self,
        record: &CardDavSyncRecord,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Dernière synchronisation.
    fn last_sync(
        &self,
    ) -> impl Future<Output = Result<Option<CardDavSyncRecord>, StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Agenda en ligne par CalDAV (ADR-019)
// ---------------------------------------------------------------------------

/// Échec d'un échange avec un serveur CalDAV. Ne contient jamais le mot
/// de passe, ni le contenu d'un objet, ni une adresse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalDavError {
    #[error("serveur injoignable : {0}")]
    Network(String),
    #[error("délai dépassé")]
    Timeout,
    /// Certificat refusé (vérification de la plateforme, sans exception).
    #[error("certificat refusé : {0}")]
    Certificate(String),
    /// Identifiant ou mot de passe refusé, ou accès interdit (401, 403).
    #[error("identifiants refusés")]
    Unauthorized,
    /// Ressource ou agenda introuvable (404, 410).
    #[error("introuvable")]
    NotFound,
    /// Ressource changée depuis sa lecture, ou déjà présente (412).
    #[error("ressource modifiée entre-temps")]
    PreconditionFailed,
    /// Jeton de synchronisation refusé (`valid-sync-token`) : la liste
    /// complète est à relire.
    #[error("jeton de synchronisation refusé")]
    InvalidSyncToken,
    /// Réponse au-delà des bornes (taille, nombre, profondeur).
    #[error("réponse trop volumineuse")]
    TooLarge,
    /// Aucun agenda à cette adresse.
    #[error("aucun agenda")]
    NoCalendar,
    /// Réponse illisible ou contraire au protocole.
    #[error("réponse invalide : {0}")]
    Protocol(String),
    /// Erreur du serveur (statut HTTP).
    #[error("erreur du serveur : HTTP {0}")]
    Server(u16),
}

/// Client CalDAV (adaptateur `webdav`) : HTTPS seulement, HTTP Basic,
/// vérification des certificats de la plateforme, ni cookies ni
/// `Referer`. Le secret ne part qu'après un 401, à l'adresse visée, qui a
/// été validée par le domaine ([`crate::calendar::remote::SecretOrigin`]).
/// Toute adresse citée par le serveur est revalidée par le domaine : une
/// ressource n'est retenue que sous le chemin de son agenda.
pub trait CalDavClient: Send + Sync {
    /// Service découvert depuis l'adresse `start` (`current-user-principal`,
    /// `calendar-home-set`, agendas et leurs propriétés, au plus
    /// [`crate::calendar::remote::MAX_REMOTE_CALENDARS`]) ; les adresses
    /// citées sont retenues si `origin` les admet
    /// ([`crate::calendar::remote::SecretOrigin::cite`]). Redirections
    /// suivies sur la même origine, au plus
    /// [`crate::calendar::remote::MAX_DAV_REDIRECTS`]. `NoCalendar` s'il
    /// n'y a aucun agenda.
    fn discover(
        &self,
        start: &crate::calendar::remote::DavUrl,
        origin: &crate::calendar::remote::SecretOrigin,
        credentials: &crate::calendar::remote::DavCredentials,
    ) -> impl Future<Output = Result<crate::calendar::remote::CalDavService, CalDavError>> + Send;

    /// L'adresse `start` répond comme un serveur d'agenda, **sans
    /// qu'aucun identifiant ne lui soit envoyé** : `PROPFIND` de découverte
    /// (profondeur 0) qui demande des identifiants HTTP Basic (401) ou
    /// aboutit (207). Redirections suivies si `origin` les admet, au plus
    /// [`crate::calendar::remote::MAX_DAV_REDIRECTS`]. Sert à montrer à
    /// l'utilisateur l'hôte qui demande le mot de passe avant de le lui
    /// envoyer ([`crate::calendar::remote::requires_host_confirmation`]).
    fn probe(
        &self,
        start: &crate::calendar::remote::DavUrl,
        origin: &crate::calendar::remote::SecretOrigin,
    ) -> impl Future<Output = Result<(), CalDavError>> + Send;

    /// État de l'agenda (`getctag`, `sync-token`).
    fn collection_state(
        &self,
        calendar: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
    ) -> impl Future<Output = Result<crate::calendar::remote::CollectionState, CalDavError>> + Send;

    /// Objets de l'agenda et leur ETag (`PROPFIND`, profondeur 1 ; au plus
    /// [`crate::calendar::remote::MAX_REMOTE_OBJECTS`], sinon `TooLarge`) ;
    /// une réponse illisible ou hors de l'agenda est omise et comptée.
    fn list(
        &self,
        calendar: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
    ) -> impl Future<Output = Result<crate::calendar::remote::ResourceListing, CalDavError>> + Send;

    /// Changements de l'agenda depuis `token` (`sync-collection`,
    /// RFC 6578) ; `InvalidSyncToken` si le serveur ne le reconnaît plus.
    fn changes(
        &self,
        calendar: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
        token: &crate::calendar::remote::SyncToken,
    ) -> impl Future<Output = Result<crate::calendar::remote::ResourceChanges, CalDavError>> + Send;

    /// Objets `hrefs` de l'agenda (`calendar-multiget`, au plus
    /// [`crate::calendar::remote::MAX_MULTIGET_HREFS`]) ; un objet absent
    /// ou plus gros que [`crate::calendar::remote::MAX_OBJECT_BYTES`] est
    /// omis.
    fn fetch(
        &self,
        calendar: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
        hrefs: &[crate::calendar::remote::Href],
    ) -> impl Future<Output = Result<Vec<crate::calendar::remote::RemoteObjectData>, CalDavError>> + Send;

    /// Crée l'objet `href` (`If-None-Match: *` ; `PreconditionFailed` s'il
    /// existe) ; renvoie son ETag si le serveur la donne.
    fn create(
        &self,
        calendar: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
        href: &crate::calendar::remote::Href,
        body: &str,
    ) -> impl Future<Output = Result<Option<crate::calendar::remote::ETag>, CalDavError>> + Send;

    /// Remplace l'objet `href` s'il est toujours à la version `etag`
    /// (`If-Match` ; sinon `PreconditionFailed`).
    fn update(
        &self,
        calendar: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
        href: &crate::calendar::remote::Href,
        etag: &crate::calendar::remote::ETag,
        body: &str,
    ) -> impl Future<Output = Result<Option<crate::calendar::remote::ETag>, CalDavError>> + Send;

    /// Supprime l'objet `href` s'il est toujours à la version `etag`
    /// (`If-Match`) ; un objet déjà absent est un succès.
    fn delete(
        &self,
        calendar: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
        href: &crate::calendar::remote::Href,
        etag: &crate::calendar::remote::ETag,
    ) -> impl Future<Output = Result<(), CalDavError>> + Send;

    /// Nom aléatoire d'une ressource créée ici.
    fn new_resource_name(&self) -> crate::calendar::remote::ResourceName;

    /// Envoi des invitations annoncé par le serveur (RFC 6638), lu au
    /// principal trouvé depuis l'adresse `start` (`current-user-principal`)
    /// : en-tête `DAV` (`calendar-auto-schedule`), `schedule-inbox-URL`,
    /// `schedule-outbox-URL`, `calendar-user-address-set`. Les adresses
    /// citées sont revalidées par le domaine
    /// ([`crate::calendar::remote::scheduling::ServerScheduling::from_server`]).
    /// La boîte de réception se lit et se vide par [`Self::list`],
    /// [`Self::fetch`] et [`Self::delete`], comme un agenda.
    fn scheduling(
        &self,
        start: &crate::calendar::remote::DavUrl,
        origin: &crate::calendar::remote::SecretOrigin,
        credentials: &crate::calendar::remote::DavCredentials,
    ) -> impl Future<
        Output = Result<crate::calendar::remote::scheduling::ServerScheduling, CalDavError>,
    > + Send;
}

/// Synchronisation enregistrée d'un compte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarSyncRecord {
    /// Date de la fin de la synchronisation.
    pub at: i64,
    pub outcome:
        Result<crate::calendar::remote::CalendarSyncReport, crate::calendar::remote::SyncFailure>,
}

/// Écriture du suivi refusée, sans effet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalendarSyncStoreError {
    /// Le compte a déjà un agenda en ligne.
    #[error("agenda en ligne déjà relié")]
    AlreadyLinked,
    #[error("compte inconnu")]
    UnknownAccount,
    /// L'agenda n'est pas relié à un agenda en ligne.
    #[error("agenda non relié")]
    NotLinked,
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Suivi de l'agenda en ligne des comptes (adaptateur `sqlite`) : réglages
/// (jamais le secret, qui est au trousseau), agendas reliés, ressources
/// connues, dernière synchronisation. Un agenda relié en lecture seule
/// refuse les écritures de [`CalendarStore`] (`ReadOnlyCalendar`) ; ses
/// objets ne s'écrivent que par [`Self::pull`] et [`Self::remove_pulled`].
/// Supprimer un agenda oublie son lien ; supprimer un compte, ses
/// réglages. Un objet relié supprimé de l'agenda passe sa ressource à
/// [`crate::calendar::remote::ResourceState::Deleted`], datée.
pub trait CalendarSyncStore: Send + Sync {
    /// Comptes reliés à un agenda en ligne.
    fn linked_accounts(&self) -> impl Future<Output = Result<Vec<AccountId>, StoreError>> + Send;

    /// Réglages de l'agenda en ligne du compte.
    fn settings(
        &self,
        account: AccountId,
    ) -> impl Future<
        Output = Result<Option<crate::calendar::remote::RemoteCalendarSettings>, StoreError>,
    > + Send;

    /// Relie le compte, d'un seul tenant : réglages, puis chaque agenda de
    /// `links` relié à l'agenda principal du compte (créé s'il manque) ou
    /// à un nouvel agenda. `AlreadyLinked`, `UnknownAccount` : rien n'est
    /// écrit.
    fn link(
        &self,
        account: AccountId,
        settings: &crate::calendar::remote::RemoteCalendarSettings,
        links: &[crate::calendar::remote::PlannedLink],
    ) -> impl Future<
        Output = Result<Vec<crate::calendar::remote::RemoteCalendarLink>, CalendarSyncStoreError>,
    > + Send;

    /// Délie le compte : réglages, liens, ressources et dernière
    /// synchronisation oubliés ; les agendas et leurs objets restent,
    /// redevenus locaux (et modifiables). Sans effet si le compte n'est
    /// pas relié.
    fn unlink(&self, account: AccountId) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Agendas reliés du compte.
    fn remote_calendars(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<crate::calendar::remote::RemoteCalendarLink>, StoreError>> + Send;

    /// État de l'agenda du serveur à la fin d'une synchronisation réussie.
    fn save_collection_state(
        &self,
        calendar: CalendarId,
        state: &crate::calendar::remote::CollectionState,
    ) -> impl Future<Output = Result<(), CalendarSyncStoreError>> + Send;

    /// Ressources connues de l'agenda.
    fn resources(
        &self,
        calendar: CalendarId,
    ) -> impl Future<Output = Result<Vec<crate::calendar::remote::ResourceLink>, StoreError>> + Send;

    /// Objets de l'agenda, avec leur révision et leur date de modification ;
    /// un objet que la base ne peut pas relire (ligne trop grosse ou
    /// abîmée) est rendu à part, par son `UID` s'il se lit
    /// ([`crate::calendar::remote::LocalObjects`]).
    fn local_objects(
        &self,
        calendar: CalendarId,
    ) -> impl Future<Output = Result<crate::calendar::remote::LocalObjects, StoreError>> + Send;

    /// Enregistre l'objet du serveur `object`, lu à la ressource
    /// `resource`, d'un seul tenant avec son lien (relié, à la révision
    /// écrite) : à la place de l'objet de même `UID` s'il est toujours à
    /// la révision `expected`, ou comme nouvel objet si `expected` est
    /// `None` et qu'il n'y en a pas. `Ok(false)` sinon (modifié ou créé ici
    /// entre-temps) : rien n'est écrit. Vaut aussi pour un agenda en
    /// lecture seule.
    fn pull(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
        expected: Option<i64>,
        resource: &crate::calendar::remote::RemoteResource,
    ) -> impl Future<Output = Result<bool, CalendarSyncStoreError>> + Send;

    /// Supprime l'objet `uid`, s'il est toujours à la révision `expected`,
    /// et oublie la ressource `href`, d'un seul tenant ; `Ok(false)` s'il
    /// a changé entre-temps (rien n'est écrit).
    fn remove_pulled(
        &self,
        calendar: CalendarId,
        uid: &str,
        expected: i64,
        href: &crate::calendar::remote::Href,
    ) -> impl Future<Output = Result<bool, CalendarSyncStoreError>> + Send;

    /// Enregistre ou remplace une ressource connue.
    fn save_resource(
        &self,
        calendar: CalendarId,
        link: &crate::calendar::remote::ResourceLink,
    ) -> impl Future<Output = Result<(), CalendarSyncStoreError>> + Send;

    /// Oublie une ressource (sans effet si inconnue).
    fn forget_resource(
        &self,
        calendar: CalendarId,
        href: &crate::calendar::remote::Href,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Enregistre la fin d'une synchronisation du compte.
    fn record_sync(
        &self,
        account: AccountId,
        record: &CalendarSyncRecord,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Dernière synchronisation du compte.
    fn last_sync(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Option<CalendarSyncRecord>, StoreError>> + Send;
}

/// Suivi des listes de tâches d'un agenda en ligne (ADR-019, complément du
/// 2026-12-04 ; adaptateur `sqlite`) : listes reliées, ressources connues,
/// révision et date de modification de chaque tâche, posées à chaque
/// écriture quel que soit le chemin. Une tâche reliée supprimée ici passe
/// sa ressource à [`crate::calendar::remote::ResourceState::Deleted`],
/// datée. Supprimer une liste oublie son lien ; délier le compte oublie
/// ses liens, les listes et leurs tâches restent ici.
pub trait TaskSyncStore: Send + Sync {
    /// Relie les listes du serveur `links` au compte `account` (relié à un
    /// agenda en ligne : `NotLinked` sinon), chacune à une nouvelle liste
    /// de tâches créée ici, d'un seul tenant.
    fn link_task_lists(
        &self,
        account: AccountId,
        links: &[crate::calendar::remote::tasks::PlannedTaskListLink],
    ) -> impl Future<
        Output = Result<
            Vec<crate::calendar::remote::tasks::RemoteTaskListLink>,
            CalendarSyncStoreError,
        >,
    > + Send;

    /// Oublie les listes reliées du compte et leurs ressources ; les
    /// listes et leurs tâches restent, redevenues locales.
    fn unlink_task_lists(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Listes reliées du compte.
    fn remote_task_lists(
        &self,
        account: AccountId,
    ) -> impl Future<
        Output = Result<Vec<crate::calendar::remote::tasks::RemoteTaskListLink>, StoreError>,
    > + Send;

    /// État de la liste du serveur à la fin d'une synchronisation réussie
    /// (`NotLinked` si la liste n'est pas reliée).
    fn save_task_list_state(
        &self,
        list: TaskListId,
        state: &crate::calendar::remote::CollectionState,
    ) -> impl Future<Output = Result<(), CalendarSyncStoreError>> + Send;

    /// Ressources connues de la liste.
    fn task_resources(
        &self,
        list: TaskListId,
    ) -> impl Future<Output = Result<Vec<crate::calendar::remote::ResourceLink>, StoreError>> + Send;

    /// Tâches de la liste, avec leur révision et leur date de
    /// modification ; une tâche que la base ne peut pas relire (ligne trop
    /// grosse ou abîmée) est rendue à part, par son `UID` s'il se lit
    /// ([`crate::calendar::remote::LocalObjects`]).
    fn local_tasks(
        &self,
        list: TaskListId,
    ) -> impl Future<Output = Result<crate::calendar::remote::LocalObjects<Task>, StoreError>> + Send;

    /// Enregistre la tâche du serveur `task`, lue à la ressource
    /// `resource`, d'un seul tenant avec son lien (reliée, à la révision
    /// écrite) : à la place de la tâche de même `UID` si elle est toujours
    /// à la révision `expected`, ou comme nouvelle tâche si `expected` est
    /// `None` et qu'il n'y en a pas. `Ok(false)` sinon (modifiée ou créée
    /// ici entre-temps) : rien n'est écrit. `NotLinked` si la liste n'est
    /// pas reliée.
    fn pull_task(
        &self,
        list: TaskListId,
        task: &Task,
        expected: Option<i64>,
        resource: &crate::calendar::remote::RemoteResource,
    ) -> impl Future<Output = Result<bool, CalendarSyncStoreError>> + Send;

    /// Supprime la tâche `uid`, si elle est toujours à la révision
    /// `expected`, et oublie la ressource `href`, d'un seul tenant ;
    /// `Ok(false)` si elle a changé entre-temps (rien n'est écrit).
    fn remove_pulled_task(
        &self,
        list: TaskListId,
        uid: &str,
        expected: i64,
        href: &crate::calendar::remote::Href,
    ) -> impl Future<Output = Result<bool, CalendarSyncStoreError>> + Send;

    /// Enregistre ou remplace une ressource connue ; reliée à une tâche
    /// absente, elle n'est reliée à rien (laissée de côté).
    fn save_task_resource(
        &self,
        list: TaskListId,
        link: &crate::calendar::remote::ResourceLink,
    ) -> impl Future<Output = Result<(), CalendarSyncStoreError>> + Send;

    /// Oublie une ressource (sans effet si inconnue).
    fn forget_task_resource(
        &self,
        list: TaskListId,
        href: &crate::calendar::remote::Href,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

// ---------------------------------------------------------------------------
// Partage d'un agenda en ligne
// ---------------------------------------------------------------------------

/// Partage d'un agenda en ligne (adaptateur `webdav`, extension de partage
/// de CalendarServer ou d'ownCloud), mêmes garanties de transport que
/// [`CalDavClient`]. Toute adresse citée par le serveur est revalidée par
/// le domaine ; une personne ou une invitation illisible est omise.
pub trait CalendarSharing: Send + Sync {
    /// Partage de l'agenda : extension annoncée, agenda partagé avec
    /// l'utilisateur, personnes qui ont accès
    /// ([`crate::calendar::remote::sharing::bounded_sharees`]).
    fn shares(
        &self,
        calendar: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
    ) -> impl Future<Output = Result<crate::calendar::remote::sharing::CalendarShares, CalDavError>> + Send;

    /// Invite une personne, change son droit ou retire son partage, dans
    /// la forme `dialect` annoncée par le serveur.
    fn update_share(
        &self,
        calendar: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
        dialect: crate::calendar::remote::sharing::ShareDialect,
        change: &crate::calendar::remote::sharing::ShareChange,
    ) -> impl Future<Output = Result<(), CalDavError>> + Send;

    /// Invitations reçues par l'utilisateur dont le principal est
    /// `principal` (`notification-URL`, notifications d'invitation, au
    /// plus [`crate::calendar::remote::sharing::MAX_SHARE_INVITATIONS`],
    /// chacune au plus
    /// [`crate::calendar::remote::sharing::MAX_NOTIFICATION_BYTES`]) et
    /// adresse où répondre (`calendar-home-set`) ; adresses retenues si
    /// `origin` les admet. Toutes les invitations lues, quelle que soit
    /// leur réponse.
    fn inbox(
        &self,
        principal: &crate::calendar::remote::DavUrl,
        origin: &crate::calendar::remote::SecretOrigin,
        credentials: &crate::calendar::remote::DavCredentials,
    ) -> impl Future<Output = Result<crate::calendar::remote::sharing::ShareInbox, CalDavError>> + Send;

    /// Accepte ou refuse l'invitation (`invite-reply` envoyé à `home`) ;
    /// acceptée, l'adresse de l'agenda chez l'utilisateur (`shared-as`)
    /// si le serveur la donne et que `origin` l'admet.
    fn reply(
        &self,
        home: &crate::calendar::remote::DavUrl,
        origin: &crate::calendar::remote::SecretOrigin,
        credentials: &crate::calendar::remote::DavCredentials,
        invitation: &crate::calendar::remote::sharing::ShareInvitation,
        accept: bool,
    ) -> impl Future<Output = Result<Option<crate::calendar::remote::DavUrl>, CalDavError>> + Send;
}

/// Agendas partagés avec l'utilisateur, reliés au compte après
/// l'acceptation d'une invitation (adaptateur `sqlite`).
pub trait CalendarShareStore: Send + Sync {
    /// Relie à un compte déjà relié un agenda du serveur, en nouvel agenda
    /// du compte (`LinkTarget::New`), d'un seul tenant. `NotLinked` si le
    /// compte n'a pas d'agenda en ligne ; `AlreadyLinked` si cet agenda du
    /// serveur l'est déjà, ou si la cible est l'agenda principal : rien
    /// n'est écrit.
    fn link_shared(
        &self,
        account: AccountId,
        planned: &crate::calendar::remote::PlannedLink,
    ) -> impl Future<
        Output = Result<crate::calendar::remote::RemoteCalendarLink, CalendarSyncStoreError>,
    > + Send;
}

/// Envoi des invitations par le serveur de l'agenda en ligne d'un compte
/// (RFC 6638, adaptateur `sqlite`), mémorisé avec ses réglages : oublié
/// quand le compte est délié ou supprimé.
pub trait ServerSchedulingStore: Send + Sync {
    /// Enregistre l'envoi annoncé par le serveur du compte, à la place du
    /// précédent ; `NotLinked` si le compte n'est pas relié.
    fn save_scheduling(
        &self,
        account: AccountId,
        scheduling: &crate::calendar::remote::scheduling::ServerScheduling,
    ) -> impl Future<Output = Result<(), CalendarSyncStoreError>> + Send;

    /// Envoi annoncé par le serveur du compte, s'il est connu.
    fn scheduling(
        &self,
        account: AccountId,
    ) -> impl Future<
        Output = Result<Option<crate::calendar::remote::scheduling::ServerScheduling>, StoreError>,
    > + Send;

    /// Envoi annoncé par le serveur de l'agenda `calendar`, s'il est relié
    /// à un agenda en ligne en écriture et que l'envoi est connu ; `None`
    /// pour un agenda local.
    fn calendar_scheduling(
        &self,
        calendar: CalendarId,
    ) -> impl Future<
        Output = Result<Option<crate::calendar::remote::scheduling::ServerScheduling>, StoreError>,
    > + Send;
}

// ---------------------------------------------------------------------------
// Disponibilités des participants (RFC 6638)
// ---------------------------------------------------------------------------

/// Disponibilités demandées au serveur d'agenda en ligne du compte
/// (adaptateur `webdav`) : même politique de transport que
/// [`CalDavClient`] (HTTPS seulement, HTTP Basic, secret envoyé à la seule
/// origine validée par le domaine). La boîte d'envoi est celle annoncée par
/// le serveur pour l'envoi des invitations, déjà revalidée
/// ([`crate::calendar::remote::scheduling::ServerScheduling::outbox`]).
pub trait FreeBusyClient: Send + Sync {
    /// Poste `request` sur la boîte d'envoi `outbox` (`POST`,
    /// `text/calendar`) et rend la réponse de chaque destinataire
    /// (`schedule-response`), brute : le domaine la revalide
    /// ([`crate::calendar::freebusy::read_answers`]). Réponse de plus de
    /// [`crate::calendar::freebusy::MAX_SCHEDULE_RESPONSE_BYTES`] :
    /// `TooLarge` ; destinataires au-delà de ceux de la requête ignorés.
    fn query(
        &self,
        outbox: &crate::calendar::remote::DavUrl,
        credentials: &crate::calendar::remote::DavCredentials,
        request: &crate::calendar::freebusy::FreeBusyRequest,
    ) -> impl Future<Output = Result<Vec<crate::calendar::freebusy::FreeBusyAnswer>, CalDavError>> + Send;
}

// ---------------------------------------------------------------------------
// Tâches (VTODO)
// ---------------------------------------------------------------------------

/// Écriture de tâches refusée, sans effet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TaskStoreError {
    #[error("liste de tâches inconnue")]
    UnknownList,
    #[error("tâche inconnue")]
    UnknownTask,
    /// Il y a déjà une liste par défaut.
    #[error("liste par défaut déjà présente")]
    DuplicateDefault,
    /// La liste par défaut ne se supprime pas
    /// ([`crate::tasks::list::StoredTaskList::can_be_deleted`]).
    #[error("liste par défaut non supprimable")]
    DefaultList,
    /// Une tâche de même `UID` est déjà dans la liste.
    #[error("UID déjà présent dans la liste")]
    DuplicateUid,
    /// Liste reliée à une liste du serveur sans droit d'écriture : ses
    /// tâches ne s'écrivent que par la synchronisation
    /// ([`crate::calendar::remote::tasks::is_task_list_read_only`]).
    #[error("liste de tâches en lecture seule")]
    ReadOnlyList,
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Écritures des listes de tâches et de leurs tâches. Une tâche est
/// désignée par son identifiant ([`TaskId`], croissant dans l'ordre
/// d'ajout) ; son `UID` est unique dans sa liste. Cocher ou décocher une
/// tâche, c'est la remplacer par la tâche cochée ou décochée du domaine
/// ([`Task::completed_at`], [`Task::reopened`]). Supprimer une liste
/// supprime ses tâches.
pub trait TaskStore: Send + Sync {
    /// Enregistre une liste, par défaut si `default` (`DuplicateDefault`
    /// s'il y en a déjà une).
    fn create_task_list(
        &self,
        list: &TaskList,
        default: bool,
    ) -> impl Future<Output = Result<StoredTaskList, TaskStoreError>> + Send;

    /// Renomme la liste `id` (`UnknownList`).
    fn rename_task_list(
        &self,
        id: TaskListId,
        name: &TaskListName,
    ) -> impl Future<Output = Result<(), TaskStoreError>> + Send;

    /// Supprime la liste et ses tâches ; renvoie le nombre de tâches
    /// supprimées. `UnknownList` ; liste par défaut : `DefaultList`.
    fn delete_task_list(
        &self,
        id: TaskListId,
    ) -> impl Future<Output = Result<usize, TaskStoreError>> + Send;

    /// Enregistre une nouvelle tâche dans la liste `list`, après toutes
    /// les autres (`UnknownList` ; `DuplicateUid` si son `UID` y est
    /// déjà).
    fn create_task(
        &self,
        list: TaskListId,
        task: &Task,
    ) -> impl Future<Output = Result<StoredTask, TaskStoreError>> + Send;

    /// Remplace la tâche `id` par `task` (propriétés inconnues comprises),
    /// à sa place et dans sa liste (`UnknownTask` ; `DuplicateUid` si
    /// `task` prend l'`UID` d'une autre tâche de la liste).
    fn replace_task(
        &self,
        id: TaskId,
        task: &Task,
    ) -> impl Future<Output = Result<(), TaskStoreError>> + Send;

    /// Supprime la tâche `id` ; `false` si elle n'existait pas.
    fn delete_task(&self, id: TaskId) -> impl Future<Output = Result<bool, TaskStoreError>> + Send;

    /// Import dans la liste `list`, d'un seul tenant
    /// ([`crate::tasks::import::plan_task_import`]) : chaque tâche de
    /// `replace` remplace la tâche de même `UID` de la liste, à sa place
    /// (`UnknownTask` si elle n'y est plus) ; chaque tâche de `create` est
    /// ajoutée après les autres, dans l'ordre (`DuplicateUid` si son `UID`
    /// y est déjà). `UnknownList`. Un refus n'écrit rien.
    fn import_tasks(
        &self,
        list: TaskListId,
        create: &[Task],
        replace: &[Task],
    ) -> impl Future<Output = Result<(), TaskStoreError>> + Send;

    /// Supprime d'un coup les tâches `ids` (une tâche et ses sous-tâches) ;
    /// rend le nombre de tâches supprimées, celles qui n'existaient plus
    /// ignorées.
    fn delete_tasks(
        &self,
        ids: &[TaskId],
    ) -> impl Future<Output = Result<usize, TaskStoreError>> + Send;

    /// Tâche répétée cochée ([`crate::tasks::repeat::complete_task`]), en
    /// une fois : remplace la tâche `id` par `next` (à sa place) et ajoute
    /// `done` à sa liste, après toutes les autres ; chaque tâche de
    /// `subtasks` (ses sous-tâches remises à faire,
    /// [`crate::tasks::repeat::subtasks_on_completion`]) remplace la tâche
    /// de même identifiant, à sa place ; rend la tâche ajoutée.
    /// `UnknownTask` si la tâche `id` ou l'une de `subtasks` n'est pas dans
    /// la liste ; `DuplicateUid` si `next`, `done` ou l'une de `subtasks`
    /// prend l'`UID` d'une autre tâche de la liste, ou si `next` et `done`
    /// ont le même ; sans effet en cas de refus.
    fn advance_task(
        &self,
        id: TaskId,
        next: &Task,
        done: &Task,
        subtasks: &[StoredTask],
    ) -> impl Future<Output = Result<StoredTask, TaskStoreError>> + Send;

    /// Tâche qui n'avance pas cochée avec ses sous-tâches
    /// ([`crate::tasks::repeat::subtasks_on_completion`]), en une fois :
    /// remplace la tâche `id` par `done` et chaque tâche de `subtasks` la
    /// tâche de même identifiant, chacune à sa place. `UnknownTask` si la
    /// tâche `id` ou l'une de `subtasks` n'est pas dans la liste ;
    /// `ReadOnlyList` ; `DuplicateUid` si `done` ou l'une de `subtasks`
    /// prend l'`UID` d'une autre tâche de la liste ; sans effet en cas de
    /// refus.
    fn complete_tasks(
        &self,
        id: TaskId,
        done: &Task,
        subtasks: &[StoredTask],
    ) -> impl Future<Output = Result<(), TaskStoreError>> + Send;
}

/// Ligne de la liste des listes de tâches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskListSummary {
    pub stored: StoredTaskList,
    /// Tâches à faire.
    pub open: usize,
    /// Tâches faites.
    pub done: usize,
    /// Reliée à une liste du serveur sans droit d'écriture.
    pub read_only: bool,
}

/// Lectures d'écran des tâches (CQRS léger). Une liste ou une tâche
/// illisible (base modifiée à la main) est écartée.
pub trait TaskQuery: Send + Sync {
    /// Listes : la liste par défaut d'abord, puis par ordre de création.
    fn task_lists(&self) -> impl Future<Output = Result<Vec<TaskListSummary>, StoreError>> + Send;

    /// Page des tâches de la liste `list` que lit `view` : la même que
    /// [`TaskView::page_of`] sur toutes ses tâches (filtre, ordre, curseur
    /// `after`), l'échéance de chacune résolue par les fuseaux du stockage
    /// ([`crate::tasks::page::TaskDueKey::of`]) ; page vide pour une liste
    /// inconnue.
    fn tasks(
        &self,
        list: TaskListId,
        view: &TaskView,
        after: Option<TaskCursor>,
        size: TaskPageSize,
    ) -> impl Future<Output = Result<TaskPage, StoreError>> + Send;

    /// Tâche `id`, si elle existe.
    fn task(
        &self,
        id: TaskId,
    ) -> impl Future<Output = Result<Option<StoredTask>, StoreError>> + Send;

    /// Tâches de toutes les listes dont l'`UID` est parmi `uids`, par
    /// ordre d'ajout : celles qu'un import compare au fichier.
    fn tasks_with_uids(
        &self,
        uids: &[String],
    ) -> impl Future<Output = Result<Vec<StoredTask>, StoreError>> + Send;

    /// Liens des tâches de la liste `list` vers leur parente ([`crate::tasks::subtasks::TaskOutline`]), par ordre
    /// d'ajout ; vide pour une liste inconnue.
    fn task_links(
        &self,
        list: TaskListId,
    ) -> impl Future<Output = Result<Vec<TaskLink>, StoreError>> + Send;

    /// Tâches `ids` qui existent, par ordre d'ajout.
    fn tasks_by_id(
        &self,
        ids: &[TaskId],
    ) -> impl Future<Output = Result<Vec<StoredTask>, StoreError>> + Send;

    /// Tâches de toutes les listes dont le jour d'échéance tel qu'écrit
    /// ([`crate::tasks::agenda::due_day`]) est dans `days`, faites ou non
    /// selon `scope` ([`DueScope::keeps`]), par jour d'échéance puis
    /// identifiant croissant, après le curseur `after` s'il est donné ; au
    /// plus [`crate::tasks::agenda::MAX_AGENDA_TASKS`] (les premières),
    /// avec le curseur de la suite s'il y en a davantage
    /// ([`DueTasks::next`]). Le curseur suit les lignes lues, lisibles ou
    /// non.
    fn tasks_due(
        &self,
        days: DueDays,
        scope: DueScope,
        after: Option<DueCursor>,
    ) -> impl Future<Output = Result<DueTasks, StoreError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reread_message_keeps_all_its_addresses_or_none() {
        let to = |raw: &[&str]| raw.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>();
        let good = to(&["bob@example.com", "x'--@example.com"]);
        let (message, readable) = OutgoingMessage::reread(
            Some("moi@example.com"),
            Some(&good),
            Some(b"corps".to_vec()),
        );
        assert!(readable);
        assert_eq!(message.from, "moi@example.com");
        assert_eq!(message.recipients, good);
        assert_eq!(message.raw, b"corps");

        let bad = to(&["bob@example.com", "a@b.fr>\r\nRCPT TO:<x@y.fr"]);
        for (from, recipients) in [
            (Some("moi@example.com"), Some(bad.as_slice())),
            (Some("moi@example.com\nDATA"), Some(good.as_slice())),
            (None, Some(good.as_slice())),
            (Some("moi@example.com"), None),
            (Some("moi@example.com"), Some(&[])),
        ] {
            let (message, readable) =
                OutgoingMessage::reread(from, recipients, Some(b"corps".to_vec()));
            assert!(!readable, "{from:?} {recipients:?}");
            assert_eq!((message.from.as_str(), message.recipients.len()), ("", 0));
            assert_eq!(message.raw, b"corps");
        }
        let (message, readable) =
            OutgoingMessage::reread(Some("moi@example.com"), Some(&good), None);
        assert!(!readable, "contenu illisible");
        assert!(message.recipients.is_empty() && message.raw.is_empty());
    }

    #[test]
    fn a_send_error_is_logged_without_addresses() {
        for (error, logged) in [
            (
                SendError::Rejected(
                    "permanent error (550): 5.1.1 <bob@example.com>: Recipient address rejected"
                        .into(),
                ),
                "message refusé par le serveur : permanent error (550): 5.1.1 <…>: Recipient address rejected",
            ),
            (
                SendError::Deferred("451 mailto:o'neil@example.com, réessayez".into()),
                "message différé par le serveur : 451 mailto:…, réessayez",
            ),
            (
                SendError::InvalidAddress("bob sans arobase".into()),
                "adresse invalide",
            ),
        ] {
            assert_eq!(error.for_log(), logged);
        }
    }

    #[test]
    fn page_size_is_capped_at_max() {
        assert_eq!(PageSize::new(MAX_PAGE_SIZE + 1), PageSize::MAX);
        assert_eq!(PageSize::new(u32::MAX).get(), MAX_PAGE_SIZE);
        assert_eq!(PageSize::new(MAX_PAGE_SIZE).get(), MAX_PAGE_SIZE);
    }

    /// Trousseau indisponible ou accès refusé (invite de déverrouillage
    /// refusée) : toutes les clés échoueraient de même ; une erreur du
    /// trousseau proprement dite ne vise que sa clé.
    #[test]
    fn some_keyring_errors_concern_every_key() {
        assert!(SecretStoreError::Unavailable("absent".into()).concerns_whole_keyring());
        assert!(SecretStoreError::AccessDenied("refusé".into()).concerns_whole_keyring());
        assert!(!SecretStoreError::Backend("clé abîmée".into()).concerns_whole_keyring());
    }

    #[test]
    fn page_size_keeps_smaller_requests() {
        assert_eq!(PageSize::new(0).get(), 0);
        assert_eq!(PageSize::new(10).get(), 10);
    }

    #[test]
    fn secret_key_for_server() {
        let (Ok(user), Ok(host)) = (Username::parse("alice"), Host::parse("IMAP.example.com"))
        else {
            panic!("valeurs valides refusées");
        };
        assert_eq!(
            SecretKey::for_server(Protocol::Imap, &user, &host).as_str(),
            "imap:alice@imap.example.com"
        );
    }

    #[test]
    fn secret_key_for_account() {
        let Ok(id) = AccountId::new(7) else {
            panic!("id");
        };
        assert_eq!(
            SecretKey::for_account(id, Protocol::Smtp).as_str(),
            "account:7:smtp"
        );
    }

    #[test]
    fn secret_key_for_caldav() {
        let Ok(id) = AccountId::new(7) else {
            panic!("id");
        };
        assert_eq!(SecretKey::for_caldav(id).as_str(), "caldav:7:password");
    }

    #[test]
    fn secret_key_parse_validates() {
        assert!(SecretKey::parse("ok").is_ok());
        assert_eq!(SecretKey::parse(""), Err(SecretKeyError));
        assert_eq!(SecretKey::parse("a\nb"), Err(SecretKeyError));
        assert_eq!(SecretKey::parse(&"a".repeat(1025)), Err(SecretKeyError));
    }

    #[test]
    fn blob_id_is_strict_hex() {
        let ok = "a".repeat(64);
        assert!(BlobId::parse(&ok).is_some());
        for bad in [
            "",
            "A".repeat(64).as_str(),
            "../".repeat(21).as_str(),
            &"a".repeat(63),
        ] {
            assert!(BlobId::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn fetched_body_debug_hides_content() {
        let b = FetchedBody::Full(b"secret".to_vec());
        assert!(!format!("{b:?}").contains("secret"));
    }

    #[test]
    fn outgoing_message_debug_hides_body() {
        let m = OutgoingMessage {
            from: "a@b.c".into(),
            recipients: vec!["d@e.f".into()],
            raw: b"Subject: confidentiel".to_vec(),
        };
        assert!(!format!("{m:?}").contains("confidentiel"));
    }
}
