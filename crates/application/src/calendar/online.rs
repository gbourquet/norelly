//! Agenda en ligne d'un compte mail, synchronisé par CalDAV (ADR-019) :
//! découverte des agendas du serveur ([`OnlineCalendars::discover`]),
//! liaison ([`OnlineCalendars::link`]) et déliaison
//! ([`OnlineCalendars::unlink`]), synchronisation dans les deux sens
//! ([`OnlineCalendars::sync`]) et son planificateur
//! ([`run_calendar_sync_scheduler`]).
//!
//! Les décisions (adresses à essayer, agendas proposés, liens, que tirer,
//! que pousser, qui gagne un conflit, échéances) sont celles du domaine
//! (`norelly_domain::calendar::remote`) ; ce module lit les deux côtés,
//! applique le plan et enregistre son bilan.
//!
//! Le mot de passe est rangé au trousseau sous
//! [`SecretKey::for_caldav`] ; « le même que pour le courrier » le recopie
//! depuis la clé IMAP du compte, sans qu'il passe par l'interface (refusé
//! pour un compte OAuth, dont cette clé garde le jeton). Un hôte qui ne
//! peut pas recevoir le secret sans question (cible SRV hors du domaine
//! de l'adresse, mot de passe du courrier hors du fournisseur connu) est
//! montré à l'utilisateur et ne le reçoit qu'une fois confirmé ; l'hôte
//! confirmé est celui gardé ici, jamais une valeur de l'interface. Un
//! agenda relié est toujours l'un de ceux de la dernière découverte,
//! gardée ici en mémoire quelques minutes au plus : jamais une adresse
//! venue de l'interface. Une seule synchronisation à la fois par compte.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use norelly_domain::account::{Account, AccountId};
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{CalendarId, CalendarName, StoredCalendar};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::remote::scheduling::{
    SeenInboxMessages, ServerScheduling, schedule_agent_for,
};
use norelly_domain::calendar::remote::{
    CalDavService, CalendarSyncAction, CalendarSyncReport, CollectionState, DavCredentials, DavUrl,
    DavUsername, DiscoveryCandidate, ETag, FetchedResource, Href, LinkChoiceError, LocalObject,
    MAX_MULTIGET_HREFS, MAX_READ_TIMEOUTS_PER_SYNC, MAX_SYNC_FETCH_BYTES, ProposedCalendar,
    RemoteCalendarLink, RemoteCalendarSettings, RemoteObjectData, RemoteResource, RemoteService,
    ResourceLink, ResourceState, ScheduleAgent, SecretOrigin, SyncFailure, chosen_calendars,
    confirmation_host, discovery_candidates, discovery_expired, guard_actions, hrefs_to_fetch,
    new_resource_href, next_sync_at, plan_links, plan_sync, proposed_calendars, pulled_object,
    push_agent, read_resource, requires_host_confirmation, server_copy, srv_lookup_wanted,
    srv_server, unchanged_view, view_after_changes,
};
use norelly_domain::calendar::time::Instant;
use norelly_domain::credentials::Secret;
use norelly_domain::discovery::SrvService;
use norelly_domain::endpoint::Host;
use norelly_domain::endpoint::Protocol;
use norelly_domain::ports::{
    CalDavClient, CalDavError, CalendarCodec, CalendarQuery, CalendarStore, CalendarSyncRecord,
    CalendarSyncStore, CalendarSyncStoreError, SecretKey, SecretStore, SecretStoreError,
    ServerSchedulingStore, SrvResolver, StoreError,
};

use super::invitations::INVITATION_READ_TIMEOUT;
use super::scheduling::{ProcessServerInbox, RefreshServerScheduling};
use super::{ReadTimedOut, read_off_runtime};
use tokio::sync::{Mutex, Notify};

use super::availability::RemoteAccess;

#[cfg(test)]
mod tests;

/// ETag retenue quand le serveur n'en rend pas après une écriture : elle
/// ne correspond à aucune version, l'objet sera relu à la synchronisation
/// suivante.
const UNKNOWN_ETAG: &str = "\"norelly-inconnue\"";

fn unknown_etag() -> ETag {
    ETag::parse(UNKNOWN_ETAG).unwrap_or_else(|| unreachable!("ETag constante"))
}

/// Délai maximal de la lecture d'un objet du serveur (contenu hostile) ;
/// au-delà, il est laissé de côté.
pub const OBJECT_READ_TIMEOUT: Duration = INVITATION_READ_TIMEOUT;

/// Dernière modification faite ici (secondes Unix) de chaque agenda
/// modifié depuis le démarrage.
pub type LocalChanges = HashMap<CalendarId, i64>;

/// Mot de passe de l'agenda en ligne.
#[derive(Debug, Clone)]
pub enum PasswordChoice {
    /// Celui du courrier : recopié depuis le trousseau, jamais montré.
    SameAsMail,
    /// Mot de passe d'application saisi.
    Typed(Secret),
}

/// Compte dont l'agenda en ligne est cherché.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnlineAccount {
    pub id: AccountId,
    /// Adresse mail : son domaine décide des hôtes qui reçoivent le secret
    /// sans question.
    pub address: EmailAddress,
    /// Connexion par le fournisseur (OAuth) : le trousseau garde un jeton,
    /// pas un mot de passe.
    pub oauth: bool,
}

impl OnlineAccount {
    #[must_use]
    pub fn of(account: &Account) -> Self {
        Self {
            id: account.id(),
            address: account.address().clone(),
            oauth: account.oauth_provider().is_some(),
        }
    }
}

/// Étape de la découverte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryStep {
    /// Agendas trouvés, à choisir.
    Calendars(Vec<ProposedCalendar>),
    /// L'hôte `host` demande le mot de passe ; il ne l'a pas reçu et ne
    /// le recevra qu'une fois confirmé par l'utilisateur
    /// ([`OnlineCalendars::confirm_host`]). `step` identifie cette étape :
    /// la réponse de l'utilisateur doit le rendre tel quel.
    ConfirmHost { host: String, step: u64 },
}

/// Échec de la découverte, de la liaison ou de la déliaison.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OnlineCalendarError {
    /// « Le même que pour le courrier », mais le trousseau n'a pas de mot
    /// de passe pour le courrier de ce compte.
    #[error("mot de passe du courrier indisponible")]
    MailPasswordUnavailable,
    /// « Le même que pour le courrier » pour un compte connecté par son
    /// fournisseur (OAuth) : son trousseau garde un jeton, qui ne part
    /// jamais vers un serveur d'agenda.
    #[error("compte connecté par son fournisseur : pas de mot de passe du courrier")]
    MailPasswordOAuth,
    /// Liaison demandée sans découverte réussie pour ce compte.
    #[error("aucune découverte en cours")]
    NoDiscovery,
    /// L'hôte confirmé ou écarté par l'interface n'est pas celui que la
    /// découverte en cours attend : rien n'est envoyé, rien n'est changé.
    #[error("hôte à confirmer différent")]
    HostChanged,
    #[error(transparent)]
    Choice(#[from] LinkChoiceError),
    #[error(transparent)]
    Server(#[from] CalDavError),
    #[error(transparent)]
    Link(#[from] CalendarSyncStoreError),
    #[error(transparent)]
    Keyring(#[from] SecretStoreError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Échec d'une synchronisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarSyncError {
    /// Le compte n'a pas d'agenda en ligne.
    NotLinked,
    /// Échec enregistré comme dernière synchronisation.
    Failed(SyncFailure),
}

/// Code d'échec d'une erreur du serveur.
#[must_use]
pub fn failure_of(error: &CalDavError) -> SyncFailure {
    match error {
        CalDavError::Unauthorized => SyncFailure::Unauthorized,
        CalDavError::Network(_) | CalDavError::Timeout => SyncFailure::Network,
        CalDavError::Certificate(_) => SyncFailure::Certificate,
        CalDavError::NotFound | CalDavError::NoCalendar => SyncFailure::NotFound,
        CalDavError::TooLarge => SyncFailure::TooLarge,
        CalDavError::Server(_) => SyncFailure::Server,
        CalDavError::Protocol(_)
        | CalDavError::PreconditionFailed
        | CalDavError::InvalidSyncToken => SyncFailure::Protocol,
    }
}

/// Découverte en cours d'un compte, gardée [`DISCOVERY_TTL_SECONDS`](norelly_domain::calendar::remote::DISCOVERY_TTL_SECONDS) au
/// plus après sa dernière étape ([`discovery_expired`]).
#[derive(Debug)]
struct Discovery {
    /// Dernière étape (secondes Unix).
    at: i64,
    /// Numéro de la recherche : une étape lente d'une recherche remplacée,
    /// oubliée ou échue n'est jamais remise par-dessus une autre.
    generation: u64,
    username: DavUsername,
    password: Secret,
    state: DiscoveryState,
}

#[derive(Debug)]
enum DiscoveryState {
    /// Le mot de passe du courrier est en cours de lecture au trousseau :
    /// [`Discovery::password`] est vide et ne sert jamais (ni requête, ni
    /// confirmation, ni liaison avant la fin de la lecture).
    ReadingSecret,
    /// Une étape est en cours : ni confirmation, ni refus, ni liaison
    /// jusqu'à sa fin.
    Exploring,
    /// Hôte à confirmer : la première des adresses restantes ; `step`
    /// identifie cette étape ([`DiscoveryStep::ConfirmHost`]).
    Pending { exploration: Exploration, step: u64 },
    /// Agendas trouvés, en attente de liaison.
    Found {
        settings: RemoteCalendarSettings,
        proposed: Vec<ProposedCalendar>,
    },
}

/// Réponse de l'utilisateur à l'hôte montré.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostDecision {
    /// « Envoyer le mot de passe à ce serveur ».
    Send,
    /// « Ne pas envoyer » : l'hôte est écarté pour toute la découverte.
    Skip,
}

/// Adresses qu'il reste à essayer et ce qui décide des hôtes à confirmer.
#[derive(Debug)]
struct Exploration {
    remaining: VecDeque<DiscoveryCandidate>,
    /// Serveur saisi (ou proposé) dans le formulaire.
    server: DavUrl,
    mail_domain: Host,
    reuses_mail_password: bool,
    /// Origines confirmées par l'utilisateur.
    confirmed: Vec<DavUrl>,
    /// Origines écartées par l'utilisateur : plus jamais contactées pendant
    /// cette découverte.
    declined: Vec<DavUrl>,
    /// Le plus parlant des échecs rencontrés.
    worst: CalDavError,
}

impl Exploration {
    /// Retient l'échec `e` s'il est plus parlant que les précédents.
    fn failed(&mut self, e: CalDavError) {
        let keep = matches!(self.worst, CalDavError::NoCalendar | CalDavError::NotFound)
            || matches!(e, CalDavError::Certificate(_));
        if keep && !matches!(self.worst, CalDavError::Certificate(_)) {
            self.worst = e;
        }
    }

    /// Le secret ne part vers `candidate` qu'une fois son hôte confirmé.
    fn needs_confirmation(&self, candidate: &DiscoveryCandidate) -> bool {
        !self.confirmed.iter().any(|c| c.same_origin(&candidate.url))
            && requires_host_confirmation(
                candidate,
                &self.server,
                &self.mail_domain,
                self.reuses_mail_password,
            )
    }

    /// L'utilisateur a écarté l'origine de `candidate`.
    fn is_declined(&self, candidate: &DiscoveryCandidate) -> bool {
        self.declined.iter().any(|d| d.same_origin(&candidate.url))
    }
}

/// Oublie les découvertes échues à `now`, pour tous les comptes.
fn purge_expired(discoveries: &mut HashMap<AccountId, Discovery>, now: Instant) {
    discoveries.retain(|_, d| !discovery_expired(d.at, now.unix_seconds()));
}

/// Fin d'une exploration.
enum Explored {
    Found(DavUrl, CalDavService),
    Confirm(Exploration),
    /// La découverte n'est plus celle du compte (oubliée, remplacée ou
    /// échue) : rien de plus n'a été envoyé.
    Abandoned,
}

/// Issue d'une écriture du plan.
enum Step {
    Done,
    /// Remise à la prochaine synchronisation (objet changé entre-temps,
    /// écriture refusée…).
    Skipped,
}

/// Ordre d'application : suppressions ici d'abord, puis reprises, puis
/// écritures sur le serveur.
fn rank(action: &CalendarSyncAction) -> u8 {
    match action {
        CalendarSyncAction::DeleteLocal { .. } => 0,
        CalendarSyncAction::PullUpdate { .. } => 1,
        CalendarSyncAction::PullCreate { .. } => 2,
        CalendarSyncAction::Link { .. }
        | CalendarSyncAction::Refresh { .. }
        | CalendarSyncAction::Ignore { .. }
        | CalendarSyncAction::Forget { .. }
        | CalendarSyncAction::Defer { .. } => 3,
        CalendarSyncAction::PushUpdate { .. } => 4,
        CalendarSyncAction::PushCreate { .. } => 5,
        CalendarSyncAction::DeleteRemote { .. } => 6,
    }
}

/// Erreur du serveur pendant une écriture : un objet changé ou disparu
/// entre-temps, ou une écriture refusée, est remis à plus tard ; le reste
/// arrête tout.
fn remote_step(error: CalDavError) -> Result<Step, SyncFailure> {
    match error {
        CalDavError::PreconditionFailed | CalDavError::NotFound | CalDavError::Unauthorized => {
            Ok(Step::Skipped)
        }
        CalDavError::Server(code) if (400..500).contains(&code) => Ok(Step::Skipped),
        other => Err(failure_of(&other)),
    }
}

fn storage<E>(_: E) -> SyncFailure {
    SyncFailure::Storage
}

/// L'adresse `url`, relue en base, peut recevoir le secret du compte
/// `account` (origine `origin` de ses réglages) ; sinon elle est signalée
/// (sans l'adresse ni le serveur) et sautée.
pub(crate) fn allowed(
    origin: &SecretOrigin,
    url: &DavUrl,
    account: AccountId,
    what: &'static str,
) -> bool {
    let allowed = origin.allows(url);
    if !allowed {
        tracing::warn!(
            account = account.get(),
            what,
            "agenda en ligne : adresse hors de l'origine du compte, ignorée"
        );
    }
    allowed
}

/// Agenda en ligne des comptes : client CalDAV, stockage de l'agenda et
/// du suivi, trousseau, résolveur SRV, traducteur iCalendar.
#[derive(Debug)]
pub struct OnlineCalendars<C, S, K, R, X> {
    pub client: C,
    pub store: S,
    pub secrets: K,
    pub srv: R,
    /// Traducteur iCalendar, partagé avec les lectures faites hors du
    /// runtime async.
    pub codec: Arc<X>,
    scheduling: Option<ServerSchedulingSupport>,
    discoveries: StdMutex<HashMap<AccountId, Discovery>>,
    /// Numéro de la prochaine découverte ([`Discovery::generation`]).
    next_generation: AtomicU64,
    running: StdMutex<HashMap<AccountId, Arc<Mutex<()>>>>,
    /// Messages de la boîte de réception d'agenda laissés sur le serveur,
    /// par compte : en mémoire seulement, relus une fois au démarrage.
    inbox_seen: StdMutex<HashMap<AccountId, SeenInboxMessages>>,
    /// Délai de lecture d'un objet du serveur ([`OBJECT_READ_TIMEOUT`]).
    read_timeout: Duration,
    /// Comptes dont le serveur n'a pas annoncé de boîte d'envoi : pas
    /// relu à chaque demande de disponibilités, jusqu'à la prochaine
    /// synchronisation du compte.
    outbox_missing: StdMutex<HashSet<AccountId>>,
}

/// Adresses mail d'un compte (celles sous lesquelles il organise et
/// répond aux réunions).
pub type AccountAddresses =
    Arc<dyn Fn(AccountId) -> Pin<Box<dyn Future<Output = Vec<EmailAddress>> + Send>> + Send + Sync>;

/// Invitations envoyées par le serveur (RFC 6638) : adresses des comptes
/// et traducteur des messages de la boîte de réception d'agenda, lus
/// hors du runtime.
#[derive(Clone)]
pub struct ServerSchedulingSupport {
    pub addresses: AccountAddresses,
    pub codec: Arc<dyn CalendarCodec>,
}

impl fmt::Debug for ServerSchedulingSupport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerSchedulingSupport")
            .finish_non_exhaustive()
    }
}

impl<C, S, K, R, X> OnlineCalendars<C, S, K, R, X> {
    #[must_use]
    pub fn new(client: C, store: S, secrets: K, srv: R, codec: X) -> Self {
        Self {
            client,
            store,
            secrets,
            srv,
            codec: Arc::new(codec),
            scheduling: None,
            discoveries: StdMutex::new(HashMap::new()),
            next_generation: AtomicU64::new(0),
            running: StdMutex::new(HashMap::new()),
            inbox_seen: StdMutex::new(HashMap::new()),
            read_timeout: OBJECT_READ_TIMEOUT,
            outbox_missing: StdMutex::new(HashSet::new()),
        }
    }

    /// Délai de lecture d'un objet du serveur raccourci (tests).
    #[cfg(test)]
    #[must_use]
    fn with_read_timeout(mut self, timeout: Duration) -> Self {
        self.read_timeout = timeout;
        self
    }

    /// Chaque synchronisation lit aussi l'envoi des invitations annoncé par
    /// le serveur, écrit les réunions en conséquence et traite la boîte de
    /// réception d'agenda ; sans cela, Norelly envoie toujours les
    /// invitations par mail.
    #[must_use]
    pub fn with_server_scheduling(mut self, support: ServerSchedulingSupport) -> Self {
        self.scheduling = Some(support);
        self
    }

    /// Une synchronisation, une liaison ou une déliaison du compte est en
    /// cours (le verrou de synchronisation du compte est pris).
    #[must_use]
    pub fn is_syncing(&self, account: AccountId) -> bool {
        self.guard(account).try_lock().is_err()
    }

    /// L'absence de boîte d'envoi du compte est constatée (`missing`) ou
    /// oubliée.
    fn note_outbox_missing(&self, account: AccountId, missing: bool) {
        let mut set = self
            .outbox_missing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if missing {
            set.insert(account);
        } else {
            set.remove(&account);
        }
    }

    fn outbox_known_missing(&self, account: AccountId) -> bool {
        self.outbox_missing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&account)
    }

    /// Verrou de synchronisation du compte.
    fn guard(&self, account: AccountId) -> Arc<Mutex<()>> {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(running.entry(account).or_default())
    }
}

impl<C, S, K, R, X> OnlineCalendars<C, S, K, R, X>
where
    C: CalDavClient,
    S: CalendarSyncStore + CalendarStore + CalendarQuery + ServerSchedulingStore,
    K: SecretStore,
    R: SrvResolver,
    X: CalendarCodec + 'static,
{
    /// Agendas proposés par le serveur `server` (adresse saisie ou déduite
    /// du compte) pour l'identifiant `username`, à l'heure `now`. Depuis
    /// une racine qui n'est pas le serveur d'un fournisseur connu
    /// ([`srv_lookup_wanted`]), l'enregistrement SRV `_caldavs._tcp` du
    /// domaine est cherché ; les adresses à essayer
    /// ([`discovery_candidates`] : fournisseur connu, cible SRV, serveur
    /// saisi) le sont dans l'ordre. Un hôte qui ne peut pas recevoir le
    /// secret sans question ([`requires_host_confirmation`]) est seulement
    /// sondé, sans identifiants : s'il répond, la découverte s'arrête sur
    /// [`DiscoveryStep::ConfirmHost`] et reprend par [`Self::confirm_host`]
    /// ou [`Self::skip_host`]. La découverte est gardée jusqu'à la
    /// liaison, [`DISCOVERY_TTL_SECONDS`](norelly_domain::calendar::remote::DISCOVERY_TTL_SECONDS) au plus après sa dernière étape ;
    /// une nouvelle découverte du compte remplace la précédente (une étape
    /// encore en cours de l'ancienne n'aboutit plus). Les découvertes
    /// échues des autres comptes sont oubliées au passage.
    pub async fn discover(
        &self,
        account: &OnlineAccount,
        server: &DavUrl,
        username: &DavUsername,
        password: PasswordChoice,
        now: Instant,
    ) -> Result<DiscoveryStep, OnlineCalendarError> {
        self.forget_discovery(account.id);
        self.purge_expired_discoveries(now);
        let reuses_mail_password = matches!(password, PasswordChoice::SameAsMail);
        let (typed, state) = match password {
            PasswordChoice::Typed(secret) => (secret, DiscoveryState::Exploring),
            // Le trousseau d'un compte OAuth garde son jeton de
            // rafraîchissement sous la clé du courrier : il ne part jamais.
            PasswordChoice::SameAsMail if account.oauth => {
                return Err(OnlineCalendarError::MailPasswordOAuth);
            }
            PasswordChoice::SameAsMail => {
                (Secret::new(String::new()), DiscoveryState::ReadingSecret)
            }
        };
        // Découverte retenue avant toute attente : un oubli, une purge ou
        // une nouvelle recherche pendant la lecture du trousseau l'emporte.
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        self.lock_discoveries().insert(
            account.id,
            Discovery {
                at: now.unix_seconds(),
                generation,
                username: username.clone(),
                password: typed.clone(),
                state,
            },
        );
        let password = if reuses_mail_password {
            self.read_mail_password(account.id, generation).await?
        } else {
            typed
        };
        let srv = if srv_lookup_wanted(server) {
            // Un enregistrement SRV illisible n'empêche pas d'essayer le
            // domaine lui-même.
            self.srv
                .lookup(SrvService::Caldavs, server.host())
                .await
                .ok()
                .and_then(|records| srv_server(&records))
        } else {
            None
        };
        let exploration = Exploration {
            remaining: discovery_candidates(server, srv.as_ref()).into(),
            server: server.clone(),
            mail_domain: account.address.domain().clone(),
            reuses_mail_password,
            confirmed: Vec::new(),
            declined: Vec::new(),
            worst: CalDavError::NoCalendar,
        };
        let credentials = DavCredentials {
            username: username.clone(),
            password,
        };
        self.advance(account.id, generation, &credentials, exploration, now)
            .await
    }

    /// Lit le mot de passe du courrier pour la découverte `generation` du
    /// compte, retenue dans l'état « secret en lecture ». Il ne lui est
    /// remis (état « en cours ») que si elle est toujours celle du compte
    /// et attend toujours cette lecture ; sinon (oubliée, purgée ou
    /// remplacée pendant l'attente) le secret lu est oublié et
    /// `NoDiscovery` rendu. Lecture en échec ou sans mot de passe : la
    /// découverte est retirée.
    async fn read_mail_password(
        &self,
        account: AccountId,
        generation: u64,
    ) -> Result<Secret, OnlineCalendarError> {
        let read = self
            .secrets
            .get(&SecretKey::for_account(account, Protocol::Imap))
            .await;
        let mut discoveries = self.lock_discoveries();
        let Some(discovery) = discoveries.get_mut(&account).filter(|d| {
            d.generation == generation && matches!(d.state, DiscoveryState::ReadingSecret)
        }) else {
            return Err(OnlineCalendarError::NoDiscovery);
        };
        match read {
            Ok(Some(password)) => {
                discovery.password = password.clone();
                discovery.state = DiscoveryState::Exploring;
                Ok(password)
            }
            Ok(None) => {
                discoveries.remove(&account);
                Err(OnlineCalendarError::MailPasswordUnavailable)
            }
            Err(e) => {
                discoveries.remove(&account);
                Err(e.into())
            }
        }
    }

    /// L'utilisateur confirme l'hôte `shown` que la découverte en cours du
    /// compte lui a montré à l'étape `step` ([`DiscoveryStep::ConfirmHost`]) :
    /// cet hôte, tel que Rust l'a gardé, reçoit le mot de passe et la
    /// découverte continue. `shown` n'est jamais une adresse : il est
    /// seulement comparé à l'hôte gardé, et la confirmation refusée sans
    /// effet ([`OnlineCalendarError::HostChanged`]) s'il diffère ou si
    /// `step` n'est pas l'étape en attente (réponse en retard d'une
    /// recherche précédente). `NoDiscovery`
    /// sans hôte à confirmer (découverte échue, oubliée, déjà aboutie ou
    /// dont une étape est en cours) : rien n'est envoyé ni retiré.
    pub async fn confirm_host(
        &self,
        account: AccountId,
        step: u64,
        shown: &str,
        now: Instant,
    ) -> Result<DiscoveryStep, OnlineCalendarError> {
        self.resume(account, step, shown, HostDecision::Send, now)
            .await
    }

    /// L'utilisateur refuse d'envoyer le mot de passe à l'hôte `shown`
    /// (« Ne pas envoyer ») : cette origine est écartée pour toute la
    /// découverte, jamais recontactée, et l'exploration continue avec
    /// l'adresse suivante. Mêmes contrôles que [`Self::confirm_host`].
    pub async fn skip_host(
        &self,
        account: AccountId,
        step: u64,
        shown: &str,
        now: Instant,
    ) -> Result<DiscoveryStep, OnlineCalendarError> {
        self.resume(account, step, shown, HostDecision::Skip, now)
            .await
    }

    /// Reprend la découverte arrêtée devant un hôte à confirmer, selon la
    /// réponse `decision` de l'utilisateur à l'hôte `shown`.
    async fn resume(
        &self,
        account: AccountId,
        step: u64,
        shown: &str,
        decision: HostDecision,
        now: Instant,
    ) -> Result<DiscoveryStep, OnlineCalendarError> {
        let (generation, credentials, exploration) = {
            let mut discoveries = self.lock_discoveries();
            purge_expired(&mut discoveries, now);
            let discovery = discoveries
                .get_mut(&account)
                .ok_or(OnlineCalendarError::NoDiscovery)?;
            let (mut exploration, pending_step) =
                match std::mem::replace(&mut discovery.state, DiscoveryState::Exploring) {
                    DiscoveryState::Pending { exploration, step } => (exploration, step),
                    other => {
                        discovery.state = other;
                        return Err(OnlineCalendarError::NoDiscovery);
                    }
                };
            let front = exploration.remaining.front().map(|c| c.url.clone());
            let Some(front) =
                front.filter(|url| step == pending_step && confirmation_host(url) == shown)
            else {
                let changed = !exploration.remaining.is_empty();
                discovery.state = DiscoveryState::Pending {
                    exploration,
                    step: pending_step,
                };
                return Err(if changed {
                    OnlineCalendarError::HostChanged
                } else {
                    OnlineCalendarError::NoDiscovery
                });
            };
            match decision {
                HostDecision::Send => exploration.confirmed.push(front),
                HostDecision::Skip => exploration.declined.push(front),
            }
            discovery.at = now.unix_seconds();
            let credentials = DavCredentials {
                username: discovery.username.clone(),
                password: discovery.password.clone(),
            };
            (discovery.generation, credentials, exploration)
        };
        self.advance(account, generation, &credentials, exploration, now)
            .await
    }

    /// Oublie la découverte en cours du compte, mot de passe compris
    /// (fenêtre fermée) ; une étape encore en cours n'aboutit plus.
    pub fn forget_discovery(&self, account: AccountId) {
        self.lock_discoveries().remove(&account);
    }

    /// Oublie les découvertes échues à `now`, mot de passe compris, pour
    /// tous les comptes (appelé par le planificateur et à chaque
    /// découverte : une fenêtre restée ouverte ne garde pas le secret).
    pub fn purge_expired_discoveries(&self, now: Instant) {
        purge_expired(&mut self.lock_discoveries(), now);
    }

    /// La découverte `generation` est toujours celle du compte et poursuit
    /// une étape.
    fn is_current(&self, account: AccountId, generation: u64) -> bool {
        self.lock_discoveries().get(&account).is_some_and(|d| {
            d.generation == generation && matches!(d.state, DiscoveryState::Exploring)
        })
    }

    fn lock_discoveries(&self) -> std::sync::MutexGuard<'_, HashMap<AccountId, Discovery>> {
        self.discoveries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Poursuit l'exploration de la découverte `generation` du compte ;
    /// son issue n'est retenue que si cette découverte est toujours celle
    /// du compte et attend cette étape (sinon `NoDiscovery` : remplacée,
    /// oubliée ou échue entre-temps). Elle est gardée si elle aboutit ou
    /// attend une confirmation ; un échec l'oublie, mot de passe compris.
    async fn advance(
        &self,
        account: AccountId,
        generation: u64,
        credentials: &DavCredentials,
        exploration: Exploration,
        now: Instant,
    ) -> Result<DiscoveryStep, OnlineCalendarError> {
        let explored = self
            .explore(account, generation, exploration, credentials)
            .await;
        let mut discoveries = self.lock_discoveries();
        let Some(discovery) = discoveries
            .get_mut(&account)
            .filter(|d| d.generation == generation && matches!(d.state, DiscoveryState::Exploring))
        else {
            return Err(OnlineCalendarError::NoDiscovery);
        };
        let (state, step) = match explored {
            // Inatteignable : la découverte vient d'être vérifiée, et un
            // numéro n'est jamais réutilisé.
            Ok(Explored::Abandoned) => return Err(OnlineCalendarError::NoDiscovery),
            Err(e) => {
                discoveries.remove(&account);
                return Err(e.into());
            }
            Ok(Explored::Found(start, service)) => {
                let proposed = proposed_calendars(&service);
                let settings = RemoteCalendarSettings::new(
                    RemoteService::CalDav,
                    start,
                    discovery.username.clone(),
                );
                (
                    DiscoveryState::Found {
                        settings,
                        proposed: proposed.clone(),
                    },
                    DiscoveryStep::Calendars(proposed),
                )
            }
            Ok(Explored::Confirm(exploration)) => {
                let host = exploration
                    .remaining
                    .front()
                    .map(|c| confirmation_host(&c.url))
                    .unwrap_or_default();
                // Identifiant propre à cette étape : une réponse à une
                // étape précédente, même sur le même hôte, n'y correspond
                // pas.
                let step = self.next_generation.fetch_add(1, Ordering::Relaxed);
                (
                    DiscoveryState::Pending { exploration, step },
                    DiscoveryStep::ConfirmHost { host, step },
                )
            }
        };
        discovery.state = state;
        discovery.at = now.unix_seconds();
        Ok(step)
    }

    /// Essaie les adresses restantes dans l'ordre, sauf celles d'une
    /// origine écartée par l'utilisateur. Un hôte à confirmer est sondé
    /// sans identifiants : s'il répond, l'exploration s'arrête devant lui.
    /// Refus (`401` ou `403`, `Unauthorized`) d'une adresse qui n'est pas
    /// à confirmer : arrêt, même reçu avant tout envoi du secret ; autre
    /// échec (`404`, `5xx`, réponse sans agenda) : adresse suivante, le plus parlant
    /// des échecs est rendu. Avant chaque requête, la découverte
    /// `generation` doit être toujours celle du compte : sinon (fenêtre
    /// fermée, recherche relancée, échéance), l'exploration s'arrête sans
    /// rien envoyer.
    async fn explore(
        &self,
        account: AccountId,
        generation: u64,
        mut exploration: Exploration,
        credentials: &DavCredentials,
    ) -> Result<Explored, CalDavError> {
        while let Some(candidate) = exploration.remaining.front().cloned() {
            if exploration.is_declined(&candidate) {
                exploration.remaining.pop_front();
                continue;
            }
            if !self.is_current(account, generation) {
                return Ok(Explored::Abandoned);
            }
            let origin = SecretOrigin::of(&candidate.url);
            if exploration.needs_confirmation(&candidate) {
                match self.client.probe(&candidate.url, &origin).await {
                    Ok(()) => return Ok(Explored::Confirm(exploration)),
                    // Identifiants demandés autrement qu'en HTTP Basic :
                    // ce n'est pas un refus du mot de passe.
                    Err(CalDavError::Unauthorized) => {}
                    Err(e) => exploration.failed(e),
                }
                exploration.remaining.pop_front();
                continue;
            }
            exploration.remaining.pop_front();
            match self
                .client
                .discover(&candidate.url, &origin, credentials)
                .await
            {
                Ok(service) => return Ok(Explored::Found(candidate.url, service)),
                Err(CalDavError::Unauthorized) => return Err(CalDavError::Unauthorized),
                Err(e) => exploration.failed(e),
            }
        }
        Err(match exploration.worst {
            CalDavError::NotFound => CalDavError::NoCalendar,
            other => other,
        })
    }

    /// Relie les agendas `chosen` (adresses parmi celles de la dernière
    /// découverte du compte, encore valable à `now`) : l'agenda par défaut
    /// à l'agenda principal du compte, les autres à de nouveaux agendas
    /// (nom du serveur, ou `fallback`). Sous le verrou de synchronisation
    /// du compte (qui sérialise liaisons, déliaisons et synchronisations),
    /// un compte déjà relié est refusé (`AlreadyLinked`) avant tout accès
    /// au trousseau : le secret en service n'est jamais remplacé par celui
    /// d'une autre découverte. Sinon le mot de passe est rangé au trousseau
    /// d'abord ; la liaison refusée, il en est effacé, sauf si le compte se
    /// trouve relié avec exactement les réglages de cette liaison
    /// (enregistrée avant l'erreur) : l'erreur est rendue, le mot de passe
    /// reste et la découverte reliée est oubliée.
    pub async fn link(
        &self,
        account: AccountId,
        chosen: &[String],
        fallback: &CalendarName,
        now: Instant,
    ) -> Result<Vec<RemoteCalendarLink>, OnlineCalendarError> {
        let guard = self.guard(account);
        let _running = guard.lock().await;
        let (generation, settings, password, chosen) = {
            let mut discoveries = self.lock_discoveries();
            purge_expired(&mut discoveries, now);
            let Some(Discovery {
                generation,
                password,
                state: DiscoveryState::Found { settings, proposed },
                ..
            }) = discoveries.get(&account)
            else {
                return Err(OnlineCalendarError::NoDiscovery);
            };
            (
                *generation,
                settings.clone(),
                password.clone(),
                chosen_calendars(proposed, chosen)?,
            )
        };
        if self.store.settings(account).await?.is_some() {
            return Err(CalendarSyncStoreError::AlreadyLinked.into());
        }
        let existing: Vec<StoredCalendar> = self
            .store
            .calendars()
            .await?
            .into_iter()
            .map(|summary| summary.stored)
            .collect();
        let planned = plan_links(account, &chosen, &existing, fallback);
        let key = SecretKey::for_caldav(account);
        self.secrets.set(&key, &password).await?;
        match self.store.link(account, &settings, &planned).await {
            Ok(links) => {
                self.forget_linked_discovery(account, generation);
                Ok(links)
            }
            Err(e) => {
                // Le compte n'était pas relié (vérifié sous le verrou, qui
                // exclut toute autre liaison) : s'il l'est maintenant avec
                // ces réglages, c'est cette liaison, enregistrée avant
                // l'erreur ; son mot de passe reste. Sinon, le mot de passe
                // rangé n'est celui d'aucune liaison.
                if self.store.settings(account).await == Ok(Some(settings)) {
                    self.forget_linked_discovery(account, generation);
                } else if let Err(forget) = self.secrets.delete(&key).await {
                    tracing::warn!(error = %forget, "agenda en ligne : mot de passe non effacé");
                }
                Err(e.into())
            }
        }
    }

    /// Oublie la découverte `generation` du compte, qui vient d'être
    /// reliée ; une recherche relancée pendant la liaison reste.
    fn forget_linked_discovery(&self, account: AccountId, generation: u64) {
        let mut discoveries = self.lock_discoveries();
        if discoveries
            .get(&account)
            .is_some_and(|d| d.generation == generation)
        {
            discoveries.remove(&account);
        }
    }

    /// Délie l'agenda en ligne du compte : les agendas et leurs événements
    /// restent ici, rien n'est supprimé sur le serveur, le mot de passe est
    /// effacé du trousseau (d'abord : s'il ne peut pas l'être, le lien
    /// reste et la déliaison peut être reprise).
    pub async fn unlink(&self, account: AccountId) -> Result<(), OnlineCalendarError> {
        let guard = self.guard(account);
        let _running = guard.lock().await;
        self.secrets.delete(&SecretKey::for_caldav(account)).await?;
        self.store.unlink(account).await?;
        self.inbox_seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&account);
        self.note_outbox_missing(account, false);
        Ok(())
    }

    /// Comptes à synchroniser à l'heure `now` : jamais synchronisés, ou
    /// dont l'échéance ([`next_sync_at`]) est passée, compte tenu des
    /// modifications locales `changes` de leurs seuls agendas reliés.
    pub async fn due_accounts(&self, now: Instant, changes: &LocalChanges) -> Vec<AccountId> {
        self.next_wakes(changes)
            .await
            .into_iter()
            .filter(|(_, at)| *at <= now.unix_seconds())
            .map(|(account, _)| account)
            .collect()
    }

    /// Échéance de chaque compte relié : une modification locale ne rend
    /// dû que le compte de l'agenda modifié.
    async fn next_wakes(&self, changes: &LocalChanges) -> Vec<(AccountId, i64)> {
        let Ok(accounts) = self.store.linked_accounts().await else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(accounts.len());
        for account in accounts {
            let last = self
                .store
                .last_sync(account)
                .await
                .ok()
                .flatten()
                .map(|r| r.at);
            let local_change = if changes.is_empty() {
                None
            } else {
                self.store
                    .remote_calendars(account)
                    .await
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|link| changes.get(&link.calendar).copied())
                    .max()
            };
            out.push((account, next_sync_at(last, local_change)));
        }
        out
    }

    /// Accès au serveur de l'agenda en ligne du compte, pour demander les
    /// disponibilités des participants : identifiants du trousseau et
    /// boîte d'envoi de l'envoi des invitations (mémorisée, sinon relue
    /// sur le serveur ; son absence constatée vaut jusqu'à la prochaine
    /// synchronisation du compte) ; aucun s'il n'est pas relié ou si le
    /// mot de passe manque.
    pub async fn remote_access(&self, account: AccountId) -> Option<RemoteAccess> {
        let settings = self.store.settings(account).await.ok()??;
        let password = self
            .secrets
            .get(&SecretKey::for_caldav(account))
            .await
            .ok()??;
        let credentials = DavCredentials {
            username: settings.username().clone(),
            password,
        };
        let stored = ServerSchedulingStore::scheduling(&self.store, account)
            .await
            .ok()
            .flatten()
            .and_then(|s| s.outbox().cloned());
        let outbox = match stored {
            Some(outbox) => Some(outbox),
            None if self.outbox_known_missing(account) => None,
            None => self
                .refresh_scheduling(account, &settings, &credentials)
                .await
                .and_then(|s| s.outbox().cloned()),
        };
        // Relue en base : revalidée avant d'y présenter le secret.
        let origin = settings.origin();
        let outbox = outbox.filter(|o| allowed(&origin, o, account, "boîte d'envoi"));
        if outbox.is_none() {
            self.note_outbox_missing(account, true);
        }
        Some(RemoteAccess {
            credentials,
            outbox,
        })
    }

    /// Synchronise les agendas reliés du compte à l'heure `now` ; le bilan
    /// ou l'échec est enregistré. Une synchronisation du même compte en
    /// cours est attendue.
    pub async fn sync(
        &self,
        account: AccountId,
        now: Instant,
    ) -> Result<CalendarSyncReport, CalendarSyncError> {
        let guard = self.guard(account);
        let _running = guard.lock().await;
        // L'envoi annoncé par le serveur est relu ici.
        self.note_outbox_missing(account, false);
        let settings = self
            .store
            .settings(account)
            .await
            .map_err(|_| CalendarSyncError::Failed(SyncFailure::Storage))?
            .ok_or(CalendarSyncError::NotLinked)?;
        let outcome = self.run(account, &settings, now).await;
        let record = CalendarSyncRecord {
            at: now.unix_seconds(),
            outcome,
        };
        if let Err(e) = self.store.record_sync(account, &record).await {
            tracing::warn!(error = %e, "bilan de synchronisation de l'agenda non enregistré");
        }
        outcome.map_err(CalendarSyncError::Failed)
    }

    async fn run(
        &self,
        account: AccountId,
        settings: &RemoteCalendarSettings,
        now: Instant,
    ) -> Result<CalendarSyncReport, SyncFailure> {
        let password = self
            .secrets
            .get(&SecretKey::for_caldav(account))
            .await
            .map_err(|_| SyncFailure::Keyring)?
            .ok_or(SyncFailure::Keyring)?;
        let credentials = DavCredentials {
            username: settings.username().clone(),
            password,
        };
        let links = self
            .store
            .remote_calendars(account)
            .await
            .map_err(storage)?;
        let own = match &self.scheduling {
            Some(support) => (support.addresses)(account).await,
            None => Vec::new(),
        };
        let scheduling = self
            .refresh_scheduling(account, settings, &credentials)
            .await;
        let agent = if own
            .iter()
            .any(|a| schedule_agent_for(a, scheduling.as_ref()) == ScheduleAgent::Server)
        {
            ScheduleAgent::Server
        } else {
            ScheduleAgent::Client
        };
        let mut report = CalendarSyncReport::default();
        // Lectures trop longues de tout le passage, tous agendas confondus.
        let mut timeouts = 0usize;
        let origin = settings.origin();
        for link in &links {
            // Relue en base : revalidée avant d'y présenter le secret.
            if !allowed(&origin, &link.url, account, "agenda relié") {
                report.skipped += 1;
                continue;
            }
            report.add(
                self.sync_calendar(link, &credentials, agent, now, &mut timeouts)
                    .await?,
            );
        }
        if let Some(support) = &self.scheduling
            && !own.is_empty()
        {
            // Une seule synchronisation à la fois par compte : la mémoire
            // du compte est sortie le temps du passage, puis remise.
            let mut seen = self
                .inbox_seen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&account)
                .unwrap_or_default();
            let inbox = ProcessServerInbox {
                client: &self.client,
                calendars: &self.store,
                codec: Arc::clone(&support.codec),
            }
            .execute(account, &own, settings, &credentials, &mut seen)
            .await;
            self.inbox_seen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(account, seen);
            match inbox {
                Ok(done) => report.pulled += done.applied,
                Err(_) => {
                    // Détail jamais journalisé : il peut citer le serveur.
                    tracing::warn!(
                        account = account.get(),
                        "boîte de réception d'agenda non traitée"
                    );
                }
            }
        }
        Ok(report)
    }

    /// Envoi des invitations annoncé par le serveur, relu et mémorisé ;
    /// sans réponse, le dernier mémorisé.
    async fn refresh_scheduling(
        &self,
        account: AccountId,
        settings: &RemoteCalendarSettings,
        credentials: &DavCredentials,
    ) -> Option<ServerScheduling> {
        let refreshed = RefreshServerScheduling {
            client: &self.client,
            store: &self.store,
        }
        .execute(account, settings, credentials)
        .await;
        match refreshed {
            Ok(found) => Some(found),
            Err(_) => {
                tracing::warn!(
                    account = account.get(),
                    "envoi des invitations par le serveur non relu"
                );
                ServerSchedulingStore::scheduling(&self.store, account)
                    .await
                    .ok()
                    .flatten()
            }
        }
    }

    /// Vue du serveur pour l'agenda `link` : ressources, liste sûre pour
    /// des suppressions, état à retenir après la synchronisation.
    async fn remote_view(
        &self,
        link: &RemoteCalendarLink,
        credentials: &DavCredentials,
        known: &[ResourceLink],
    ) -> Result<(Vec<RemoteResource>, bool, CollectionState), SyncFailure> {
        let state = self
            .client
            .collection_state(&link.url, credentials)
            .await
            .map_err(|e| failure_of(&e))?;
        let synced = link.state != CollectionState::default();
        // Étiquette inchangée : le serveur n'a rien changé.
        if synced && state.ctag.is_some() && state.ctag == link.state.ctag {
            return Ok((unchanged_view(known), true, state));
        }
        if synced
            && link.supports_sync
            && let Some(token) = &link.state.sync_token
        {
            match self.client.changes(&link.url, credentials, token).await {
                Ok(changes) => {
                    let view = view_after_changes(known, &changes);
                    let next = CollectionState {
                        ctag: state.ctag,
                        sync_token: changes.token.clone().or(state.sync_token),
                    };
                    return Ok((view, changes.omitted == 0, next));
                }
                // Jeton refusé : liste complète.
                Err(CalDavError::InvalidSyncToken) => {}
                Err(e) => return Err(failure_of(&e)),
            }
        }
        let listing = self
            .client
            .list(&link.url, credentials)
            .await
            .map_err(|e| failure_of(&e))?;
        let complete = listing.omitted == 0 && !listing.entries.is_empty();
        Ok((listing.entries, complete, state))
    }

    /// Objets du serveur nouveaux ou changés, téléchargés et lus, dans la
    /// limite de [`MAX_SYNC_FETCH_BYTES`] et des lectures trop longues
    /// encore tolérées pendant ce passage (`timeouts`, compté sur toute la
    /// synchronisation du compte jusqu'à [`MAX_READ_TIMEOUTS_PER_SYNC`]) ;
    /// les autres sont remis à plus tard (renvoyés à part), jamais
    /// supprimés.
    async fn fetch(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        known: &[ResourceLink],
        remote: &[RemoteResource],
        timeouts: &mut usize,
    ) -> Result<(Vec<FetchedResource>, Vec<Href>), SyncFailure> {
        let wanted = hrefs_to_fetch(known, remote);
        let mut fetched = Vec::with_capacity(wanted.len());
        let mut postponed = Vec::new();
        let mut total = 0usize;
        for chunk in wanted.chunks(MAX_MULTIGET_HREFS) {
            if total >= MAX_SYNC_FETCH_BYTES || *timeouts >= MAX_READ_TIMEOUTS_PER_SYNC {
                postponed.extend_from_slice(chunk);
                continue;
            }
            let objects = self
                .client
                .fetch(calendar, credentials, chunk)
                .await
                .map_err(|e| failure_of(&e))?;
            for data in objects {
                if *timeouts >= MAX_READ_TIMEOUTS_PER_SYNC {
                    postponed.push(data.href);
                    continue;
                }
                total = total.saturating_add(data.data.len());
                let decoded = self.decode(&data).await.unwrap_or_else(|ReadTimedOut| {
                    *timeouts += 1;
                    None
                });
                fetched.push(read_resource(&data, decoded));
            }
        }
        Ok((fetched, postponed))
    }

    /// Objet du serveur lu hors du runtime async, en au plus
    /// [`OBJECT_READ_TIMEOUT`] ; illisible : `None` (laissé de côté) ;
    /// trop long à lire : [`ReadTimedOut`] (laissé de côté aussi, la
    /// lecture abandonnée finissant seule).
    async fn decode(
        &self,
        data: &RemoteObjectData,
    ) -> Result<Option<DecodedCalendar>, ReadTimedOut> {
        let codec = Arc::clone(&self.codec);
        let bytes = data.data.clone().into_bytes();
        read_off_runtime(self.read_timeout, "objet de l'agenda en ligne", move || {
            codec.decode(&bytes).ok()
        })
        .await
    }

    async fn sync_calendar(
        &self,
        link: &RemoteCalendarLink,
        credentials: &DavCredentials,
        agent: ScheduleAgent,
        now: Instant,
        timeouts: &mut usize,
    ) -> Result<CalendarSyncReport, SyncFailure> {
        let calendar = link.calendar;
        let known = self.store.resources(calendar).await.map_err(storage)?;
        let local = self.store.local_objects(calendar).await.map_err(storage)?;
        let (remote, complete, next) = self.remote_view(link, credentials, &known).await?;
        let (fetched, postponed) = self
            .fetch(&link.url, credentials, &known, &remote, timeouts)
            .await?;
        let plan = plan_sync(
            &known,
            &local,
            &remote,
            &fetched,
            &postponed,
            now.unix_seconds(),
        );
        let mut plan = guard_actions(plan, &known, &link.url, complete, link.writable);
        plan.sort_by_key(rank);
        let mut report = CalendarSyncReport::default();
        // L'état du serveur n'est retenu que si tout est réglé : une
        // ressource remise à plus tard doit être revue.
        let mut settled = postponed.is_empty();
        for action in &plan {
            if matches!(action, CalendarSyncAction::Defer { .. }) {
                settled = false;
            }
            match self.apply(link, credentials, agent, action, now).await? {
                Step::Done => report.count(action),
                Step::Skipped => {
                    settled = false;
                    report.skipped += 1;
                }
            }
        }
        if settled {
            self.store
                .save_collection_state(calendar, &next)
                .await
                .map_err(storage)?;
        }
        Ok(report)
    }

    async fn save(&self, calendar: CalendarId, link: ResourceLink) -> Result<Step, SyncFailure> {
        self.store
            .save_resource(calendar, &link)
            .await
            .map_err(storage)?;
        Ok(Step::Done)
    }

    /// Ressource reliée à l'objet local `local` tel qu'il est.
    async fn link_to(
        &self,
        calendar: CalendarId,
        href: Href,
        etag: ETag,
        local: &LocalObject,
    ) -> Result<Step, SyncFailure> {
        self.save(
            calendar,
            ResourceLink {
                href,
                etag,
                uid: Some(local.object.uid().to_owned()),
                state: ResourceState::Linked,
                synced_revision: local.revision,
            },
        )
        .await
    }

    /// Texte iCalendar d'un objet local écrit sur le serveur.
    fn encode(
        &self,
        agent: ScheduleAgent,
        local: &LocalObject,
        now: Instant,
    ) -> Result<String, SyncFailure> {
        let bytes = self
            .codec
            .encode_resource(&server_copy(&local.object), now, agent)
            .map_err(storage)?;
        String::from_utf8(bytes).map_err(storage)
    }

    async fn apply(
        &self,
        link: &RemoteCalendarLink,
        credentials: &DavCredentials,
        agent: ScheduleAgent,
        action: &CalendarSyncAction,
        now: Instant,
    ) -> Result<Step, SyncFailure> {
        let calendar = link.calendar;
        let url = &link.url;
        match action {
            CalendarSyncAction::PullCreate { resource } => {
                let Some(object) = &resource.object else {
                    return Ok(Step::Skipped);
                };
                let object = pulled_object(object, None);
                let written = self
                    .store
                    .pull(calendar, &object, None, &resource.entry)
                    .await
                    .map_err(storage)?;
                Ok(if written { Step::Done } else { Step::Skipped })
            }
            CalendarSyncAction::PullUpdate { resource, local } => {
                let Some(object) = &resource.object else {
                    return Ok(Step::Skipped);
                };
                // Écrit seulement si l'objet n'a pas changé depuis sa
                // lecture : une saisie faite pendant la synchronisation
                // n'est jamais écrasée.
                let object = pulled_object(object, Some(&local.object));
                let written = self
                    .store
                    .pull(calendar, &object, Some(local.revision), &resource.entry)
                    .await
                    .map_err(storage)?;
                Ok(if written { Step::Done } else { Step::Skipped })
            }
            CalendarSyncAction::Link { resource, local }
            | CalendarSyncAction::Refresh { resource, local } => {
                self.link_to(
                    calendar,
                    resource.entry.href.clone(),
                    resource.entry.etag.clone(),
                    local,
                )
                .await
            }
            CalendarSyncAction::Ignore { resource } => {
                self.save(
                    calendar,
                    ResourceLink {
                        href: resource.entry.href.clone(),
                        etag: resource.entry.etag.clone(),
                        uid: None,
                        state: ResourceState::Ignored,
                        synced_revision: 0,
                    },
                )
                .await
            }
            CalendarSyncAction::Defer { .. } => Ok(Step::Done),
            CalendarSyncAction::Forget { href } => {
                self.store
                    .forget_resource(calendar, href)
                    .await
                    .map_err(storage)?;
                Ok(Step::Done)
            }
            CalendarSyncAction::DeleteLocal { href, local } => {
                let removed = self
                    .store
                    .remove_pulled(calendar, local.object.uid(), local.revision, href)
                    .await
                    .map_err(storage)?;
                Ok(if removed { Step::Done } else { Step::Skipped })
            }
            CalendarSyncAction::PushCreate { local } => {
                let name = self.client.new_resource_name();
                let Some(href) = new_resource_href(url, local.object.uid(), &name) else {
                    return Ok(Step::Skipped);
                };
                let body = self.encode(push_agent(agent, link.linked_at, local), local, now)?;
                match self.client.create(url, credentials, &href, &body).await {
                    Ok(etag) => {
                        self.link_to(calendar, href, etag.unwrap_or_else(unknown_etag), local)
                            .await
                    }
                    Err(e) => remote_step(e),
                }
            }
            CalendarSyncAction::PushUpdate { href, etag, local } => {
                let body = self.encode(push_agent(agent, link.linked_at, local), local, now)?;
                match self
                    .client
                    .update(url, credentials, href, etag, &body)
                    .await
                {
                    Ok(etag) => {
                        self.link_to(
                            calendar,
                            href.clone(),
                            etag.unwrap_or_else(unknown_etag),
                            local,
                        )
                        .await
                    }
                    Err(e) => remote_step(e),
                }
            }
            CalendarSyncAction::DeleteRemote { href, etag } => {
                match self.client.delete(url, credentials, href, etag).await {
                    Ok(()) => {
                        self.store
                            .forget_resource(calendar, href)
                            .await
                            .map_err(storage)?;
                        Ok(Step::Done)
                    }
                    Err(e) => remote_step(e),
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Planificateur
// ---------------------------------------------------------------------------

/// Attente maximale entre deux regards sur l'horloge : une mise en veille
/// ou une horloge changée est rattrapée au plus tard après ce délai.
pub const MAX_CALENDAR_SYNC_SLEEP: Duration = Duration::from_secs(300);

/// Réveil du planificateur : agenda modifié ici, compte relié.
#[derive(Debug, Default)]
pub struct CalendarSyncControl {
    changed: Notify,
    local_changes: StdMutex<LocalChanges>,
}

impl CalendarSyncControl {
    /// L'agenda `calendar` a été modifié ici à `at` (secondes Unix) : une
    /// synchronisation de son compte suit quelques secondes après, les
    /// modifications rapprochées étant regroupées.
    pub fn local_change(&self, calendar: CalendarId, at: i64) {
        self.local_changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(calendar, at);
        self.changed.notify_one();
    }

    /// Les comptes reliés ont changé : les échéances sont relues.
    pub fn changed(&self) {
        self.changed.notify_one();
    }

    /// Dernière modification locale de chaque agenda.
    #[must_use]
    pub fn local_changes(&self) -> LocalChanges {
        self.local_changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Planificateur de la synchronisation de l'agenda en ligne, sans fin :
/// chaque compte relié est synchronisé au démarrage, puis à son échéance
/// ([`next_sync_at`] : toutes les quinze minutes, ou peu après une
/// modification locale) ; le résultat est passé à `emit`. Attente par
/// tranches d'au plus [`MAX_CALENDAR_SYNC_SLEEP`], interrompue par
/// [`CalendarSyncControl`]. Un échec est journalisé par son seul code.
pub async fn run_calendar_sync_scheduler<C, S, K, R, X>(
    online: Arc<OnlineCalendars<C, S, K, R, X>>,
    control: Arc<CalendarSyncControl>,
    now: impl Fn() -> Instant + Send,
    mut emit: impl FnMut(AccountId, Result<CalendarSyncReport, CalendarSyncError>) + Send,
) where
    C: CalDavClient + 'static,
    S: CalendarSyncStore + CalendarStore + CalendarQuery + ServerSchedulingStore + 'static,
    K: SecretStore + 'static,
    R: SrvResolver + 'static,
    X: CalendarCodec + 'static,
{
    let mut started: HashSet<AccountId> = HashSet::new();
    loop {
        let start = now();
        online.purge_expired_discoveries(start);
        let mut due = online.due_accounts(start, &control.local_changes()).await;
        // Synchronisés au démarrage, même si la dernière est récente.
        if let Ok(accounts) = online.store.linked_accounts().await {
            for account in accounts {
                if !started.contains(&account) && !due.contains(&account) {
                    due.push(account);
                }
            }
        }
        for account in due {
            started.insert(account);
            let result = online.sync(account, now()).await;
            if let Err(CalendarSyncError::Failed(failure)) = result {
                tracing::info!(
                    account = account.get(),
                    failure = failure.as_str(),
                    "agenda en ligne : synchronisation impossible"
                );
            }
            emit(account, result);
        }
        let wake = online
            .next_wakes(&control.local_changes())
            .await
            .into_iter()
            .map(|(_, at)| at)
            .min()
            .unwrap_or(i64::MAX)
            // Au moins une seconde : une échéance passée qui échoue n'est
            // pas reprise en boucle.
            .max(now().unix_seconds().saturating_add(1));
        loop {
            // Une recherche laissée ouverte n'y garde pas le mot de passe
            // au-delà de son échéance (au plus une tranche d'attente).
            online.purge_expired_discoveries(now());
            let remaining = wake.saturating_sub(now().unix_seconds());
            if remaining <= 0 {
                break;
            }
            let pause = Duration::from_secs(remaining.unsigned_abs()).min(MAX_CALENDAR_SYNC_SLEEP);
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                () = control.changed.notified() => break,
            }
        }
    }
}
