//! Agenda en ligne d'un compte mail (ADR-019) : proposer l'adresse du
//! serveur, chercher les agendas et les listes de tâches, relier ceux
//! choisis, voir l'état,
//! synchroniser maintenant, délier ; démarrage du planificateur de la
//! synchronisation, qui émet [`OnlineCalendarEventDto`] après chaque
//! synchronisation.
//!
//! Toute entrée est revalidée par le domaine. Les agendas reliés sont
//! choisis parmi ceux de la dernière recherche, gardée en Rust : l'interface
//! ne peut pas désigner une autre adresse. Le mot de passe va au
//! trousseau ; « le même que pour le courrier » est recopié en Rust depuis
//! le trousseau, sans jamais passer par l'interface. Les refus deviennent
//! des codes (ADR-011).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use norelly_application::calendar::online::{
    AccountAddresses, CalendarSyncControl, CalendarSyncError, DiscoveryStep, OnlineAccount,
    OnlineCalendarError, OnlineCalendars, PasswordChoice, ServerSchedulingSupport,
    run_calendar_sync_scheduler,
};
use norelly_calendar::{ICalendarCodec, JiffTimeZones};
use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::CalendarName;
use norelly_domain::calendar::freebusy::{FreeBusyAnswer, FreeBusyRequest};
use norelly_domain::calendar::remote::scheduling::ServerScheduling;
use norelly_domain::calendar::remote::{
    CalDavService, CalendarSyncReport, CollectionState, DavCredentials, DavUrl, DavUsername, ETag,
    Href, ProposedCalendar, RemoteCalendar, RemoteObjectData, ResourceChanges, ResourceListing,
    ResourceName, SecretOrigin, SyncFailure, SyncToken, link_proposal,
};
use norelly_domain::carddav::validate_password;
use norelly_domain::credentials::Secret;
use norelly_domain::ports::TaskSyncStore;
use norelly_domain::ports::{
    AccountRepository, CalDavClient, CalDavError, CalendarSyncRecord, CalendarSyncStore,
    CalendarSyncStoreError, FreeBusyClient, StoreError,
};
use norelly_domain::tasks::list::{TaskListId, TaskListName};
use norelly_sqlite::SqliteAccountRepository;
use norelly_sqlite::calendar::SqliteCalendarStore;
use norelly_sqlite::tasks::SqliteTaskStore;
use norelly_webdav::WebDavClient;
use tauri::State;

use super::reminders::system_now;
use crate::compose::account_of;
use crate::ipc::{
    ErrorCodeDto, FieldDto, IpcError, LabelColorDto, OnlineCalendarChoiceDto,
    OnlineCalendarEventDto, OnlineCalendarFailureDto, OnlineCalendarLinkDto,
    OnlineCalendarProposalDto, OnlineCalendarReportDto, OnlineCalendarSearchDto,
    OnlineCalendarStatusDto, OnlineCalendarSyncDto, date_dto, id32,
};
use crate::state::{AppSecrets, AppSrvResolver, AppState};

/// Client CalDAV : HTTPS, ou la raison de son absence (TLS indisponible),
/// rendue comme un serveur injoignable.
#[derive(Debug)]
pub enum AppCalDavClient {
    Https(WebDavClient),
    Unavailable(String),
}

impl AppCalDavClient {
    fn https(&self) -> Result<&WebDavClient, CalDavError> {
        match self {
            Self::Https(client) => Ok(client),
            Self::Unavailable(reason) => Err(CalDavError::Network(reason.clone())),
        }
    }
}

impl CalDavClient for AppCalDavClient {
    async fn scheduling(
        &self,
        start: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<ServerScheduling, CalDavError> {
        self.https()?.scheduling(start, origin, credentials).await
    }

    async fn discover(
        &self,
        start: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<CalDavService, CalDavError> {
        self.https()?.discover(start, origin, credentials).await
    }

    async fn probe(&self, start: &DavUrl, origin: &SecretOrigin) -> Result<(), CalDavError> {
        self.https()?.probe(start, origin).await
    }

    async fn collection_state(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
    ) -> Result<CollectionState, CalDavError> {
        self.https()?.collection_state(calendar, credentials).await
    }

    async fn list(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
    ) -> Result<ResourceListing, CalDavError> {
        self.https()?.list(calendar, credentials).await
    }

    async fn changes(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        token: &SyncToken,
    ) -> Result<ResourceChanges, CalDavError> {
        self.https()?.changes(calendar, credentials, token).await
    }

    async fn fetch(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        hrefs: &[Href],
    ) -> Result<Vec<RemoteObjectData>, CalDavError> {
        self.https()?.fetch(calendar, credentials, hrefs).await
    }

    async fn create(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        href: &Href,
        body: &str,
    ) -> Result<Option<ETag>, CalDavError> {
        self.https()?
            .create(calendar, credentials, href, body)
            .await
    }

    async fn update(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        href: &Href,
        etag: &ETag,
        body: &str,
    ) -> Result<Option<ETag>, CalDavError> {
        self.https()?
            .update(calendar, credentials, href, etag, body)
            .await
    }

    async fn delete(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        href: &Href,
        etag: &ETag,
    ) -> Result<(), CalDavError> {
        self.https()?
            .delete(calendar, credentials, href, etag)
            .await
    }

    fn new_resource_name(&self) -> ResourceName {
        match self {
            Self::Https(client) => client.new_resource_name(),
            // Jamais utilisé : toute écriture échoue avant.
            Self::Unavailable(_) => {
                ResourceName::parse("norelly").unwrap_or_else(|| unreachable!("nom constant"))
            }
        }
    }
}

impl FreeBusyClient for AppCalDavClient {
    async fn query(
        &self,
        outbox: &DavUrl,
        credentials: &DavCredentials,
        request: &FreeBusyRequest,
    ) -> Result<Vec<FreeBusyAnswer>, CalDavError> {
        self.https()?.query(outbox, credentials, request).await
    }
}

/// Agenda en ligne de l'application : client HTTPS, stockage SQLite,
/// trousseau, résolveur SRV du système, traducteur iCalendar réel,
/// listes de tâches SQLite.
pub type AppOnlineCalendars = OnlineCalendars<
    AppCalDavClient,
    SqliteCalendarStore,
    AppSecrets,
    AppSrvResolver,
    ICalendarCodec,
    SqliteTaskStore<JiffTimeZones>,
>;

/// Agenda en ligne et pilotage de son planificateur.
#[derive(Debug)]
pub struct OnlineCalendarServices {
    online: Arc<AppOnlineCalendars>,
    pub control: Arc<CalendarSyncControl>,
    started: AtomicBool,
}

impl OnlineCalendarServices {
    #[must_use]
    pub fn new(
        client: Result<WebDavClient, String>,
        store: SqliteCalendarStore,
        tasks: SqliteTaskStore<JiffTimeZones>,
        secrets: AppSecrets,
        srv: AppSrvResolver,
        accounts: SqliteAccountRepository,
    ) -> Self {
        let client = match client {
            Ok(client) => AppCalDavClient::Https(client),
            Err(reason) => AppCalDavClient::Unavailable(reason),
        };
        Self {
            online: Arc::new(
                OnlineCalendars::new(client, store, secrets, srv, ICalendarCodec)
                    .with_server_scheduling(server_scheduling(accounts))
                    .with_task_lists(tasks),
            ),
            control: Arc::new(CalendarSyncControl::default()),
            started: AtomicBool::new(false),
        }
    }

    /// Agenda en ligne des comptes (client, stockage, trousseau).
    #[must_use]
    pub fn online(&self) -> &AppOnlineCalendars {
        &self.online
    }

    /// L'agenda `calendar` a été modifié ici : synchronisation de son
    /// compte quelques secondes après.
    pub fn local_change(&self, calendar: norelly_domain::calendar::agenda::CalendarId) {
        self.control
            .local_change(calendar, system_now().unix_seconds());
    }

    /// La liste de tâches `list` a été modifiée ici : synchronisation de
    /// son compte quelques secondes après, si elle est reliée.
    pub fn local_task_change(&self, list: TaskListId) {
        self.control
            .local_task_change(list, system_now().unix_seconds());
    }

    /// Lance le planificateur (une fois) ; chaque synchronisation passe
    /// par `emit`.
    pub fn start(
        &self,
        emit: impl FnMut(AccountId, Result<CalendarSyncReport, CalendarSyncError>) + Send + 'static,
    ) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        tauri::async_runtime::spawn(run_calendar_sync_scheduler(
            Arc::clone(&self.online),
            Arc::clone(&self.control),
            system_now,
            emit,
        ));
    }
}

/// Invitations envoyées par le serveur : adresse de chaque compte, relue
/// à chaque synchronisation ; messages de la boîte de réception d'agenda
/// lus par le traducteur iCalendar.
fn server_scheduling(accounts: SqliteAccountRepository) -> ServerSchedulingSupport {
    let addresses: AccountAddresses = Arc::new(move |account| {
        let accounts = accounts.clone();
        Box::pin(async move {
            match accounts.get(account).await {
                Ok(Some(found)) => vec![found.address().clone()],
                _ => Vec::new(),
            }
        })
    });
    ServerSchedulingSupport {
        addresses,
        codec: Arc::new(ICalendarCodec),
    }
}

/// Événement d'une synchronisation faite en arrière-plan.
pub(crate) fn event_dto(account: AccountId) -> Option<OnlineCalendarEventDto> {
    Some(OnlineCalendarEventDto {
        account: id32(account.get()).ok()?,
    })
}

/// Échec d'un échange avec le serveur, en code.
pub(crate) fn remote_error(e: CalDavError) -> IpcError {
    match e {
        CalDavError::Unauthorized => IpcError::new(ErrorCodeDto::OnlineCalendarUnauthorized),
        CalDavError::Network(detail) => {
            IpcError::new(ErrorCodeDto::OnlineCalendarUnreachable).with_detail(detail)
        }
        CalDavError::Timeout => IpcError::new(ErrorCodeDto::OnlineCalendarUnreachable),
        CalDavError::Certificate(detail) => {
            IpcError::new(ErrorCodeDto::OnlineCalendarCertificate).with_detail(detail)
        }
        CalDavError::NotFound | CalDavError::NoCalendar => {
            IpcError::new(ErrorCodeDto::OnlineCalendarNotFound)
        }
        CalDavError::TooLarge => IpcError::new(ErrorCodeDto::OnlineCalendarTooLarge),
        other => IpcError::new(ErrorCodeDto::OnlineCalendarServerError).with_detail(other),
    }
}

/// Refus de la recherche, de la liaison ou de la déliaison, en code.
pub(crate) fn online_error(e: OnlineCalendarError) -> IpcError {
    match e {
        OnlineCalendarError::MailPasswordUnavailable => {
            IpcError::new(ErrorCodeDto::OnlineCalendarMailPasswordUnavailable)
        }
        OnlineCalendarError::MailPasswordOAuth => {
            IpcError::new(ErrorCodeDto::OnlineCalendarMailPasswordOauth)
        }
        // Hôte différent de celui gardé : rien n'est parti, la recherche
        // est à reprendre.
        OnlineCalendarError::NoDiscovery | OnlineCalendarError::HostChanged => {
            IpcError::new(ErrorCodeDto::OnlineCalendarSearchExpired)
        }
        OnlineCalendarError::Choice(_) => IpcError::invalid(FieldDto::OnlineCalendarChoice),
        OnlineCalendarError::Server(e) => remote_error(e),
        OnlineCalendarError::Link(CalendarSyncStoreError::AlreadyLinked) => {
            IpcError::new(ErrorCodeDto::OnlineCalendarAlreadyLinked)
        }
        OnlineCalendarError::Link(CalendarSyncStoreError::UnknownAccount) => {
            IpcError::new(ErrorCodeDto::CalendarNoPrimary)
        }
        OnlineCalendarError::Link(CalendarSyncStoreError::NotLinked) => {
            IpcError::new(ErrorCodeDto::OnlineCalendarNotLinked)
        }
        OnlineCalendarError::Link(CalendarSyncStoreError::Store(e))
        | OnlineCalendarError::Store(e) => IpcError::storage(e),
        OnlineCalendarError::Keyring(e) => {
            tracing::warn!(error = %e, "trousseau");
            IpcError::new(ErrorCodeDto::SecretStore)
        }
    }
}

/// Échec d'une synchronisation, en code.
pub(crate) fn sync_error(e: CalendarSyncError) -> IpcError {
    let failure = match e {
        CalendarSyncError::NotLinked => {
            return IpcError::new(ErrorCodeDto::OnlineCalendarNotLinked);
        }
        CalendarSyncError::Failed(failure) => failure,
    };
    IpcError::new(match failure {
        SyncFailure::Unauthorized => ErrorCodeDto::OnlineCalendarUnauthorized,
        SyncFailure::Network => ErrorCodeDto::OnlineCalendarUnreachable,
        SyncFailure::Certificate => ErrorCodeDto::OnlineCalendarCertificate,
        SyncFailure::NotFound => ErrorCodeDto::OnlineCalendarNotFound,
        SyncFailure::TooLarge => ErrorCodeDto::OnlineCalendarTooLarge,
        SyncFailure::Server | SyncFailure::Protocol => ErrorCodeDto::OnlineCalendarServerError,
        SyncFailure::Storage => ErrorCodeDto::Storage,
        SyncFailure::Keyring => ErrorCodeDto::SecretStore,
    })
}

pub(crate) fn failure_dto(failure: SyncFailure) -> OnlineCalendarFailureDto {
    match failure {
        SyncFailure::Unauthorized => OnlineCalendarFailureDto::Unauthorized,
        SyncFailure::Network => OnlineCalendarFailureDto::Network,
        SyncFailure::Certificate => OnlineCalendarFailureDto::Certificate,
        SyncFailure::NotFound => OnlineCalendarFailureDto::NotFound,
        SyncFailure::TooLarge => OnlineCalendarFailureDto::TooLarge,
        SyncFailure::Server | SyncFailure::Protocol => OnlineCalendarFailureDto::Server,
        SyncFailure::Storage => OnlineCalendarFailureDto::Storage,
        SyncFailure::Keyring => OnlineCalendarFailureDto::Keyring,
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

pub(crate) fn report_dto(report: CalendarSyncReport) -> OnlineCalendarReportDto {
    OnlineCalendarReportDto {
        pulled: count(report.pulled),
        pushed: count(report.pushed),
        skipped: count(report.skipped),
    }
}

pub(crate) fn sync_dto(record: &CalendarSyncRecord) -> OnlineCalendarSyncDto {
    OnlineCalendarSyncDto {
        at: date_dto(record.at),
        report: record.outcome.ok().map(report_dto),
        failure: record.outcome.err().map(failure_dto),
    }
}

pub(crate) fn choice_dto(proposed: &ProposedCalendar) -> OnlineCalendarChoiceDto {
    OnlineCalendarChoiceDto {
        default: proposed.default,
        ..list_choice_dto(&proposed.remote)
    }
}

/// Liste de tâches proposée par le serveur (jamais « par défaut »).
pub(crate) fn list_choice_dto(remote: &RemoteCalendar) -> OnlineCalendarChoiceDto {
    OnlineCalendarChoiceDto {
        url: remote.url.to_string(),
        name: remote.name.clone(),
        color: remote.color.map(|c| LabelColorDto {
            background: c.to_hex(),
            text: c.text().color().to_hex(),
        }),
        writable: remote.writable,
        default: false,
    }
}

/// Compte existant d'un identifiant de l'interface.
async fn existing_account(
    state: &AppState,
    raw: u32,
) -> Result<norelly_domain::account::Account, IpcError> {
    let id = account_of(raw)?;
    state
        .accounts
        .get(id)
        .await
        .map_err(|e| IpcError::storage(StoreError(e.to_string())))?
        .ok_or_else(|| IpcError::invalid(FieldDto::Account))
}

async fn status(state: &AppState, account: AccountId) -> Result<OnlineCalendarStatusDto, IpcError> {
    let online = &state.online.online;
    let store = &online.store;
    let link = match store.settings(account).await.map_err(IpcError::storage)? {
        None => None,
        Some(settings) => {
            let calendars = store
                .remote_calendars(account)
                .await
                .map_err(IpcError::storage)?;
            let ids = |read_only: bool| {
                calendars
                    .iter()
                    .filter(|l| !read_only || !l.writable)
                    .filter_map(|l| id32(l.calendar.get()).ok())
                    .collect()
            };
            let lists = online
                .tasks
                .remote_task_lists(account)
                .await
                .map_err(IpcError::storage)?;
            let list_ids = |read_only: bool| {
                lists
                    .iter()
                    .filter(|l| !read_only || !l.writable)
                    .filter_map(|l| id32(l.list.get()).ok())
                    .collect()
            };
            Some(OnlineCalendarLinkDto {
                server: settings.server().to_string(),
                username: settings.username().as_str().to_owned(),
                calendars: ids(false),
                read_only: ids(true),
                task_lists: list_ids(false),
                read_only_task_lists: list_ids(true),
            })
        }
    };
    let last_sync = store
        .last_sync(account)
        .await
        .map_err(IpcError::storage)?
        .as_ref()
        .map(sync_dto);
    Ok(OnlineCalendarStatusDto {
        account: id32(account.get())?,
        link,
        last_sync,
        syncing: online.is_syncing(account),
    })
}

/// Adresse du serveur et identifiant proposés pour le compte : déduits de
/// son adresse (fournisseur connu, sinon son domaine).
#[tauri::command]
#[specta::specta]
pub async fn propose_online_calendar(
    state: State<'_, AppState>,
    account: u32,
) -> Result<OnlineCalendarProposalDto, IpcError> {
    let account = existing_account(&state, account).await?;
    let proposal = link_proposal(account.address());
    Ok(OnlineCalendarProposalDto {
        server: proposal.server,
        username: proposal.username,
        oauth: account.oauth_provider().is_some(),
    })
}

fn search_dto(step: &DiscoveryStep) -> OnlineCalendarSearchDto {
    match step {
        DiscoveryStep::Calendars(proposed, lists) => OnlineCalendarSearchDto {
            confirm_host: None,
            confirm_step: None,
            calendars: proposed.iter().map(choice_dto).collect(),
            task_lists: lists.iter().map(list_choice_dto).collect(),
        },
        DiscoveryStep::ConfirmHost { host, step } => OnlineCalendarSearchDto {
            confirm_host: Some(host.clone()),
            confirm_step: Some(step.to_string()),
            calendars: Vec::new(),
            task_lists: Vec::new(),
        },
    }
}

/// Identifiant d'étape rendu par l'interface (`confirm_step`). Illisible,
/// il ne peut correspondre à aucune étape : refus sans effet, comme une
/// réponse hors séquence. Seuls des chiffres ASCII, au plus
/// [`MAX_STEP_DIGITS`], sont lus (ni signe ni autre écriture).
fn step_of(raw: &str) -> Result<u64, IpcError> {
    let expired = || online_error(OnlineCalendarError::HostChanged);
    if raw.is_empty() || raw.len() > MAX_STEP_DIGITS || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(expired());
    }
    raw.parse().map_err(|_| expired())
}

/// Longueur maximale d'un identifiant d'étape (un `u64` a 20 chiffres).
const MAX_STEP_DIGITS: usize = 20;

/// Agendas du serveur `server` pour l'identifiant `username`, avec le mot
/// de passe du courrier (`same_as_mail`, refusé pour un compte connecté
/// par son fournisseur) ou `password`. La recherche peut s'arrêter sur un
/// hôte à confirmer avant de lui envoyer le mot de passe. Elle est gardée
/// pour la liaison quelques minutes au plus.
#[tauri::command]
#[specta::specta]
pub async fn find_online_calendars(
    state: State<'_, AppState>,
    account: u32,
    server: String,
    username: String,
    same_as_mail: bool,
    password: String,
) -> Result<OnlineCalendarSearchDto, IpcError> {
    let account = OnlineAccount::of(&existing_account(&state, account).await?);
    let server = DavUrl::parse(server.trim())
        .map_err(|_| IpcError::invalid(FieldDto::OnlineCalendarServer))?;
    let username =
        DavUsername::parse(username.trim()).map_err(|_| IpcError::invalid(FieldDto::Username))?;
    let password = if same_as_mail {
        PasswordChoice::SameAsMail
    } else {
        let secret = Secret::new(password);
        validate_password(&secret).map_err(|_| IpcError::invalid(FieldDto::Password))?;
        PasswordChoice::Typed(secret)
    };
    let step = state
        .online
        .online
        .discover(&account, &server, &username, password, system_now())
        .await
        .map_err(online_error)?;
    Ok(search_dto(&step))
}

/// L'utilisateur confirme l'hôte `host` montré par la dernière recherche
/// du compte, à l'étape `step` (`confirm_step`) : Rust envoie le mot de
/// passe à l'hôte qu'il a gardé et la recherche continue. `host` n'est
/// jamais une adresse : il est seulement comparé à l'hôte gardé, la
/// confirmation refusée sans effet s'il diffère ou si `step` n'est pas
/// l'étape en attente (rejeu, réponse hors séquence ou d'une recherche
/// précédente).
#[tauri::command]
#[specta::specta]
pub async fn confirm_online_calendar_host(
    state: State<'_, AppState>,
    account: u32,
    step: String,
    host: String,
) -> Result<OnlineCalendarSearchDto, IpcError> {
    let account = existing_account(&state, account).await?.id();
    let pending = step_of(&step)?;
    let step = state
        .online
        .online
        .confirm_host(account, pending, &host, system_now())
        .await
        .map_err(online_error)?;
    Ok(search_dto(&step))
}

/// L'utilisateur refuse d'envoyer le mot de passe à l'hôte `host` montré
/// (« Ne pas envoyer ») : Rust écarte cet hôte pour toute la recherche et
/// essaie l'adresse suivante (hôte suivant à confirmer, agendas trouvés,
/// ou échec si plus rien ne reste). Mêmes contrôles que
/// [`confirm_online_calendar_host`].
#[tauri::command]
#[specta::specta]
pub async fn skip_online_calendar_host(
    state: State<'_, AppState>,
    account: u32,
    step: String,
    host: String,
) -> Result<OnlineCalendarSearchDto, IpcError> {
    let account = existing_account(&state, account).await?.id();
    let pending = step_of(&step)?;
    let step = state
        .online
        .online
        .skip_host(account, pending, &host, system_now())
        .await
        .map_err(online_error)?;
    Ok(search_dto(&step))
}

/// Oublie la recherche en cours du compte, mot de passe compris (fenêtre
/// fermée).
#[tauri::command]
#[specta::specta]
pub async fn forget_online_calendar_search(
    state: State<'_, AppState>,
    account: u32,
) -> Result<(), IpcError> {
    let account = existing_account(&state, account).await?.id();
    state.online.online.forget_discovery(account);
    Ok(())
}

/// Relie les agendas `calendars` et les listes de tâches `task_lists`
/// (adresses proposées par la dernière recherche ; des listes seulement
/// est admis) ; `fallback_name` nomme un agenda que le serveur ne nomme
/// pas, `task_list_fallback_name` une liste (lu seulement si des listes
/// sont choisies). Une première synchronisation suit aussitôt.
#[tauri::command]
#[specta::specta]
pub async fn link_online_calendars(
    state: State<'_, AppState>,
    account: u32,
    calendars: Vec<String>,
    fallback_name: String,
    task_lists: Vec<String>,
    task_list_fallback_name: String,
) -> Result<OnlineCalendarStatusDto, IpcError> {
    let account = existing_account(&state, account).await?.id();
    let fallback = CalendarName::new(fallback_name.trim())
        .map_err(|_| IpcError::invalid(FieldDto::CalendarName))?;
    let online = &state.online.online;
    if task_lists.is_empty() {
        online
            .link(account, &calendars, &fallback, system_now())
            .await
            .map_err(online_error)?;
    } else {
        let list_fallback = TaskListName::new(&task_list_fallback_name)
            .map_err(|_| IpcError::invalid(FieldDto::OnlineCalendarChoice))?;
        online
            .link_with_task_lists(
                account,
                &calendars,
                &task_lists,
                &fallback,
                &list_fallback,
                system_now(),
            )
            .await
            .map_err(online_error)?;
    }
    state.online.control.changed();
    status(&state, account).await
}

/// État de l'agenda en ligne du compte.
#[tauri::command]
#[specta::specta]
pub async fn online_calendar_status(
    state: State<'_, AppState>,
    account: u32,
) -> Result<OnlineCalendarStatusDto, IpcError> {
    let account = existing_account(&state, account).await?.id();
    status(&state, account).await
}

/// Synchronise maintenant (après une synchronisation en cours du même
/// compte).
#[tauri::command]
#[specta::specta]
pub async fn sync_online_calendar(
    state: State<'_, AppState>,
    account: u32,
) -> Result<OnlineCalendarReportDto, IpcError> {
    let account = existing_account(&state, account).await?.id();
    let report = state
        .online
        .online
        .sync(account, system_now())
        .await
        .map_err(sync_error)?;
    if report.pulled > 0 {
        state.reminders.changed();
    }
    Ok(report_dto(report))
}

/// Délie l'agenda en ligne : agendas et événements gardés ici, rien de
/// supprimé sur le serveur, mot de passe effacé du trousseau.
#[tauri::command]
#[specta::specta]
pub async fn unlink_online_calendar(
    state: State<'_, AppState>,
    account: u32,
) -> Result<(), IpcError> {
    let account = existing_account(&state, account).await?.id();
    state
        .online
        .online
        .unlink(account)
        .await
        .map_err(online_error)?;
    state.online.control.changed();
    Ok(())
}

#[cfg(test)]
mod tests;
