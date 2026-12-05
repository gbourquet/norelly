//! Agenda en ligne par CalDAV (ADR-019) : faux et suites de contrat.
//!
//! - [`FakeCalDavClient`] : faux client ([`CalDavClient`]) sur un modèle
//!   de serveur en mémoire ([`crate::caldav_server::CalDavModel`]) ;
//! - [`caldav_client_contract`] : contrat du client, joué contre le faux
//!   et contre l'adaptateur `webdav` branché sur le faux serveur HTTPS ;
//! - le faux stockage de l'agenda ([`InMemoryCalendarStore`]) suit aussi
//!   l'agenda en ligne ([`CalendarSyncStore`]) ;
//! - [`calendar_sync_store_contract`] : contrat du suivi, joué contre le
//!   faux et contre SQLite.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::{
    Calendar, CalendarId, CalendarName, CalendarOwner, StoredCalendar,
};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::remote::scheduling::{SchedulingProperties, ServerScheduling};
use norelly_domain::calendar::remote::tasks::accepts_tasks;
use norelly_domain::calendar::remote::{
    CTag, CalDavService, CalendarSyncReport, CollectionState, DavCredentials, DavUrl, ETag, Href,
    LinkTarget, LocalObject, LocalObjects, PlannedLink, RemoteCalendar, RemoteCalendarLink,
    RemoteCalendarSettings, RemoteObjectData, RemoteResource, RemoteService, ResourceChanges,
    ResourceLink, ResourceListing, ResourceName, ResourceState, SecretOrigin, SyncFailure,
    SyncToken, accepts_events, clean_calendar_name, new_resource_href, parse_calendar_color,
};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalDavClient, CalDavError, CalendarQuery, CalendarStore, CalendarStoreError,
    CalendarSyncRecord, CalendarSyncStore, CalendarSyncStoreError, StoreError,
};

use crate::caldav_server::{CalDavModel, ModelError};
use crate::calendar_store_contracts::{InMemoryCalendarStore, paris, single_event};
pub use crate::carddav_contracts::{credentials, dav_url};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Heure du faux (secondes Unix) : celle du système, comme `unixepoch()`
/// de SQLite.
#[must_use]
pub fn fake_clock() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Objet iCalendar de test : un événement `uid` titré `title`, modifié à
/// `modified` (`LAST-MODIFIED`, forme de base UTC) s'il est donné.
#[must_use]
pub fn sample_event(uid: &str, title: &str, modified: Option<&str>) -> String {
    let modified = modified.map_or_else(String::new, |m| format!("LAST-MODIFIED:{m}\r\n"));
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Norelly//Test//FR\r\n\
         BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20250101T000000Z\r\n{modified}\
         DTSTART:20250602T080000Z\r\nDTEND:20250602T090000Z\r\nSUMMARY:{title}\r\n\
         END:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

/// Tâche iCalendar de test (que l'agenda ne reprend pas).
#[must_use]
pub fn sample_todo(uid: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Norelly//Test//FR\r\n\
         BEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:20250101T000000Z\r\nSUMMARY:Tâche\r\n\
         END:VTODO\r\nEND:VCALENDAR\r\n"
    )
}

fn href(raw: &str) -> Href {
    Href::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn etag(raw: &str) -> ETag {
    ETag::parse(raw).unwrap_or_else(|| panic!("ETag {raw}"))
}

// ---------------------------------------------------------------------------
// Faux client
// ---------------------------------------------------------------------------

/// Faux client CalDAV sur un modèle de serveur en mémoire. Les agendas du
/// modèle sont servis sous l'origine de l'adresse de découverte.
#[derive(Debug)]
pub struct FakeCalDavClient {
    model: Arc<Mutex<CalDavModel>>,
    user: String,
    password: String,
    names: AtomicU64,
    offline: Mutex<bool>,
    calls: Mutex<Vec<&'static str>>,
    /// Découvertes et sondes faites, « méthode hôte ».
    contacted: Mutex<Vec<String>>,
    /// Hôtes qui ne servent pas d'agenda (`NotFound`).
    absent: Mutex<Vec<String>>,
    /// Hôtes qui refusent toute requête avant même de demander des
    /// identifiants (`403` direct : `Unauthorized`).
    forbidden: Mutex<Vec<String>>,
    /// Hôtes dont la découverte et la sonde attendent une autorisation.
    gates: Mutex<Vec<(String, Arc<tokio::sync::Semaphore>)>>,
}

impl FakeCalDavClient {
    #[must_use]
    pub fn new(model: Arc<Mutex<CalDavModel>>, user: &str, password: &str) -> Self {
        Self {
            model,
            user: user.to_owned(),
            password: password.to_owned(),
            names: AtomicU64::new(0),
            offline: Mutex::new(false),
            calls: Mutex::new(Vec::new()),
            contacted: Mutex::new(Vec::new()),
            absent: Mutex::new(Vec::new()),
            forbidden: Mutex::new(Vec::new()),
            gates: Mutex::new(Vec::new()),
        }
    }

    /// Découvertes et sondes faites depuis le dernier appel, sous la forme
    /// « méthode hôte » (`probe dav.example.com`), puis oubliées.
    pub fn take_contacted(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.contacted))
    }

    /// L'hôte `host` ne sert pas d'agenda : découverte et sonde y
    /// échouent (`NotFound`).
    pub fn set_absent(&self, host: &str) {
        lock(&self.absent).push(host.to_owned());
    }

    /// L'hôte `host` refuse toute requête sans demander d'identifiants
    /// (`403` direct) : découverte et sonde y échouent (`Unauthorized`)
    /// sans que le secret soit examiné.
    pub fn set_forbidden(&self, host: &str) {
        lock(&self.forbidden).push(host.to_owned());
    }

    /// La découverte et la sonde de l'hôte `host` attendent désormais
    /// chacune une autorisation du sémaphore rendu (`add_permits`).
    pub fn gate(&self, host: &str) -> Arc<tokio::sync::Semaphore> {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        lock(&self.gates).push((host.to_owned(), Arc::clone(&gate)));
        gate
    }

    /// Contact de `start` par `call` : noté, retenu par une éventuelle
    /// barrière, refusé si l'hôte ne sert pas d'agenda ou refuse tout.
    async fn contact(&self, call: &'static str, start: &DavUrl) -> Result<(), CalDavError> {
        let host = start.host().as_str().to_owned();
        lock(&self.contacted).push(format!("{call} {host}"));
        let gate = lock(&self.gates)
            .iter()
            .find(|(h, _)| *h == host)
            .map(|(_, g)| Arc::clone(g));
        if let Some(gate) = gate
            && let Ok(permit) = gate.acquire().await
        {
            permit.forget();
        }
        if lock(&self.absent).contains(&host) {
            return Err(CalDavError::NotFound);
        }
        if lock(&self.forbidden).contains(&host) {
            return Err(CalDavError::Unauthorized);
        }
        Ok(())
    }

    /// Serveur injoignable (`Network`) ou de nouveau joignable.
    pub fn set_offline(&self, offline: bool) {
        *lock(&self.offline) = offline;
    }

    /// Requêtes faites, par nom de méthode du port, puis oubliées.
    pub fn take_calls(&self) -> Vec<&'static str> {
        std::mem::take(&mut *lock(&self.calls))
    }

    fn check(&self, call: &'static str, credentials: &DavCredentials) -> Result<(), CalDavError> {
        lock(&self.calls).push(call);
        self.check_credentials(credentials)
    }

    fn check_credentials(&self, credentials: &DavCredentials) -> Result<(), CalDavError> {
        if *lock(&self.offline) {
            return Err(CalDavError::Network("hors connexion".into()));
        }
        if credentials.username.as_str() == self.user
            && credentials.password.expose() == self.password
        {
            Ok(())
        } else {
            Err(CalDavError::Unauthorized)
        }
    }

    fn calendar_path(&self, calendar: &DavUrl) -> Result<String, CalDavError> {
        let path = calendar.collection().path().to_owned();
        if lock(&self.model).calendars.contains_key(&path) {
            Ok(path)
        } else {
            Err(CalDavError::NotFound)
        }
    }

    fn writable(&self, calendar: &str) -> Result<(), CalDavError> {
        let model = lock(&self.model);
        match model.calendars.get(calendar) {
            Some(c) if c.writable => Ok(()),
            Some(_) => Err(CalDavError::Unauthorized),
            None => Err(CalDavError::NotFound),
        }
    }
}

fn model_error(e: ModelError) -> CalDavError {
    match e {
        ModelError::Precondition => CalDavError::PreconditionFailed,
        ModelError::NotFound => CalDavError::NotFound,
    }
}

fn resources(pairs: Vec<(String, String)>) -> (Vec<RemoteResource>, usize) {
    let total = pairs.len();
    let entries: Vec<RemoteResource> = pairs
        .into_iter()
        .filter_map(|(path, tag)| {
            Some(RemoteResource {
                href: Href::parse(&path).ok()?,
                etag: ETag::parse(&tag)?,
            })
        })
        .collect();
    let omitted = total - entries.len();
    (entries, omitted)
}

impl CalDavClient for FakeCalDavClient {
    async fn discover(
        &self,
        start: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<CalDavService, CalDavError> {
        lock(&self.calls).push("discover");
        self.contact("discover", start).await?;
        self.check_credentials(credentials)?;
        if !origin.allows(start) {
            return Err(CalDavError::Protocol("adresse hors de l'origine".into()));
        }
        let model = lock(&self.model);
        let calendars: Vec<RemoteCalendar> = model
            .calendars
            .iter()
            .filter(|(_, c)| !c.schedule_inbox)
            .filter_map(|(path, c)| {
                Some(RemoteCalendar {
                    url: origin.cite(start, path)?,
                    name: clean_calendar_name(&c.name),
                    color: c.color.as_deref().and_then(parse_calendar_color),
                    events: accepts_events(Some(&c.components)),
                    tasks: accepts_tasks(Some(&c.components)),
                    writable: c.writable,
                    supports_sync: model.supports_sync,
                })
            })
            .collect();
        if calendars.is_empty() {
            return Err(CalDavError::NoCalendar);
        }
        Ok(CalDavService {
            principal: origin
                .cite(start, &format!("/dav/principals/{}/", self.user))
                .ok_or_else(|| CalDavError::Protocol("principal".into()))?,
            calendars,
            default_calendar: model
                .default_calendar
                .as_deref()
                .and_then(|p| origin.cite(start, p)),
        })
    }

    /// Le modèle demande toujours des identifiants : la sonde aboutit, sans
    /// qu'aucun ne soit envoyé.
    async fn probe(&self, start: &DavUrl, origin: &SecretOrigin) -> Result<(), CalDavError> {
        lock(&self.calls).push("probe");
        self.contact("probe", start).await?;
        if *lock(&self.offline) {
            return Err(CalDavError::Network("hors connexion".into()));
        }
        if !origin.allows(start) {
            return Err(CalDavError::Protocol("adresse hors de l'origine".into()));
        }
        Ok(())
    }

    async fn collection_state(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
    ) -> Result<CollectionState, CalDavError> {
        self.check("collection_state", credentials)?;
        let path = self.calendar_path(calendar)?;
        let model = lock(&self.model);
        Ok(CollectionState {
            ctag: model.ctag(&path).as_deref().and_then(CTag::parse),
            sync_token: if model.supports_sync {
                model.token(&path).as_deref().and_then(SyncToken::parse)
            } else {
                None
            },
        })
    }

    async fn list(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
    ) -> Result<ResourceListing, CalDavError> {
        self.check("list", credentials)?;
        let path = self.calendar_path(calendar)?;
        let (entries, omitted) = resources(lock(&self.model).list(&path));
        Ok(ResourceListing { entries, omitted })
    }

    async fn changes(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        token: &SyncToken,
    ) -> Result<ResourceChanges, CalDavError> {
        self.check("changes", credentials)?;
        let path = self.calendar_path(calendar)?;
        let changes = lock(&self.model)
            .changes_since(&path, token.as_str())
            .map_err(|_| CalDavError::InvalidSyncToken)?;
        let (changed, omitted) = resources(changes.changed);
        Ok(ResourceChanges {
            changed,
            removed: changes
                .removed
                .iter()
                .filter_map(|p| Href::parse(p).ok())
                .collect(),
            token: SyncToken::parse(&changes.token),
            omitted,
        })
    }

    async fn fetch(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        hrefs: &[Href],
    ) -> Result<Vec<RemoteObjectData>, CalDavError> {
        self.check("fetch", credentials)?;
        self.calendar_path(calendar)?;
        let model = lock(&self.model);
        Ok(hrefs
            .iter()
            .filter(|h| calendar.contains(h))
            .filter_map(|h| {
                let object = model.object(h.as_str())?;
                Some(RemoteObjectData {
                    href: h.clone(),
                    etag: ETag::parse(&object.etag)?,
                    data: object.data.clone(),
                })
            })
            .collect())
    }

    async fn create(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        href: &Href,
        body: &str,
    ) -> Result<Option<ETag>, CalDavError> {
        self.check("create", credentials)?;
        let path = self.calendar_path(calendar)?;
        self.writable(&path)?;
        let tag = lock(&self.model)
            .put_if(href.as_str(), None, body)
            .map_err(|e| match e {
                ModelError::NotFound => CalDavError::NotFound,
                ModelError::Precondition => CalDavError::PreconditionFailed,
            })?;
        Ok(ETag::parse(&tag))
    }

    async fn update(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        href: &Href,
        expected: &ETag,
        body: &str,
    ) -> Result<Option<ETag>, CalDavError> {
        self.check("update", credentials)?;
        let path = self.calendar_path(calendar)?;
        self.writable(&path)?;
        let tag = lock(&self.model)
            .put_if(href.as_str(), Some(expected.as_str()), body)
            .map_err(model_error)?;
        Ok(ETag::parse(&tag))
    }

    async fn delete(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        href: &Href,
        expected: &ETag,
    ) -> Result<(), CalDavError> {
        self.check("delete", credentials)?;
        let path = self.calendar_path(calendar)?;
        self.writable(&path)?;
        match lock(&self.model).delete_if(href.as_str(), expected.as_str()) {
            Ok(()) | Err(ModelError::NotFound) => Ok(()),
            Err(e) => Err(model_error(e)),
        }
    }

    fn new_resource_name(&self) -> ResourceName {
        let n = self.names.fetch_add(1, Ordering::Relaxed) + 1;
        ResourceName::parse(&format!("fake-{n}")).unwrap_or_else(|| panic!("nom"))
    }

    async fn scheduling(
        &self,
        start: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<ServerScheduling, CalDavError> {
        self.check("scheduling", credentials)?;
        if !origin.allows(start) {
            return Err(CalDavError::Protocol("adresse hors de l'origine".into()));
        }
        let principal = origin
            .cite(start, &format!("/dav/principals/{}/", self.user))
            .ok_or_else(|| CalDavError::Protocol("principal".into()))?;
        let model = lock(&self.model);
        let raw = SchedulingProperties {
            dav: vec![model.dav_header()],
            inbox: model.inbox.clone(),
            outbox: model.outbox.clone(),
            addresses: model.addresses.clone(),
        };
        Ok(ServerScheduling::from_server(origin, &principal, &raw))
    }
}

/// Contrat du client : `server` est la racine du serveur ; son modèle
/// (`model`) a un agenda d'événements accessible en écriture au chemin
/// `calendar_path`, vide, et un agenda de tâches.
pub async fn caldav_client_contract<C: CalDavClient>(
    client: &C,
    model: &Arc<Mutex<CalDavModel>>,
    server: &DavUrl,
    calendar_path: &str,
    user: &str,
    password: &str,
) -> Result<(), CalDavError> {
    let ok = credentials(user, password);
    let origin = SecretOrigin::of(server);

    // Le serveur répond comme un serveur d'agenda sans recevoir
    // d'identifiants ; une adresse hors de l'origine n'est pas sondée.
    client.probe(server, &origin).await?;
    let elsewhere =
        DavUrl::parse("https://ailleurs.example.net/").unwrap_or_else(|e| panic!("adresse : {e}"));
    assert!(matches!(
        client.probe(&elsewhere, &origin).await,
        Err(CalDavError::Protocol(_))
    ));

    // Mot de passe refusé.
    assert_eq!(
        client
            .discover(server, &origin, &credentials(user, "mauvais"))
            .await,
        Err(CalDavError::Unauthorized)
    );

    // Découverte depuis la racine : agendas d'événements et de tâches.
    let service = client.discover(server, &origin, &ok).await?;
    let calendar = service
        .calendars
        .iter()
        .find(|c| c.url.path() == calendar_path)
        .unwrap_or_else(|| panic!("agenda {calendar_path} absent : {service:?}"));
    assert!(calendar.events && calendar.writable, "{calendar:?}");
    assert!(
        service.calendars.iter().any(|c| !c.events),
        "agenda de tâches annoncé : {service:?}"
    );
    let url = calendar.url.clone();
    assert!(url.same_origin(server));
    assert!(client.list(&url, &ok).await?.entries.is_empty());
    let empty = client.collection_state(&url, &ok).await?;

    // Création conditionnelle.
    let name = client.new_resource_name();
    assert_ne!(name, client.new_resource_name(), "noms aléatoires");
    let path = new_resource_href(&url, "contrat-1", &name).unwrap_or_else(|| panic!("href"));
    let data = sample_event("contrat-1", "Réunion", None);
    let created = client.create(&url, &ok, &path, &data).await?;
    assert_eq!(
        client.create(&url, &ok, &path, &data).await,
        Err(CalDavError::PreconditionFailed),
        "création sur un objet existant"
    );
    let listing = client.list(&url, &ok).await?;
    assert_eq!(listing.omitted, 0);
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.entries[0].href, path);
    let first = listing.entries[0].etag.clone();
    if let Some(created) = created {
        assert_eq!(created, first);
    }
    let after = client.collection_state(&url, &ok).await?;
    if empty.ctag.is_some() {
        assert_ne!(after.ctag, empty.ctag, "getctag changée");
    }

    // Changements depuis le premier jeton.
    if let Some(token) = &empty.sync_token {
        let changes = client.changes(&url, &ok, token).await?;
        assert_eq!(
            changes.changed.iter().map(|r| &r.href).collect::<Vec<_>>(),
            [&path]
        );
        assert!(changes.removed.is_empty());
        assert!(changes.token.is_some());
    }

    // Lecture groupée : un objet absent est omis.
    let missing = href(&format!("{calendar_path}absent.ics"));
    let fetched = client.fetch(&url, &ok, &[path.clone(), missing]).await?;
    assert_eq!(fetched.len(), 1, "objet absent omis");
    assert_eq!(fetched[0].href, path);
    assert_eq!(fetched[0].etag, first);
    assert!(fetched[0].data.contains("UID:contrat-1"));

    // Modification conditionnelle.
    let changed = sample_event("contrat-1", "Réunion déplacée", None);
    assert_eq!(
        client
            .update(&url, &ok, &path, &etag("\"perimee\""), &changed)
            .await,
        Err(CalDavError::PreconditionFailed)
    );
    client.update(&url, &ok, &path, &first, &changed).await?;
    let second = client.list(&url, &ok).await?.entries[0].etag.clone();
    assert_ne!(second, first);

    // Suppression conditionnelle ; déjà absent : succès.
    assert_eq!(
        client.delete(&url, &ok, &path, &first).await,
        Err(CalDavError::PreconditionFailed)
    );
    client.delete(&url, &ok, &path, &second).await?;
    assert!(client.list(&url, &ok).await?.entries.is_empty());
    client.delete(&url, &ok, &path, &second).await?;

    // Suppression vue par le jeton suivant ; jeton expiré refusé.
    if let Some(token) = &after.sync_token {
        let changes = client.changes(&url, &ok, token).await?;
        assert_eq!(changes.removed, std::slice::from_ref(&path));
        lock(model).expire_tokens();
        assert_eq!(
            client.changes(&url, &ok, token).await,
            Err(CalDavError::InvalidSyncToken)
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Faux suivi
// ---------------------------------------------------------------------------

/// Agenda en ligne des comptes, dans le faux stockage de l'agenda.
#[derive(Debug, Default)]
pub struct FakeRemoteState {
    pub(crate) accounts: BTreeMap<AccountId, (RemoteCalendarSettings, Option<CalendarSyncRecord>)>,
    pub(crate) calendars: Vec<(AccountId, RemoteCalendarLink)>,
    resources: BTreeMap<(CalendarId, Href), ResourceLink>,
    /// Envoi des invitations annoncé par le serveur de chaque compte
    /// (`crate::calendar_scheduling_contracts`) ; ne vaut que tant que le
    /// compte est relié.
    pub(crate) scheduling: BTreeMap<AccountId, ServerScheduling>,
    /// Échec à rendre par la prochaine liaison (une seule fois).
    link_failure: Option<LinkFailure>,
    /// Après l'échec de la prochaine liaison, la relecture suivante des
    /// réglages échoue (une seule fois).
    unreadable_after_failed_link: bool,
    /// La prochaine relecture des réglages échoue (une seule fois).
    settings_unreadable: bool,
    /// Objets que la base ne peut plus relire (ligne abîmée) :
    /// [`InMemoryCalendarStore::make_unreadable`].
    unreadable_objects: std::collections::BTreeSet<(CalendarId, String)>,
}

/// Échec simulé d'une liaison du faux stockage
/// ([`InMemoryCalendarStore::fail_next_link`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkFailure {
    /// Rien n'est enregistré, une erreur est rendue.
    BeforeCommit,
    /// La liaison est enregistrée, puis une erreur est rendue (tâche de la
    /// base interrompue après la validation).
    AfterCommit,
}

impl InMemoryCalendarStore {
    /// L'objet `uid` de l'agenda `calendar` ne se relit plus, comme une
    /// ligne abîmée de la base : [`CalendarSyncStore::local_objects`] le
    /// rend à part, par son `UID`.
    pub fn make_unreadable(&self, calendar: CalendarId, uid: &str) {
        self.state()
            .remote
            .unreadable_objects
            .insert((calendar, uid.to_owned()));
    }

    /// La prochaine liaison échoue de la façon `failure`, une seule fois.
    pub fn fail_next_link(&self, failure: LinkFailure) {
        self.state().remote.link_failure = Some(failure);
    }

    /// Après l'échec de la prochaine liaison ([`Self::fail_next_link`]),
    /// la relecture suivante des réglages échoue, une seule fois.
    pub fn fail_settings_after_failed_link(&self) {
        self.state().remote.unreadable_after_failed_link = true;
    }
}

impl FakeRemoteState {
    /// Échec de liaison rendu : arme, s'il est demandé, l'échec de la
    /// relecture suivante des réglages.
    fn link_failed(&mut self) -> CalendarSyncStoreError {
        if std::mem::take(&mut self.unreadable_after_failed_link) {
            self.settings_unreadable = true;
        }
        interrupted()
    }
}

fn interrupted() -> CalendarSyncStoreError {
    CalendarSyncStoreError::Store(StoreError("tâche de la base interrompue".into()))
}

impl FakeRemoteState {
    /// Le compte est relié à un agenda en ligne.
    pub(crate) fn is_account_linked(&self, account: AccountId) -> bool {
        self.accounts.contains_key(&account)
    }

    /// Compte et droit d'écriture de l'agenda relié `calendar`.
    pub(crate) fn linked_calendar(&self, calendar: CalendarId) -> Option<(AccountId, bool)> {
        self.calendars
            .iter()
            .find(|(_, l)| l.calendar == calendar)
            .map(|(a, l)| (*a, l.writable))
    }

    pub(crate) fn is_read_only(&self, calendar: CalendarId) -> bool {
        self.calendars
            .iter()
            .any(|(_, l)| l.calendar == calendar && !l.writable)
    }

    fn is_linked(&self, calendar: CalendarId) -> bool {
        self.calendars.iter().any(|(_, l)| l.calendar == calendar)
    }

    pub(crate) fn object_deleted(&mut self, calendar: CalendarId, uid: &str) {
        let at = fake_clock();
        for ((c, _), link) in &mut self.resources {
            if *c == calendar
                && link.state == ResourceState::Linked
                && link.uid.as_deref() == Some(uid)
            {
                link.state = ResourceState::Deleted { at };
            }
        }
    }

    pub(crate) fn calendar_deleted(&mut self, calendar: CalendarId) {
        self.calendars.retain(|(_, l)| l.calendar != calendar);
        self.resources.retain(|(c, _), _| *c != calendar);
    }

    /// Les autres ressources reliées au même objet sont oubliées : un
    /// objet n'est relié qu'à une ressource.
    fn unlink_others(&mut self, calendar: CalendarId, uid: &str, keep: &Href) {
        self.resources.retain(|(c, h), l| {
            !(*c == calendar
                && h != keep
                && l.state == ResourceState::Linked
                && l.uid.as_deref() == Some(uid))
        });
    }
}

fn not_linked(state: &FakeRemoteState, calendar: CalendarId) -> Result<(), CalendarSyncStoreError> {
    if state.is_linked(calendar) {
        Ok(())
    } else {
        Err(CalendarSyncStoreError::NotLinked)
    }
}

impl InMemoryCalendarStore {
    /// Les agendas du compte `account` sont reliés depuis `seconds`
    /// secondes de plus (les objets écrits juste après la liaison le sont
    /// alors franchement après).
    pub fn backdate_links(&self, account: AccountId, seconds: i64) {
        for (a, link) in &mut self.state().remote.calendars {
            if *a == account {
                link.linked_at = link.linked_at.saturating_sub(seconds);
            }
        }
    }

    /// Base piégée : l'agenda relié `calendar` désigne désormais `url`,
    /// sans revalidation (comme une ligne SQLite modifiée hors de Norelly).
    pub fn tamper_link_url(&self, calendar: CalendarId, url: DavUrl) {
        for (_, link) in &mut self.state().remote.calendars {
            if link.calendar == calendar {
                link.url = url.clone();
            }
        }
    }
}

impl CalendarSyncStore for InMemoryCalendarStore {
    async fn linked_accounts(&self) -> Result<Vec<AccountId>, StoreError> {
        Ok(self.state().remote.accounts.keys().copied().collect())
    }

    async fn settings(
        &self,
        account: AccountId,
    ) -> Result<Option<RemoteCalendarSettings>, StoreError> {
        let mut state = self.state();
        if std::mem::take(&mut state.remote.settings_unreadable) {
            return Err(StoreError("lecture des réglages impossible".into()));
        }
        Ok(state.remote.accounts.get(&account).map(|(s, _)| s.clone()))
    }

    async fn link(
        &self,
        account: AccountId,
        settings: &RemoteCalendarSettings,
        links: &[PlannedLink],
    ) -> Result<Vec<RemoteCalendarLink>, CalendarSyncStoreError> {
        let (primary, failure) = {
            let mut state = self.state();
            if state.remote.accounts.contains_key(&account) {
                return Err(CalendarSyncStoreError::AlreadyLinked);
            }
            let failure = state.remote.link_failure.take();
            if failure == Some(LinkFailure::BeforeCommit) {
                return Err(state.remote.link_failed());
            }
            let primary = state
                .calendars
                .iter()
                .find(|c| c.primary && c.calendar.owner == CalendarOwner::Account(account))
                .map(|c| c.id)
                .ok_or(CalendarSyncStoreError::UnknownAccount)?;
            (primary, failure)
        };
        let mut out = Vec::with_capacity(links.len());
        for planned in links {
            let calendar = match &planned.target {
                LinkTarget::Primary => primary,
                LinkTarget::New(calendar) => {
                    self.create_calendar(calendar, false)
                        .await
                        .map_err(|e| CalendarSyncStoreError::Store(StoreError(e.to_string())))?
                        .id
                }
            };
            out.push(RemoteCalendarLink {
                calendar,
                url: planned.remote.url.collection(),
                writable: planned.remote.writable,
                supports_sync: planned.remote.supports_sync,
                state: CollectionState::default(),
                linked_at: fake_clock(),
            });
        }
        let mut state = self.state();
        state
            .remote
            .accounts
            .insert(account, (settings.clone(), None));
        state
            .remote
            .calendars
            .extend(out.iter().map(|l| (account, l.clone())));
        if failure == Some(LinkFailure::AfterCommit) {
            return Err(state.remote.link_failed());
        }
        Ok(out)
    }

    async fn unlink(&self, account: AccountId) -> Result<(), StoreError> {
        let mut state = self.state();
        state.remote.accounts.remove(&account);
        let gone: Vec<CalendarId> = state
            .remote
            .calendars
            .iter()
            .filter(|(a, _)| *a == account)
            .map(|(_, l)| l.calendar)
            .collect();
        for calendar in gone {
            state.remote.calendar_deleted(calendar);
        }
        Ok(())
    }

    async fn remote_calendars(
        &self,
        account: AccountId,
    ) -> Result<Vec<RemoteCalendarLink>, StoreError> {
        Ok(self
            .state()
            .remote
            .calendars
            .iter()
            .filter(|(a, _)| *a == account)
            .map(|(_, l)| l.clone())
            .collect())
    }

    async fn save_collection_state(
        &self,
        calendar: CalendarId,
        collection: &CollectionState,
    ) -> Result<(), CalendarSyncStoreError> {
        let mut state = self.state();
        let link = state
            .remote
            .calendars
            .iter_mut()
            .find(|(_, l)| l.calendar == calendar)
            .ok_or(CalendarSyncStoreError::NotLinked)?;
        link.1.state = collection.clone();
        Ok(())
    }

    async fn resources(&self, calendar: CalendarId) -> Result<Vec<ResourceLink>, StoreError> {
        Ok(self
            .state()
            .remote
            .resources
            .iter()
            .filter(|((c, _), _)| *c == calendar)
            .map(|(_, l)| l.clone())
            .collect())
    }

    async fn local_objects(&self, calendar: CalendarId) -> Result<LocalObjects, StoreError> {
        let state = self.state();
        let mut local = LocalObjects::readable(Vec::new());
        for (key, object) in state.objects.iter().filter(|((c, _), _)| *c == calendar) {
            if state.remote.unreadable_objects.contains(key) {
                local.unreadable.push(key.1.clone());
                continue;
            }
            let (revision, modified_at) = state.revisions.get(key).copied().unwrap_or((0, 0));
            local.objects.push(LocalObject {
                object: object.clone(),
                revision,
                modified_at,
            });
        }
        Ok(local)
    }

    async fn pull(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
        expected: Option<i64>,
        resource: &RemoteResource,
    ) -> Result<bool, CalendarSyncStoreError> {
        let mut state = self.state();
        not_linked(&state.remote, calendar)?;
        let key = (calendar, object.uid().to_owned());
        let current = state
            .objects
            .contains_key(&key)
            .then(|| state.revisions.get(&key).map_or(0, |r| r.0));
        if current != expected {
            return Ok(false);
        }
        state.objects.insert(key.clone(), object.clone());
        state.touch(calendar, object.uid());
        let revision = state.revisions.get(&key).map_or(0, |r| r.0);
        state
            .remote
            .unlink_others(calendar, object.uid(), &resource.href);
        state.remote.resources.insert(
            (calendar, resource.href.clone()),
            ResourceLink {
                href: resource.href.clone(),
                etag: resource.etag.clone(),
                uid: Some(object.uid().to_owned()),
                state: ResourceState::Linked,
                synced_revision: revision,
            },
        );
        Ok(true)
    }

    async fn remove_pulled(
        &self,
        calendar: CalendarId,
        uid: &str,
        expected: i64,
        href: &Href,
    ) -> Result<bool, CalendarSyncStoreError> {
        let mut state = self.state();
        not_linked(&state.remote, calendar)?;
        let key = (calendar, uid.to_owned());
        let current = state
            .objects
            .contains_key(&key)
            .then(|| state.revisions.get(&key).map_or(0, |r| r.0));
        if current != Some(expected) {
            return Ok(false);
        }
        state.objects.remove(&key);
        state.forget_object(calendar, uid);
        state.remote.resources.remove(&(calendar, href.clone()));
        Ok(true)
    }

    async fn save_resource(
        &self,
        calendar: CalendarId,
        link: &ResourceLink,
    ) -> Result<(), CalendarSyncStoreError> {
        let mut state = self.state();
        not_linked(&state.remote, calendar)?;
        let mut link = link.clone();
        if link.state == ResourceState::Linked {
            let present = link
                .uid
                .as_ref()
                .is_some_and(|uid| state.objects.contains_key(&(calendar, uid.clone())));
            if present {
                let uid = link.uid.clone().unwrap_or_default();
                state.remote.unlink_others(calendar, &uid, &link.href);
            } else {
                link.state = ResourceState::Ignored;
            }
        }
        state
            .remote
            .resources
            .insert((calendar, link.href.clone()), link);
        Ok(())
    }

    async fn forget_resource(&self, calendar: CalendarId, href: &Href) -> Result<(), StoreError> {
        self.state()
            .remote
            .resources
            .remove(&(calendar, href.clone()));
        Ok(())
    }

    async fn record_sync(
        &self,
        account: AccountId,
        record: &CalendarSyncRecord,
    ) -> Result<(), StoreError> {
        if let Some((_, last)) = self.state().remote.accounts.get_mut(&account) {
            *last = Some(record.clone());
        }
        Ok(())
    }

    async fn last_sync(
        &self,
        account: AccountId,
    ) -> Result<Option<CalendarSyncRecord>, StoreError> {
        Ok(self
            .state()
            .remote
            .accounts
            .get(&account)
            .and_then(|(_, r)| r.clone()))
    }
}

// ---------------------------------------------------------------------------
// Contrat du suivi
// ---------------------------------------------------------------------------

fn remote_calendar(path: &str, name: &str, writable: bool) -> RemoteCalendar {
    RemoteCalendar {
        url: dav_url(&format!("https://dav.example.com{path}")),
        name: name.to_owned(),
        color: None,
        events: true,
        tasks: false,
        writable,
        supports_sync: true,
    }
}

/// Réglages de test.
#[must_use]
pub fn sample_settings(user: &str) -> RemoteCalendarSettings {
    RemoteCalendarSettings::new(
        RemoteService::CalDav,
        dav_url("https://dav.example.com/dav/principals/u/"),
        norelly_domain::calendar::remote::DavUsername::parse(user)
            .unwrap_or_else(|e| panic!("{e}")),
    )
}

fn fail(what: &str) -> CalendarSyncStoreError {
    CalendarSyncStoreError::Store(StoreError(format!("contrat du suivi : {what}")))
}

fn store_error(e: CalendarStoreError) -> CalendarSyncStoreError {
    CalendarSyncStoreError::Store(StoreError(e.to_string()))
}

async fn revision_of<S: CalendarSyncStore>(
    store: &S,
    calendar: CalendarId,
    uid: &str,
) -> Result<Option<i64>, CalendarSyncStoreError> {
    Ok(store
        .local_objects(calendar)
        .await?
        .objects
        .into_iter()
        .find(|l| l.object.uid() == uid)
        .map(|l| l.revision))
}

async fn link_of<S: CalendarSyncStore>(
    store: &S,
    calendar: CalendarId,
    path: &str,
) -> Result<Option<ResourceLink>, CalendarSyncStoreError> {
    Ok(store
        .resources(calendar)
        .await?
        .into_iter()
        .find(|l| l.href.as_str() == path))
}

/// Contrat du suivi : `account` est un compte sans agenda principal ni
/// agenda en ligne.
pub async fn calendar_sync_store_contract<S>(
    store: &S,
    account: AccountId,
) -> Result<(), CalendarSyncStoreError>
where
    S: CalendarSyncStore + CalendarStore + CalendarQuery,
{
    assert!(store.linked_accounts().await?.is_empty());
    assert_eq!(store.settings(account).await?, None);
    let settings = sample_settings("u@example.com");
    let home = remote_calendar("/cal/home/", "Maison", true);
    let holidays = remote_calendar("/cal/holidays/", "Fériés", false);
    let new_calendar = Calendar {
        name: CalendarName::new("Fériés").unwrap_or_else(|e| panic!("{e}")),
        color: LabelColor::new(1, 2, 3),
        visible: true,
        owner: CalendarOwner::Account(account),
    };
    let planned = vec![
        PlannedLink {
            remote: home.clone(),
            target: LinkTarget::Primary,
        },
        PlannedLink {
            remote: holidays.clone(),
            target: LinkTarget::New(new_calendar.clone()),
        },
    ];

    // Sans agenda principal, rien n'est relié.
    assert_eq!(
        store.link(account, &settings, &planned).await,
        Err(CalendarSyncStoreError::UnknownAccount)
    );
    assert_eq!(store.settings(account).await?, None);
    let primary: StoredCalendar = store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}")),
                ..new_calendar.clone()
            },
            true,
        )
        .await
        .map_err(store_error)?;

    // Relier : principal et nouvel agenda, datés de la liaison.
    let before = fake_clock();
    let links = store.link(account, &settings, &planned).await?;
    let after = fake_clock();
    assert!(
        links
            .iter()
            .all(|l| (before..=after).contains(&l.linked_at)),
        "{links:?}"
    );
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].calendar, primary.id);
    assert_eq!(links[0].url, home.url);
    assert!(links[0].writable && !links[1].writable);
    assert_eq!(links[0].state, CollectionState::default());
    let read_only = links[1].calendar;
    let listed = store
        .calendars()
        .await
        .map_err(CalendarSyncStoreError::Store)?;
    let created = listed
        .iter()
        .find(|c| c.stored.id == read_only)
        .ok_or_else(|| fail("nouvel agenda"))?;
    assert_eq!(created.stored.calendar, new_calendar);
    assert!(!created.stored.primary);
    assert_eq!(store.settings(account).await?, Some(settings.clone()));
    assert_eq!(store.linked_accounts().await?, vec![account]);
    assert_eq!(store.remote_calendars(account).await?, links);
    assert_eq!(
        store.link(account, &settings, &planned).await,
        Err(CalendarSyncStoreError::AlreadyLinked)
    );

    // Un agenda en lecture seule refuse les écritures de l'agenda, pas
    // celles de la synchronisation.
    let pulled = single_event(
        "ferie@example.com",
        paris(
            norelly_domain::calendar::time::Date::new(2025, 7, 14)
                .unwrap_or_else(|e| panic!("{e}")),
            0,
            0,
        ),
    );
    assert_eq!(
        store.create_object(read_only, &pulled).await,
        Err(CalendarStoreError::ReadOnlyCalendar)
    );
    let ferie = RemoteResource {
        href: href("/cal/holidays/ferie.ics"),
        etag: etag("\"1\""),
    };
    assert!(store.pull(read_only, &pulled, None, &ferie).await?);
    assert_eq!(
        store.delete_object(read_only, "ferie@example.com").await,
        Err(CalendarStoreError::ReadOnlyCalendar)
    );

    // Reprise : objet et lien d'un seul tenant, à la révision écrite.
    let cal = primary.id;
    let a = single_event(
        "a@example.com",
        paris(
            norelly_domain::calendar::time::Date::new(2025, 6, 2).unwrap_or_else(|e| panic!("{e}")),
            9,
            0,
        ),
    );
    let res_a = RemoteResource {
        href: href("/cal/home/a.ics"),
        etag: etag("\"1\""),
    };
    assert!(store.pull(cal, &a, None, &res_a).await?);
    assert!(
        !store.pull(cal, &a, None, &res_a).await?,
        "création sur un objet présent"
    );
    let revision = revision_of(store, cal, "a@example.com")
        .await?
        .ok_or_else(|| fail("objet repris"))?;
    let link = link_of(store, cal, "/cal/home/a.ics")
        .await?
        .ok_or_else(|| fail("lien"))?;
    assert_eq!(link.state, ResourceState::Linked);
    assert_eq!(link.uid.as_deref(), Some("a@example.com"));
    assert_eq!(link.synced_revision, revision);
    assert_eq!(
        store
            .object(cal, "a@example.com")
            .await
            .map_err(CalendarSyncStoreError::Store)?,
        Some(a.clone())
    );

    // Objets tous lisibles : rien n'est rendu à part.
    let all = store.local_objects(cal).await?;
    assert!(all.unreadable.is_empty() && !all.unnamed, "{all:?}");

    // Modification ici : nouvelle révision, datée.
    store.replace_object(cal, &a).await.map_err(store_error)?;
    let local = store
        .local_objects(cal)
        .await?
        .objects
        .into_iter()
        .find(|l| l.object.uid() == "a@example.com")
        .ok_or_else(|| fail("objet local"))?;
    assert_ne!(local.revision, revision);
    assert!(local.modified_at > 1_700_000_000, "{}", local.modified_at);

    // Reprise conditionnelle : révision périmée refusée.
    let res_a2 = RemoteResource {
        etag: etag("\"2\""),
        ..res_a.clone()
    };
    assert!(!store.pull(cal, &a, Some(revision), &res_a2).await?);
    assert_eq!(
        link_of(store, cal, "/cal/home/a.ics")
            .await?
            .map(|l| l.etag),
        Some(etag("\"1\""))
    );
    assert!(store.pull(cal, &a, Some(local.revision), &res_a2).await?);

    // Ressource déplacée : l'ancienne n'est plus reliée.
    let moved = RemoteResource {
        href: href("/cal/home/a-moved.ics"),
        etag: etag("\"3\""),
    };
    let current = revision_of(store, cal, "a@example.com")
        .await?
        .ok_or_else(|| fail("révision"))?;
    store
        .save_resource(
            cal,
            &ResourceLink {
                href: moved.href.clone(),
                etag: moved.etag.clone(),
                uid: Some("a@example.com".into()),
                state: ResourceState::Linked,
                synced_revision: current,
            },
        )
        .await?;
    assert!(
        link_of(store, cal, "/cal/home/a.ics")
            .await?
            .is_none_or(|l| l.state != ResourceState::Linked)
    );
    store.forget_resource(cal, &res_a.href).await?;

    // Suppression ici d'un objet relié : sa ressource est datée.
    store
        .delete_object(cal, "a@example.com")
        .await
        .map_err(store_error)?;
    let deleted = link_of(store, cal, "/cal/home/a-moved.ics")
        .await?
        .ok_or_else(|| fail("ressource gardée"))?;
    assert!(
        matches!(deleted.state, ResourceState::Deleted { at } if at > 1_700_000_000),
        "{deleted:?}"
    );
    store.forget_resource(cal, &moved.href).await?;
    assert!(
        link_of(store, cal, "/cal/home/a-moved.ics")
            .await?
            .is_none()
    );

    // Ressource laissée de côté ; reliée à un objet absent : laissée de
    // côté aussi.
    let todo = ResourceLink {
        href: href("/cal/home/todo.ics"),
        etag: etag("\"t\""),
        uid: None,
        state: ResourceState::Ignored,
        synced_revision: 0,
    };
    store.save_resource(cal, &todo).await?;
    assert_eq!(link_of(store, cal, "/cal/home/todo.ics").await?, Some(todo));
    store
        .save_resource(
            cal,
            &ResourceLink {
                href: href("/cal/home/ghost.ics"),
                etag: etag("\"g\""),
                uid: Some("absent@example.com".into()),
                state: ResourceState::Linked,
                synced_revision: 1,
            },
        )
        .await?;
    assert_eq!(
        link_of(store, cal, "/cal/home/ghost.ics")
            .await?
            .map(|l| l.state),
        Some(ResourceState::Ignored)
    );

    // Suppression reprise : conditionnelle.
    let b = single_event(
        "b@example.com",
        paris(
            norelly_domain::calendar::time::Date::new(2025, 6, 3).unwrap_or_else(|e| panic!("{e}")),
            9,
            0,
        ),
    );
    let res_b = RemoteResource {
        href: href("/cal/home/b.ics"),
        etag: etag("\"1\""),
    };
    assert!(store.pull(cal, &b, None, &res_b).await?);
    let rb = revision_of(store, cal, "b@example.com")
        .await?
        .ok_or_else(|| fail("b"))?;
    assert!(
        !store
            .remove_pulled(cal, "b@example.com", rb + 100, &res_b.href)
            .await?
    );
    assert!(
        store
            .remove_pulled(cal, "b@example.com", rb, &res_b.href)
            .await?
    );
    assert_eq!(revision_of(store, cal, "b@example.com").await?, None);
    assert!(link_of(store, cal, "/cal/home/b.ics").await?.is_none());

    // État de l'agenda du serveur.
    let collection = CollectionState {
        ctag: CTag::parse("\"c9\""),
        sync_token: SyncToken::parse("https://example.com/sync/9"),
    };
    store.save_collection_state(cal, &collection).await?;
    assert_eq!(store.remote_calendars(account).await?[0].state, collection);

    // Dernière synchronisation.
    assert_eq!(store.last_sync(account).await?, None);
    let record = CalendarSyncRecord {
        at: 42,
        outcome: Ok(CalendarSyncReport {
            pulled: 1,
            pushed: 2,
            skipped: 3,
        }),
    };
    store.record_sync(account, &record).await?;
    assert_eq!(store.last_sync(account).await?, Some(record));
    let failed = CalendarSyncRecord {
        at: 43,
        outcome: Err(SyncFailure::Unauthorized),
    };
    store.record_sync(account, &failed).await?;
    assert_eq!(store.last_sync(account).await?, Some(failed));

    // Supprimer un agenda relié oublie son lien.
    store
        .delete_calendar(read_only)
        .await
        .map_err(store_error)?;
    assert_eq!(store.remote_calendars(account).await?.len(), 1);

    // Délier : agendas et objets gardés, redevenus modifiables.
    store.unlink(account).await?;
    assert_eq!(store.settings(account).await?, None);
    assert!(store.remote_calendars(account).await?.is_empty());
    assert!(store.linked_accounts().await?.is_empty());
    assert_eq!(store.last_sync(account).await?, None);
    assert!(store.resources(cal).await?.is_empty());
    store.unlink(account).await?;
    assert!(
        store
            .calendars()
            .await
            .map_err(CalendarSyncStoreError::Store)?
            .iter()
            .any(|c| c.stored.id == cal)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caldav_server::CalDavModel;

    #[tokio::test]
    async fn in_memory_store_passes_contract() -> Result<(), CalendarSyncStoreError> {
        let store = InMemoryCalendarStore::default();
        let account = AccountId::new(1).unwrap_or_else(|e| panic!("{e}"));
        calendar_sync_store_contract(&store, account).await
    }

    #[tokio::test]
    async fn fake_client_passes_contract() -> Result<(), CalDavError> {
        let model = Arc::new(Mutex::new(CalDavModel::new()));
        {
            let mut m = lock(&model);
            m.add_calendar("/dav/calendars/u/home/", "Maison", true, true);
            m.add_calendar("/dav/calendars/u/tasks/", "Tâches", false, true);
        }
        let client = FakeCalDavClient::new(Arc::clone(&model), "u@example.com", "secret");
        caldav_client_contract(
            &client,
            &model,
            &dav_url("https://dav.example.com/"),
            "/dav/calendars/u/home/",
            "u@example.com",
            "secret",
        )
        .await
    }
}
