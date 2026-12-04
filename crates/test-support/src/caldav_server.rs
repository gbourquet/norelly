//! Faux serveur CalDAV (ADR-019) : agendas en mémoire ([`CalDavModel`]),
//! lus directement par le faux client
//! ([`crate::calendar_sync_contracts::FakeCalDavClient`]) ou servis en
//! HTTPS (certificat d'une autorité de test).
//!
//! Le modèle suit un serveur réel : agendas (collections) sous
//! `/dav/calendars/<user>/`, objets par chemin, ETag changée à chaque
//! écriture, étiquette `getctag` et jeton `sync-token` de chaque agenda,
//! écritures conditionnelles (`If-Match`, `If-None-Match: *`).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

pub use crate::carddav_server::{LoggedRequest, ModelError, RawResponse};
use crate::carddav_server::{
    Request, base64, escape, lock, prop_response, read_request, requested_hrefs, status, xml,
};
use crate::certs::{CertError, TestCa};
use crate::freebusy_contracts::FreeBusyModel;

/// Objet d'un faux agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredObject {
    pub etag: String,
    pub data: String,
}

/// Faux agenda.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelCalendar {
    pub name: String,
    /// Couleur Apple (`#RRGGBBAA`), si donnée.
    pub color: Option<String>,
    /// Composants acceptés (`VEVENT`, `VTODO`).
    pub components: Vec<String>,
    pub writable: bool,
    /// Boîte de réception d'agenda (`schedule-inbox`, RFC 6638) : pas un
    /// agenda proposé à la découverte.
    pub schedule_inbox: bool,
    /// Objets, par chemin absolu.
    pub objects: BTreeMap<String, StoredObject>,
    /// Numéro de la dernière écriture de chaque chemin (supprimé compris).
    history: BTreeMap<String, u64>,
    /// Dernière écriture dans l'agenda (`getctag`, `sync-token`).
    version: u64,
}

/// Jeton de synchronisation refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidToken;

/// Changements depuis un jeton : chemins changés (et leur ETag), chemins
/// supprimés, nouveau jeton.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelChanges {
    pub changed: Vec<(String, String)>,
    pub removed: Vec<String>,
    pub token: String,
}

/// Agendas distants en mémoire, partagés par le faux serveur et le faux
/// client.
#[derive(Debug, Default)]
pub struct CalDavModel {
    /// Agendas, par chemin de collection (terminé par `/`).
    pub calendars: BTreeMap<String, ModelCalendar>,
    /// Agenda par défaut (`schedule-default-calendar-URL`).
    pub default_calendar: Option<String>,
    /// Le serveur annonce `sync-collection`.
    pub supports_sync: bool,
    /// Jetons d'avant ce numéro refusés (`valid-sync-token`).
    pub token_floor: u64,
    /// Partage des agendas et invitations reçues
    /// ([`crate::caldav_sharing`]).
    pub sharing: crate::caldav_sharing::SharingModel,
    /// Le serveur annonce `calendar-auto-schedule` (RFC 6638).
    pub auto_schedule: bool,
    /// Boîte de réception d'agenda (chemin), aussi dans `calendars`.
    pub inbox: Option<String>,
    /// Boîte d'envoi d'agenda (chemin).
    pub outbox: Option<String>,
    /// Adresses du compte (`calendar-user-address-set`), telles quelles.
    pub addresses: Vec<String>,
    next: u64,
}

const TOKEN_PREFIX: &str = "https://norelly.test/sync/";

impl CalDavModel {
    /// Modèle vide, `sync-collection` annoncé.
    #[must_use]
    pub fn new() -> Self {
        Self {
            supports_sync: true,
            ..Self::default()
        }
    }

    /// Ajoute un agenda vide au chemin `path` (collection).
    pub fn add_calendar(&mut self, path: &str, name: &str, events: bool, writable: bool) {
        let components = if events {
            vec!["VEVENT".to_owned(), "VTODO".to_owned()]
        } else {
            vec!["VTODO".to_owned()]
        };
        self.calendars.insert(
            path.to_owned(),
            ModelCalendar {
                name: name.to_owned(),
                components,
                writable,
                ..ModelCalendar::default()
            },
        );
    }

    /// Le serveur envoie les invitations du compte d'adresse `address` :
    /// `calendar-auto-schedule`, boîtes de réception et d'envoi sous
    /// `/dav/calendars/<user>/`.
    pub fn enable_scheduling(&mut self, user: &str, address: &str) {
        let inbox = format!("/dav/calendars/{user}/inbox/");
        self.calendars.insert(
            inbox.clone(),
            ModelCalendar {
                name: "Inbox".to_owned(),
                components: vec!["VEVENT".to_owned()],
                writable: true,
                schedule_inbox: true,
                ..ModelCalendar::default()
            },
        );
        self.auto_schedule = true;
        self.inbox = Some(inbox);
        self.outbox = Some(format!("/dav/calendars/{user}/outbox/"));
        self.addresses = vec![
            format!("mailto:{address}"),
            format!("/dav/principals/{user}/"),
        ];
    }

    /// Valeurs de l'en-tête `DAV` du serveur.
    #[must_use]
    pub fn dav_header(&self) -> String {
        if self.auto_schedule {
            "1, 2, 3, calendar-access, calendar-auto-schedule".to_owned()
        } else {
            "1, 2, 3, calendar-access".to_owned()
        }
    }

    /// Chemin de l'agenda qui contient `path`.
    fn calendar_of(&self, path: &str) -> Option<String> {
        self.calendars
            .keys()
            .find(|c| path.len() > c.len() && path.starts_with(c.as_str()))
            .cloned()
    }

    fn bump(&mut self, calendar: &str, path: &str) {
        self.next += 1;
        let n = self.next;
        if let Some(c) = self.calendars.get_mut(calendar) {
            c.history.insert(path.to_owned(), n);
            c.version = n;
        }
    }

    /// Ajoute ou remplace un objet sans condition ; renvoie son ETag
    /// (`None` hors d'un agenda).
    pub fn put(&mut self, path: &str, data: &str) -> Option<String> {
        let calendar = self.calendar_of(path)?;
        self.bump(&calendar, path);
        let etag = format!("\"e{}\"", self.next);
        self.calendars.get_mut(&calendar)?.objects.insert(
            path.to_owned(),
            StoredObject {
                etag: etag.clone(),
                data: data.to_owned(),
            },
        );
        Some(etag)
    }

    /// Objet au chemin `path`.
    #[must_use]
    pub fn object(&self, path: &str) -> Option<&StoredObject> {
        let calendar = self.calendar_of(path)?;
        self.calendars.get(&calendar)?.objects.get(path)
    }

    /// Écriture conditionnelle : `if_match` (version attendue) ou, sans
    /// elle, objet absent exigé.
    pub fn put_if(
        &mut self,
        path: &str,
        if_match: Option<&str>,
        data: &str,
    ) -> Result<String, ModelError> {
        let current = self.object(path).map(|o| o.etag.as_str());
        match (if_match, current) {
            (None, None) => {}
            (Some(expected), Some(current)) if expected == current => {}
            (Some(_), None) => return Err(ModelError::NotFound),
            _ => return Err(ModelError::Precondition),
        }
        self.put(path, data).ok_or(ModelError::NotFound)
    }

    /// Supprime sans condition (sans effet si absent).
    pub fn remove(&mut self, path: &str) {
        if let Some(calendar) = self.calendar_of(path)
            && self
                .calendars
                .get_mut(&calendar)
                .and_then(|c| c.objects.remove(path))
                .is_some()
        {
            self.bump(&calendar, path);
        }
    }

    /// Suppression conditionnelle.
    pub fn delete_if(&mut self, path: &str, if_match: &str) -> Result<(), ModelError> {
        match self.object(path) {
            None => Err(ModelError::NotFound),
            Some(o) if o.etag != if_match => Err(ModelError::Precondition),
            Some(_) => {
                self.remove(path);
                Ok(())
            }
        }
    }

    /// Objets de l'agenda `calendar` et leur ETag.
    #[must_use]
    pub fn list(&self, calendar: &str) -> Vec<(String, String)> {
        self.calendars
            .get(calendar)
            .map(|c| {
                c.objects
                    .iter()
                    .map(|(p, o)| (p.clone(), o.etag.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Étiquette `getctag` de l'agenda.
    #[must_use]
    pub fn ctag(&self, calendar: &str) -> Option<String> {
        self.calendars
            .get(calendar)
            .map(|c| format!("\"c{}\"", c.version))
    }

    /// Jeton actuel de l'agenda.
    #[must_use]
    pub fn token(&self, calendar: &str) -> Option<String> {
        self.calendars
            .get(calendar)
            .map(|_| format!("{TOKEN_PREFIX}{}", self.next))
    }

    /// Changements de l'agenda depuis `token`.
    pub fn changes_since(&self, calendar: &str, token: &str) -> Result<ModelChanges, InvalidToken> {
        let since: u64 = token
            .strip_prefix(TOKEN_PREFIX)
            .and_then(|n| n.parse().ok())
            .filter(|n| *n >= self.token_floor && *n <= self.next)
            .ok_or(InvalidToken)?;
        let c = self.calendars.get(calendar).ok_or(InvalidToken)?;
        let mut out = ModelChanges {
            token: format!("{TOKEN_PREFIX}{}", self.next),
            ..ModelChanges::default()
        };
        for (path, at) in &c.history {
            if *at <= since {
                continue;
            }
            match c.objects.get(path) {
                Some(o) => out.changed.push((path.clone(), o.etag.clone())),
                None => out.removed.push(path.clone()),
            }
        }
        Ok(out)
    }

    /// Refuse désormais tous les jetons donnés jusqu'ici.
    pub fn expire_tokens(&mut self) {
        self.token_floor = self.next + 1;
    }
}

// ---------------------------------------------------------------------------
// Serveur HTTPS
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct Shared {
    model: Arc<Mutex<CalDavModel>>,
    user: String,
    authorization: String,
    etag_on_put: Mutex<bool>,
    overrides: Mutex<HashMap<(String, String), RawResponse>>,
    log: Mutex<Vec<LoggedRequest>>,
    /// Boîte d'envoi et disponibilités des utilisateurs (RFC 6638).
    free_busy: Arc<Mutex<FreeBusyModel>>,
}

/// Faux serveur CalDAV en HTTPS sur `127.0.0.1`, nommé `localhost`.
///
/// Chemin de découverte d'un serveur réel : `/.well-known/caldav`
/// redirige vers `/dav/`, qui désigne le principal
/// `/dav/principals/<user>/`, dont le dossier des agendas est
/// `/dav/calendars/<user>/` ; ce dossier liste les agendas du modèle et
/// une boîte de réception qui désigne l'agenda par défaut. Objets par
/// `PROPFIND`, `REPORT calendar-multiget` et `sync-collection`, `PUT`
/// (`If-Match`, `If-None-Match: *`) et `DELETE` (`If-Match`). Identifiants
/// en HTTP Basic, demandés par 401. Disponibilités (RFC 6638) : le
/// principal annonce la boîte d'envoi du [`FreeBusyModel`] s'il en a une ;
/// un `POST` `text/calendar` vers elle reçoit un `schedule-response`.
#[derive(Debug, Clone)]
pub struct FakeCalDavServer {
    shared: Arc<Shared>,
    port: u16,
}

impl FakeCalDavServer {
    /// Démarre le serveur sur le modèle `model` ; son certificat est émis
    /// par `ca` pour `localhost`.
    pub async fn start(
        ca: &TestCa,
        user: &str,
        password: &str,
        model: Arc<Mutex<CalDavModel>>,
    ) -> Result<Self, CertError> {
        let config = ca.issue(&["localhost"])?.server_config()?;
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| CertError::Rustls(rustls::Error::General(e.to_string())))?;
        let port = listener
            .local_addr()
            .map_err(|e| CertError::Rustls(rustls::Error::General(e.to_string())))?
            .port();
        let shared = Arc::new(Shared {
            model,
            user: user.to_owned(),
            authorization: format!("Basic {}", base64(format!("{user}:{password}").as_bytes())),
            etag_on_put: Mutex::new(true),
            overrides: Mutex::new(HashMap::new()),
            log: Mutex::new(Vec::new()),
            free_busy: Arc::new(Mutex::new(FreeBusyModel::default())),
        });
        let acceptor = TlsAcceptor::from(config);
        let server = Arc::clone(&shared);
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                let shared = Arc::clone(&server);
                tokio::spawn(async move {
                    if let Ok(stream) = acceptor.accept(tcp).await {
                        let _ = serve(stream, &shared).await;
                    }
                });
            }
        });
        Ok(Self { shared, port })
    }

    /// Adresse du serveur (racine).
    #[must_use]
    pub fn url(&self) -> String {
        format!("https://localhost:{}/", self.port)
    }

    /// Dossier des agendas de l'utilisateur.
    #[must_use]
    pub fn home_path(&self) -> String {
        format!("/dav/calendars/{}/", self.shared.user)
    }

    /// Modèle partagé.
    #[must_use]
    pub fn model(&self) -> Arc<Mutex<CalDavModel>> {
        Arc::clone(&self.shared.model)
    }

    /// Boîte d'envoi et disponibilités servies (aucune boîte d'abord).
    #[must_use]
    pub fn free_busy(&self) -> Arc<Mutex<FreeBusyModel>> {
        Arc::clone(&self.shared.free_busy)
    }

    /// ETag rendue (ou non) après un `PUT`.
    pub fn set_etag_on_put(&self, on: bool) {
        *lock(&self.shared.etag_on_put) = on;
    }

    /// Réponse imposée pour `method` sur `path`.
    pub fn override_response(&self, method: &str, path: &str, response: RawResponse) {
        lock(&self.shared.overrides).insert((method.to_owned(), path.to_owned()), response);
    }

    /// Requêtes reçues.
    #[must_use]
    pub fn requests(&self) -> Vec<LoggedRequest> {
        lock(&self.shared.log).clone()
    }
}

fn caldav_multistatus(responses: &str, token: Option<&str>) -> RawResponse {
    let token = token.map_or_else(String::new, |t| {
        format!("<d:sync-token>{}</d:sync-token>", escape(t))
    });
    xml(
        207,
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<d:multistatus xmlns:d=\"DAV:\" \
             xmlns:c=\"urn:ietf:params:xml:ns:caldav\" xmlns:cs=\"http://calendarserver.org/ns/\" \
             xmlns:a=\"http://apple.com/ns/ical/\">{responses}{token}</d:multistatus>"
        ),
    )
}

/// Boîtes d'agenda et adresses de l'utilisateur (RFC 6638), si données.
fn scheduling_props(model: &CalDavModel) -> String {
    let mut props = String::new();
    if let Some(inbox) = &model.inbox {
        props.push_str(&format!(
            "<c:schedule-inbox-URL><d:href>{}</d:href></c:schedule-inbox-URL>",
            escape(inbox)
        ));
    }
    if let Some(outbox) = &model.outbox {
        props.push_str(&format!(
            "<c:schedule-outbox-URL><d:href>{}</d:href></c:schedule-outbox-URL>",
            escape(outbox)
        ));
    }
    if !model.addresses.is_empty() {
        props.push_str("<c:calendar-user-address-set>");
        for address in &model.addresses {
            props.push_str(&format!("<d:href>{}</d:href>", escape(address)));
        }
        props.push_str("</c:calendar-user-address-set>");
    }
    props
}

/// Boîte d'envoi des disponibilités, si le modèle en annonce une.
fn free_busy_outbox(shared: &Shared) -> String {
    lock(&shared.free_busy)
        .outbox
        .as_ref()
        .map_or_else(String::new, |o| {
            format!(
                "<c:schedule-outbox-URL><d:href>{}</d:href></c:schedule-outbox-URL>",
                escape(o)
            )
        })
}

/// Propriétés d'un agenda du modèle.
fn calendar_props(model: &CalDavModel, path: &str, calendar: &ModelCalendar) -> String {
    let kind = if calendar.schedule_inbox {
        "<c:schedule-inbox/>"
    } else {
        "<c:calendar/>"
    };
    let mut props = format!(
        "<d:resourcetype><d:collection/>{kind}</d:resourcetype>\
         <d:displayname>{}</d:displayname>",
        escape(&calendar.name)
    );
    if let Some(color) = &calendar.color {
        props.push_str(&format!(
            "<a:calendar-color>{}</a:calendar-color>",
            escape(color)
        ));
    }
    props.push_str("<c:supported-calendar-component-set>");
    for comp in &calendar.components {
        props.push_str(&format!("<c:comp name=\"{}\"/>", escape(comp)));
    }
    props.push_str("</c:supported-calendar-component-set><d:current-user-privilege-set>");
    props.push_str("<d:privilege><d:read/></d:privilege>");
    if calendar.writable {
        props.push_str(
            "<d:privilege><d:write/></d:privilege><d:privilege><d:write-content/></d:privilege>",
        );
    }
    props.push_str("</d:current-user-privilege-set>");
    if let Some(ctag) = model.ctag(path) {
        props.push_str(&format!("<cs:getctag>{}</cs:getctag>", escape(&ctag)));
    }
    if model.supports_sync {
        props.push_str(
            "<d:supported-report-set><d:supported-report><d:report><d:sync-collection/>\
             </d:report></d:supported-report></d:supported-report-set>",
        );
        if let Some(token) = model.token(path) {
            props.push_str(&format!("<d:sync-token>{}</d:sync-token>", escape(&token)));
        }
    }
    props
}

/// Texte de l'élément `name` dans `body`.
fn element_text(body: &str, name: &str) -> Option<String> {
    let start = body.find(&format!("{name}>"))? + name.len() + 1;
    let end = start + body[start..].find('<')?;
    Some(body[start..end].replace("&amp;", "&"))
}

fn not_found_response(href: &str) -> String {
    format!(
        "<d:response><d:href>{}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>",
        escape(href)
    )
}

fn handle(request: &Request, shared: &Shared) -> RawResponse {
    if let Some(r) = lock(&shared.overrides).get(&(request.method.clone(), request.path.clone())) {
        return r.clone();
    }
    if request.header("authorization") != Some(shared.authorization.as_str()) {
        return RawResponse {
            status: 401,
            headers: vec![(
                "WWW-Authenticate".into(),
                "Basic realm=\"norelly-test\"".into(),
            )],
            body: Vec::new(),
        };
    }
    let user = &shared.user;
    let principal = format!("/dav/principals/{user}/");
    let home = format!("/dav/calendars/{user}/");
    let inbox = format!("{home}inbox/");
    let depth = request.header("depth").unwrap_or("0");
    let path = request.path.as_str();
    let body = String::from_utf8_lossy(&request.body).into_owned();
    let mut model = lock(&shared.model);
    let calendar = model.calendar_of(path);
    if let Some(response) = crate::caldav_sharing::serve_sharing(request, user, &mut model) {
        return response;
    }
    match request.method.as_str() {
        "PROPFIND" if path == "/.well-known/caldav" => RawResponse {
            status: 301,
            headers: vec![("Location".into(), "/dav/".into())],
            body: Vec::new(),
        },
        "PROPFIND" if path == "/dav/" || path == "/" => caldav_multistatus(
            &prop_response(
                path,
                &format!(
                    "<d:current-user-principal><d:href>{principal}</d:href></d:current-user-principal>\
                     <d:resourcetype><d:collection/></d:resourcetype>"
                ),
            ),
            None,
        ),
        "PROPFIND" if path == principal => caldav_multistatus(
            &prop_response(
                path,
                &format!(
                    "<c:calendar-home-set><d:href>{home}</d:href></c:calendar-home-set>\
                     <d:resourcetype><d:principal/></d:resourcetype>{}",
                    scheduling_props(&model) + &free_busy_outbox(shared)
                ),
            ),
            None,
        ),
        "OPTIONS" => RawResponse {
            status: 200,
            headers: vec![("DAV".into(), model.dav_header())],
            body: Vec::new(),
        },
        "POST" if lock(&shared.free_busy).outbox.as_deref() == Some(path) => {
            if !request
                .header("content-type")
                .is_some_and(|t| t.starts_with("text/calendar"))
            {
                return status(415);
            }
            let answers = lock(&shared.free_busy).answer(&body);
            let mut out = String::new();
            for answer in answers {
                out.push_str(&format!(
                    "<c:response><c:recipient><d:href>{}</d:href></c:recipient>\
                     <c:request-status>{}</c:request-status>",
                    escape(&answer.recipient),
                    escape(&answer.status)
                ));
                if let Some(data) = &answer.data {
                    out.push_str(&format!(
                        "<c:calendar-data>{}</c:calendar-data>",
                        escape(data).replace('\r', "&#13;")
                    ));
                }
                out.push_str("</c:response>");
            }
            xml(
                200,
                format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<c:schedule-response \
                     xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\">{out}\
                     </c:schedule-response>"
                ),
            )
        }
        "PROPFIND" if path == home => {
            let mut out = prop_response(&home, "<d:resourcetype><d:collection/></d:resourcetype>");
            if depth == "1" {
                for (calendar_path, calendar) in &model.calendars {
                    if calendar.schedule_inbox {
                        continue;
                    }
                    out.push_str(&prop_response(
                        calendar_path,
                        &calendar_props(&model, calendar_path, calendar),
                    ));
                }
                let default = model.default_calendar.as_ref().map_or_else(String::new, |d| {
                    format!(
                        "<c:schedule-default-calendar-URL><d:href>{}</d:href></c:schedule-default-calendar-URL>",
                        escape(d)
                    )
                });
                out.push_str(&prop_response(
                    &inbox,
                    &format!(
                        "<d:resourcetype><d:collection/><c:schedule-inbox/></d:resourcetype>{default}"
                    ),
                ));
            }
            caldav_multistatus(&out, None)
        }
        "PROPFIND" if model.calendars.contains_key(path) => {
            let Some(c) = model.calendars.get(path) else {
                return status(404);
            };
            let mut out = prop_response(path, &calendar_props(&model, path, c));
            if depth == "1" {
                for (href, object) in model.list(path) {
                    out.push_str(&prop_response(
                        &href,
                        &format!(
                            "<d:getetag>{}</d:getetag><d:resourcetype/>",
                            escape(&object)
                        ),
                    ));
                }
            }
            caldav_multistatus(&out, None)
        }
        "REPORT" if model.calendars.contains_key(path) && body.contains("sync-collection") => {
            let token = element_text(&body, "sync-token").unwrap_or_default();
            match model.changes_since(path, &token) {
                Ok(changes) => {
                    let mut out = String::new();
                    for (href, etag) in &changes.changed {
                        out.push_str(&prop_response(
                            href,
                            &format!("<d:getetag>{}</d:getetag>", escape(etag)),
                        ));
                    }
                    for href in &changes.removed {
                        out.push_str(&not_found_response(href));
                    }
                    caldav_multistatus(&out, Some(&changes.token))
                }
                Err(InvalidToken) => xml(
                    403,
                    "<?xml version=\"1.0\"?><d:error xmlns:d=\"DAV:\"><d:valid-sync-token/></d:error>"
                        .to_owned(),
                ),
            }
        }
        "REPORT" if model.calendars.contains_key(path) => {
            let mut out = String::new();
            for href in requested_hrefs(&body) {
                match model.object(&href) {
                    Some(object) => out.push_str(&prop_response(
                        &href,
                        &format!(
                            "<d:getetag>{}</d:getetag><c:calendar-data>{}</c:calendar-data>",
                            escape(&object.etag),
                            escape(&object.data)
                        ),
                    )),
                    None => out.push_str(&not_found_response(&href)),
                }
            }
            caldav_multistatus(&out, None)
        }
        "GET" if calendar.is_some() => match model.object(path) {
            Some(object) => RawResponse {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "text/calendar".into()),
                    ("ETag".into(), object.etag.clone()),
                ],
                body: object.data.clone().into_bytes(),
            },
            None => status(404),
        },
        "PUT" | "DELETE" if calendar.is_some() => {
            let writable = calendar
                .as_ref()
                .and_then(|c| model.calendars.get(c))
                .is_some_and(|c| c.writable);
            if !writable {
                return status(403);
            }
            let if_match = request.header("if-match");
            if request.method == "DELETE" {
                let Some(if_match) = if_match else {
                    return status(428);
                };
                return match model.delete_if(path, if_match) {
                    Ok(()) => status(204),
                    Err(ModelError::NotFound) => status(404),
                    Err(ModelError::Precondition) => status(412),
                };
            }
            let none_match = request.header("if-none-match") == Some("*");
            if if_match.is_none() && !none_match {
                // Écriture inconditionnelle : jamais faite par le client.
                return status(428);
            }
            match model.put_if(path, if_match, &body) {
                Ok(etag) => {
                    let mut headers = Vec::new();
                    if *lock(&shared.etag_on_put) {
                        headers.push(("ETag".into(), etag));
                    }
                    RawResponse {
                        status: if if_match.is_some() { 204 } else { 201 },
                        headers,
                        body: Vec::new(),
                    }
                }
                Err(_) => status(412),
            }
        }
        _ => status(404),
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    shared: &Shared,
) -> std::io::Result<()> {
    while let Some(request) = read_request(&mut stream).await {
        lock(&shared.log).push(LoggedRequest {
            method: request.method.clone(),
            path: request.path.clone(),
            authorized: request.header("authorization").is_some(),
        });
        let response = handle(&request, shared);
        let mut head = format!("HTTP/1.1 {} X\r\n", response.status);
        for (name, value) in &response.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str(&format!("Content-Length: {}\r\n\r\n", response.body.len()));
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(&response.body).await?;
        stream.flush().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_follow_etags_and_tokens() {
        let mut model = CalDavModel::new();
        model.add_calendar("/dav/calendars/u/home/", "Maison", true, true);
        let start = model.token("/dav/calendars/u/home/").unwrap_or_default();
        let a = model
            .put_if("/dav/calendars/u/home/a.ics", None, "A")
            .unwrap_or_default();
        assert_eq!(
            model.put_if("/dav/calendars/u/home/a.ics", None, "A"),
            Err(ModelError::Precondition)
        );
        assert_eq!(
            model.put_if("/dav/calendars/u/home/b.ics", Some("\"x\""), "B"),
            Err(ModelError::NotFound)
        );
        assert!(model.put("/elsewhere/x.ics", "X").is_none());
        model.put("/dav/calendars/u/home/b.ics", "B");
        assert_eq!(
            model.delete_if("/dav/calendars/u/home/a.ics", "\"autre\""),
            Err(ModelError::Precondition)
        );
        assert!(model.delete_if("/dav/calendars/u/home/a.ics", &a).is_ok());
        let changes = model
            .changes_since("/dav/calendars/u/home/", &start)
            .unwrap_or_default();
        assert_eq!(changes.removed, ["/dav/calendars/u/home/a.ics"]);
        assert_eq!(changes.changed.len(), 1);
        model.expire_tokens();
        assert_eq!(
            model.changes_since("/dav/calendars/u/home/", &changes.token),
            Err(InvalidToken)
        );
    }
}
