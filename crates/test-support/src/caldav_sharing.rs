//! Partage d'un agenda en ligne : faux et suites de contrat.
//!
//! - [`SharingModel`] : partage des agendas et invitations reçues, dans
//!   le modèle du faux serveur CalDAV ([`CalDavModel::sharing`]) ;
//! - [`FakeCalendarSharing`] : faux partage ([`CalendarSharing`]) sur ce
//!   modèle ;
//! - [`calendar_sharing_contract`] : contrat du partage, joué contre le
//!   faux et contre l'adaptateur `webdav` branché sur le faux serveur ;
//! - le faux stockage de l'agenda relie aussi les agendas partagés
//!   ([`CalendarShareStore`]) ; [`calendar_share_store_contract`] : contrat
//!   joué contre lui et contre SQLite.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::remote::sharing::{
    CalendarShares, RawInvitation, ShareAccess, ShareChange, ShareDialect, ShareInbox,
    ShareInvitation, ShareStatus, Sharee, bounded_sharees, read_invitation,
};
use norelly_domain::calendar::remote::{
    CollectionState, DavCredentials, DavUrl, LinkTarget, PlannedLink, RemoteCalendar,
    RemoteCalendarLink, SecretOrigin,
};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalDavError, CalendarQuery, CalendarShareStore, CalendarSharing, CalendarStore,
    CalendarStoreError, CalendarSyncStore, CalendarSyncStoreError, StoreError,
};

use crate::caldav_server::{CalDavModel, ModelCalendar};
use crate::calendar_store_contracts::{InMemoryCalendarStore, paris, single_event};
use crate::calendar_sync_contracts::sample_settings;
pub use crate::carddav_contracts::{credentials, dav_url};
use crate::carddav_server::{RawResponse, Request, escape, prop_response, status, xml};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------
// Modèle
// ---------------------------------------------------------------------------

/// Personne invitée à un faux agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSharee {
    /// Forme désignée par le serveur (`mailto:…`).
    pub href: String,
    pub name: String,
    pub access: ShareAccess,
    pub status: ShareStatus,
}

/// Invitation reçue par l'utilisateur du faux serveur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInvite {
    pub uid: String,
    /// Chemin de l'agenda partagé (chez son propriétaire).
    pub host: String,
    /// Personne invitée (`mailto:<utilisateur>`).
    pub sharee: String,
    pub owner: String,
    pub owner_name: String,
    pub name: String,
    pub access: ShareAccess,
    pub status: ShareStatus,
}

/// Partage du faux serveur.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SharingModel {
    /// Extension de partage annoncée (tous les agendas de l'utilisateur) ;
    /// `None` : pas de partage.
    pub dialect: Option<ShareDialect>,
    /// Le serveur a une boîte de notifications (invitations à accepter).
    pub inbox: bool,
    /// Agendas partagés avec l'utilisateur (chemins).
    pub shared_with_me: BTreeSet<String>,
    /// Agendas dont le serveur refuse tout changement de partage sans le
    /// dire dans leurs propriétés (partagés avec l'utilisateur en
    /// lecture-écriture, comme sur Nextcloud).
    pub refused: BTreeSet<String>,
    /// Personnes invitées, par chemin d'agenda.
    pub sharees: BTreeMap<String, Vec<ModelSharee>>,
    /// Invitations reçues par l'utilisateur.
    pub invites: Vec<ModelInvite>,
}

/// Échec d'une opération du modèle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharingModelError {
    NotFound,
    /// Partage non annoncé pour cet agenda, ou agenda d'un autre.
    Forbidden,
}

impl CalDavModel {
    /// Agenda de l'utilisateur au chemin `path`.
    fn own_calendar(&self, path: &str) -> Result<&ModelCalendar, SharingModelError> {
        self.calendars.get(path).ok_or(SharingModelError::NotFound)
    }

    /// Partage de l'agenda `path`.
    pub fn shares_of(&self, path: &str) -> Result<CalendarShares, SharingModelError> {
        self.own_calendar(path)?;
        let shared_with_me = self.sharing.shared_with_me.contains(path);
        let (sharees, omitted) = bounded_sharees(
            self.sharing
                .sharees
                .get(path)
                .map(|list| {
                    list.iter()
                        .map(|s| Sharee::read(&s.href, &s.name, s.access, s.status))
                        .collect()
                })
                .unwrap_or_default(),
        );
        Ok(CalendarShares {
            dialect: if shared_with_me {
                None
            } else {
                self.sharing.dialect
            },
            shared_with_me,
            sharees,
            omitted,
        })
    }

    /// Invite ou retire (`href` : forme envoyée par le client).
    pub fn change_share(
        &mut self,
        path: &str,
        dialect: ShareDialect,
        change: &ShareChange,
    ) -> Result<(), SharingModelError> {
        self.own_calendar(path)?;
        if self.sharing.dialect != Some(dialect)
            || self.sharing.shared_with_me.contains(path)
            || self.sharing.refused.contains(path)
        {
            return Err(SharingModelError::Forbidden);
        }
        let list = self.sharing.sharees.entry(path.to_owned()).or_default();
        match change {
            ShareChange::Set { sharee, access } => {
                if let Some(known) = list.iter_mut().find(|s| s.href == sharee.as_str()) {
                    known.access = *access;
                } else {
                    list.push(ModelSharee {
                        href: sharee.as_str().to_owned(),
                        name: String::new(),
                        access: *access,
                        status: ShareStatus::Pending,
                    });
                }
            }
            ShareChange::Remove(sharee) => list.retain(|s| s.href != sharee.as_str()),
        }
        Ok(())
    }

    /// Réponse à l'invitation `uid` de l'utilisateur `user` ; acceptée,
    /// chemin du nouvel agenda chez lui.
    pub fn reply_invite(
        &mut self,
        user: &str,
        uid: &str,
        accept: bool,
    ) -> Result<Option<String>, SharingModelError> {
        let index = self
            .sharing
            .invites
            .iter()
            .position(|i| i.uid == uid)
            .ok_or(SharingModelError::NotFound)?;
        if !accept {
            self.sharing.invites[index].status = ShareStatus::Declined;
            return Ok(None);
        }
        self.sharing.invites[index].status = ShareStatus::Accepted;
        let invite = self.sharing.invites[index].clone();
        let path = format!("/dav/calendars/{user}/shared-{index}/");
        self.add_calendar(
            &path,
            &invite.name,
            true,
            invite.access == ShareAccess::ReadWrite,
        );
        self.sharing.shared_with_me.insert(path.clone());
        Ok(Some(path))
    }
}

// ---------------------------------------------------------------------------
// Service en HTTPS (faux serveur CalDAV)
// ---------------------------------------------------------------------------

/// Espace de noms d'une forme de l'extension.
const fn namespace(dialect: ShareDialect) -> &'static str {
    match dialect {
        ShareDialect::CalendarServer => "http://calendarserver.org/ns/",
        ShareDialect::OwnCloud => "http://owncloud.org/ns",
    }
}

fn sharing_multistatus(responses: &str) -> RawResponse {
    xml(
        207,
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<d:multistatus xmlns:d=\"DAV:\" \
             xmlns:c=\"urn:ietf:params:xml:ns:caldav\" \
             xmlns:cs=\"http://calendarserver.org/ns/\" xmlns:oc=\"http://owncloud.org/ns\">\
             {responses}</d:multistatus>"
        ),
    )
}

fn access_xml(prefix: &str, access: ShareAccess) -> String {
    match access {
        ShareAccess::Read => format!("<{prefix}:access><{prefix}:read/></{prefix}:access>"),
        ShareAccess::ReadWrite => {
            format!("<{prefix}:access><{prefix}:read-write/></{prefix}:access>")
        }
    }
}

const fn status_element(status: ShareStatus) -> &'static str {
    match status {
        ShareStatus::Accepted => "invite-accepted",
        ShareStatus::Pending => "invite-noresponse",
        ShareStatus::Declined => "invite-declined",
        ShareStatus::Invalid => "invite-invalid",
    }
}

/// Propriétés de partage de l'agenda `path`.
fn shares_props(model: &CalDavModel, path: &str) -> String {
    let shared = model.sharing.shared_with_me.contains(path);
    let mut props = format!(
        "<d:resourcetype><d:collection/><c:calendar/>{}</d:resourcetype>",
        if shared { "<cs:shared/>" } else { "" }
    );
    let Some(dialect) = model.sharing.dialect.filter(|_| !shared) else {
        return props;
    };
    let prefix = match dialect {
        ShareDialect::CalendarServer => {
            props.push_str(
                "<cs:allowed-sharing-modes><cs:can-be-shared/></cs:allowed-sharing-modes>",
            );
            "cs"
        }
        ShareDialect::OwnCloud => "oc",
    };
    props.push_str(&format!("<{prefix}:invite>"));
    for s in model.sharing.sharees.get(path).into_iter().flatten() {
        props.push_str(&format!(
            "<{prefix}:user><d:href>{}</d:href><{prefix}:common-name>{}</{prefix}:common-name>\
             <{prefix}:{}/>{}</{prefix}:user>",
            escape(&s.href),
            escape(&s.name),
            status_element(s.status),
            access_xml(prefix, s.access)
        ));
    }
    props.push_str(&format!("</{prefix}:invite>"));
    props
}

/// Notification d'invitation du faux serveur.
fn notification_xml(dialect: ShareDialect, invite: &ModelInvite) -> String {
    let ns = namespace(dialect);
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<s:notification xmlns:d=\"DAV:\" xmlns:s=\"{ns}\">\
         <s:dtstamp>20261204T090000Z</s:dtstamp><s:invite-notification>\
         <s:uid>{}</s:uid><d:href>{}</d:href><s:{}/><s:hosturl><d:href>{}</d:href></s:hosturl>\
         <s:organizer><d:href>{}</d:href><s:common-name>{}</s:common-name></s:organizer>\
         {}<s:summary>{}</s:summary></s:invite-notification></s:notification>",
        escape(&invite.uid),
        escape(&invite.sharee),
        status_element(invite.status),
        escape(&invite.host),
        escape(&invite.owner),
        escape(&invite.owner_name),
        access_xml("s", invite.access),
        escape(&invite.name),
    )
}

/// Texte du premier élément `name` (nom local) du corps.
fn body_text(body: &str, name: &str) -> Option<String> {
    let start = body.find(&format!(":{name}>"))? + name.len() + 2;
    let end = start + body[start..].find('<')?;
    Some(
        body[start..end]
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&amp;", "&"),
    )
}

/// Requête de partage servie par le faux serveur CalDAV pour
/// l'utilisateur `user` ; `None` si elle n'en est pas une.
pub(crate) fn serve_sharing(
    request: &Request,
    user: &str,
    model: &mut CalDavModel,
) -> Option<RawResponse> {
    let path = request.path.as_str();
    let body = String::from_utf8_lossy(&request.body).into_owned();
    let principal = format!("/dav/principals/{user}/");
    let home = format!("/dav/calendars/{user}/");
    let notifications = format!("/dav/notifications/{user}/");
    let inbox = model.sharing.dialect.filter(|_| model.sharing.inbox);
    let response = match request.method.as_str() {
        "PROPFIND" if model.calendars.contains_key(path) && body.contains("invite") => {
            sharing_multistatus(&prop_response(path, &shares_props(model, path)))
        }
        "PROPFIND" if path == principal && body.contains("notification-URL") => {
            let mut props =
                format!("<c:calendar-home-set><d:href>{home}</d:href></c:calendar-home-set>");
            if inbox.is_some() {
                props.push_str(&format!(
                    "<cs:notification-URL><d:href>{notifications}</d:href></cs:notification-URL>"
                ));
            }
            sharing_multistatus(&prop_response(path, &props))
        }
        "PROPFIND" if path == notifications && inbox.is_some() => {
            let mut out = prop_response(
                path,
                "<d:resourcetype><d:collection/><cs:notification/></d:resourcetype>",
            );
            for n in 0..model.sharing.invites.len() {
                out.push_str(&prop_response(
                    &format!("{notifications}{n}.xml"),
                    "<d:resourcetype/>",
                ));
            }
            sharing_multistatus(&out)
        }
        "GET" if path.starts_with(&notifications) => {
            let invite = path
                .strip_prefix(&notifications)
                .and_then(|n| n.strip_suffix(".xml"))
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| model.sharing.invites.get(n));
            match (inbox, invite) {
                (Some(dialect), Some(invite)) => xml(200, notification_xml(dialect, invite)),
                _ => status(404),
            }
        }
        "POST" if model.calendars.contains_key(path) && body.contains(":share") => {
            let dialect = if body.contains(namespace(ShareDialect::OwnCloud)) {
                ShareDialect::OwnCloud
            } else {
                ShareDialect::CalendarServer
            };
            let Some(href) = body_text(&body, "href")
                .as_deref()
                .and_then(norelly_domain::calendar::remote::sharing::ShareeId::parse)
            else {
                return Some(status(400));
            };
            let change = if body.contains(":remove>") {
                ShareChange::Remove(href)
            } else {
                ShareChange::Set {
                    sharee: href,
                    access: if body.contains(":read-write/>") {
                        ShareAccess::ReadWrite
                    } else {
                        ShareAccess::Read
                    },
                }
            };
            match model.change_share(path, dialect, &change) {
                Ok(()) => status(200),
                Err(SharingModelError::NotFound) => status(404),
                Err(SharingModelError::Forbidden) => status(403),
            }
        }
        "POST" if path == home && body.contains(":invite-reply") => {
            let uid = body_text(&body, "in-reply-to").unwrap_or_default();
            let accept = body.contains(":invite-accepted/>");
            match model.reply_invite(user, &uid, accept) {
                Ok(Some(shared)) => xml(
                    200,
                    format!(
                        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<cs:shared-as xmlns:d=\"DAV:\" \
                         xmlns:cs=\"http://calendarserver.org/ns/\"><d:href>{}</d:href></cs:shared-as>",
                        escape(&shared)
                    ),
                ),
                Ok(None) => status(200),
                Err(_) => status(404),
            }
        }
        _ => return None,
    };
    Some(response)
}

// ---------------------------------------------------------------------------
// Faux partage
// ---------------------------------------------------------------------------

/// Faux partage sur le modèle d'un faux serveur CalDAV.
#[derive(Debug)]
pub struct FakeCalendarSharing {
    model: Arc<Mutex<CalDavModel>>,
    user: String,
    password: String,
    offline: Mutex<bool>,
}

impl FakeCalendarSharing {
    #[must_use]
    pub fn new(model: Arc<Mutex<CalDavModel>>, user: &str, password: &str) -> Self {
        Self {
            model,
            user: user.to_owned(),
            password: password.to_owned(),
            offline: Mutex::new(false),
        }
    }

    /// Serveur injoignable (`Network`) ou de nouveau joignable.
    pub fn set_offline(&self, offline: bool) {
        *lock(&self.offline) = offline;
    }

    fn check(&self, credentials: &DavCredentials) -> Result<(), CalDavError> {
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

    fn home_path(&self) -> String {
        format!("/dav/calendars/{}/", self.user)
    }
}

fn model_error(e: SharingModelError) -> CalDavError {
    match e {
        SharingModelError::NotFound => CalDavError::NotFound,
        SharingModelError::Forbidden => CalDavError::Unauthorized,
    }
}

impl CalendarSharing for FakeCalendarSharing {
    async fn shares(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
    ) -> Result<CalendarShares, CalDavError> {
        self.check(credentials)?;
        lock(&self.model)
            .shares_of(calendar.collection().path())
            .map_err(model_error)
    }

    async fn update_share(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        dialect: ShareDialect,
        change: &ShareChange,
    ) -> Result<(), CalDavError> {
        self.check(credentials)?;
        lock(&self.model)
            .change_share(calendar.collection().path(), dialect, change)
            .map_err(model_error)
    }

    async fn inbox(
        &self,
        principal: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<ShareInbox, CalDavError> {
        self.check(credentials)?;
        let model = lock(&self.model);
        let Some(dialect) = model.sharing.dialect.filter(|_| model.sharing.inbox) else {
            return Ok(ShareInbox::default());
        };
        let base = origin
            .cite(principal, &format!("/dav/notifications/{}/", self.user))
            .ok_or_else(|| CalDavError::Protocol("notifications".into()))?;
        let invitations = model
            .sharing
            .invites
            .iter()
            .filter_map(|i| {
                read_invitation(
                    &RawInvitation {
                        uid: i.uid.clone(),
                        calendar: i.host.clone(),
                        sharee: i.sharee.clone(),
                        owner: Some(i.owner.clone()),
                        owner_name: i.owner_name.clone(),
                        name: i.name.clone(),
                        access: Some(i.access),
                        status: Some(i.status),
                    },
                    dialect,
                    origin,
                    &base,
                )
            })
            .collect();
        Ok(ShareInbox {
            home: origin.cite(principal, &self.home_path()),
            invitations,
        })
    }

    async fn reply(
        &self,
        home: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
        invitation: &ShareInvitation,
        accept: bool,
    ) -> Result<Option<DavUrl>, CalDavError> {
        self.check(credentials)?;
        if home.collection().path() != self.home_path() {
            return Err(CalDavError::NotFound);
        }
        let path = lock(&self.model)
            .reply_invite(&self.user, invitation.uid.as_str(), accept)
            .map_err(model_error)?;
        Ok(path.and_then(|p| origin.cite(home, &p)))
    }
}

// ---------------------------------------------------------------------------
// Contrat du partage
// ---------------------------------------------------------------------------

fn invite(uid: &str, host: &str, user: &str, name: &str, access: ShareAccess) -> ModelInvite {
    ModelInvite {
        uid: uid.to_owned(),
        host: host.to_owned(),
        sharee: format!(
            "mailto:{}",
            user.split_once('@')
                .map_or_else(|| format!("{user}@example.com"), |_| user.to_owned())
        ),
        owner: "mailto:anne@example.com".to_owned(),
        owner_name: "Anne".to_owned(),
        name: name.to_owned(),
        access,
        status: ShareStatus::Pending,
    }
}

fn sharee_id(raw: &str) -> norelly_domain::calendar::remote::sharing::ShareeId {
    norelly_domain::calendar::remote::sharing::ShareeId::parse(raw)
        .unwrap_or_else(|| panic!("{raw}"))
}

/// Contrat du partage : `server` est la racine du serveur ; son modèle
/// (`model`) a un agenda d'événements de l'utilisateur `user` au chemin
/// `calendar_path`, sans partage ni invitation. L'extension annoncée est
/// réglée par le contrat (`dialect`).
pub async fn calendar_sharing_contract<H: CalendarSharing>(
    sharing: &H,
    model: &Arc<Mutex<CalDavModel>>,
    server: &DavUrl,
    calendar_path: &str,
    dialect: ShareDialect,
    user: &str,
    password: &str,
) -> Result<(), CalDavError> {
    let ok = credentials(user, password);
    let origin = SecretOrigin::of(server);
    let calendar = origin
        .cite(server, calendar_path)
        .unwrap_or_else(|| panic!("{calendar_path}"));
    {
        let mut m = lock(model);
        m.sharing.dialect = Some(dialect);
        m.sharing.inbox = true;
    }

    // Mot de passe refusé ; agenda inconnu.
    assert_eq!(
        sharing
            .shares(&calendar, &credentials(user, "mauvais"))
            .await,
        Err(CalDavError::Unauthorized)
    );
    let unknown = origin
        .cite(server, "/dav/calendars/inconnu/")
        .unwrap_or_else(|| panic!("adresse"));
    assert_eq!(
        sharing.shares(&unknown, &ok).await,
        Err(CalDavError::NotFound)
    );

    // Agenda à soi, partage annoncé, personne invitée.
    let shares = sharing.shares(&calendar, &ok).await?;
    assert_eq!(shares.dialect, Some(dialect));
    assert!(!shares.shared_with_me);
    assert!(shares.sharees.is_empty());

    // Inviter, changer le droit, retirer.
    let bob = sharee_id("mailto:bob@example.com");
    sharing
        .update_share(
            &calendar,
            &ok,
            dialect,
            &ShareChange::Set {
                sharee: bob.clone(),
                access: ShareAccess::Read,
            },
        )
        .await?;
    let shares = sharing.shares(&calendar, &ok).await?;
    assert_eq!(shares.sharees.len(), 1, "{shares:?}");
    assert_eq!(shares.sharees[0].id, bob);
    assert_eq!(shares.sharees[0].access, ShareAccess::Read);
    assert_eq!(shares.sharees[0].status, ShareStatus::Pending);
    sharing
        .update_share(
            &calendar,
            &ok,
            dialect,
            &ShareChange::Set {
                sharee: bob.clone(),
                access: ShareAccess::ReadWrite,
            },
        )
        .await?;
    let shares = sharing.shares(&calendar, &ok).await?;
    assert_eq!(shares.sharees.len(), 1, "{shares:?}");
    assert_eq!(shares.sharees[0].access, ShareAccess::ReadWrite);
    sharing
        .update_share(&calendar, &ok, dialect, &ShareChange::Remove(bob.clone()))
        .await?;
    assert!(sharing.shares(&calendar, &ok).await?.sharees.is_empty());

    // Invitations reçues.
    {
        let mut m = lock(model);
        m.sharing.invites.push(invite(
            "inv-1",
            "/dav/calendars/anne/famille/",
            user,
            "Famille",
            ShareAccess::ReadWrite,
        ));
        m.sharing.invites.push(invite(
            "inv-2",
            "/dav/calendars/anne/travail/",
            user,
            "Travail",
            ShareAccess::Read,
        ));
    }
    let principal = origin
        .cite(server, &format!("/dav/principals/{user}/"))
        .unwrap_or_else(|| panic!("principal"));
    let inbox = sharing.inbox(&principal, &origin, &ok).await?;
    let home = inbox.home.clone().unwrap_or_else(|| panic!("{inbox:?}"));
    assert!(home.same_origin(server));
    assert_eq!(inbox.invitations.len(), 2, "{inbox:?}");
    let famille = inbox.invitations[0].clone();
    assert_eq!(famille.uid.as_str(), "inv-1");
    assert_eq!(famille.dialect, dialect);
    assert_eq!(famille.calendar.path(), "/dav/calendars/anne/famille/");
    assert!(famille.calendar.same_origin(server));
    assert_eq!(famille.name, "Famille");
    assert_eq!(famille.owner_name, "Anne");
    assert_eq!(famille.access, ShareAccess::ReadWrite);
    assert_eq!(famille.status, ShareStatus::Pending);
    let travail = inbox.invitations[1].clone();

    // Accepter : l'agenda apparaît chez l'utilisateur, partagé avec lui.
    let shared = sharing
        .reply(&home, &origin, &ok, &famille, true)
        .await?
        .unwrap_or_else(|| panic!("adresse de l'agenda accepté"));
    assert!(shared.same_origin(server));
    let shares = sharing.shares(&shared, &ok).await?;
    assert!(shares.shared_with_me, "{shares:?}");
    assert_eq!(shares.dialect, None);
    assert!(
        sharing
            .update_share(
                &shared,
                &ok,
                dialect,
                &ShareChange::Set {
                    sharee: bob.clone(),
                    access: ShareAccess::Read,
                },
            )
            .await
            .is_err(),
        "un agenda partagé avec moi ne se repartage pas"
    );

    // Refuser : aucun agenda.
    let calendars_before = lock(model).calendars.len();
    assert_eq!(
        sharing.reply(&home, &origin, &ok, &travail, false).await?,
        None
    );
    assert_eq!(lock(model).calendars.len(), calendars_before);
    let statuses: Vec<ShareStatus> = sharing
        .inbox(&principal, &origin, &ok)
        .await?
        .invitations
        .iter()
        .map(|i| i.status)
        .collect();
    assert_eq!(statuses, [ShareStatus::Accepted, ShareStatus::Declined]);

    // Serveur sans partage.
    {
        let mut m = lock(model);
        m.sharing.dialect = None;
    }
    assert_eq!(sharing.shares(&calendar, &ok).await?.dialect, None);
    assert_eq!(
        sharing.inbox(&principal, &origin, &ok).await?,
        ShareInbox::default()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Faux stockage
// ---------------------------------------------------------------------------

impl CalendarShareStore for InMemoryCalendarStore {
    async fn link_shared(
        &self,
        account: AccountId,
        planned: &PlannedLink,
    ) -> Result<RemoteCalendarLink, CalendarSyncStoreError> {
        let url = planned.remote.url.collection();
        let LinkTarget::New(calendar) = &planned.target else {
            return Err(CalendarSyncStoreError::AlreadyLinked);
        };
        {
            let state = self.state();
            if !state.remote.accounts.contains_key(&account) {
                return Err(CalendarSyncStoreError::NotLinked);
            }
            if state
                .remote
                .calendars
                .iter()
                .any(|(a, l)| *a == account && l.url == url)
            {
                return Err(CalendarSyncStoreError::AlreadyLinked);
            }
        }
        let created = self
            .create_calendar(calendar, false)
            .await
            .map_err(|e| CalendarSyncStoreError::Store(StoreError(e.to_string())))?;
        let link = RemoteCalendarLink {
            calendar: created.id,
            url,
            writable: planned.remote.writable,
            supports_sync: planned.remote.supports_sync,
            state: CollectionState::default(),
            linked_at: crate::calendar_sync_contracts::fake_clock(),
        };
        self.state().remote.calendars.push((account, link.clone()));
        Ok(link)
    }
}

// ---------------------------------------------------------------------------
// Contrat du stockage
// ---------------------------------------------------------------------------

fn remote(path: &str, writable: bool) -> RemoteCalendar {
    RemoteCalendar {
        url: dav_url(&format!("https://dav.example.com{path}")),
        name: "Famille".to_owned(),
        color: None,
        events: true,
        tasks: false,
        writable,
        supports_sync: true,
    }
}

fn calendar_named(name: &str, account: AccountId) -> Calendar {
    Calendar {
        name: CalendarName::new(name).unwrap_or_else(|e| panic!("{e}")),
        color: LabelColor::new(1, 2, 3),
        visible: true,
        owner: CalendarOwner::Account(account),
    }
}

fn store_error(e: CalendarStoreError) -> CalendarSyncStoreError {
    CalendarSyncStoreError::Store(StoreError(e.to_string()))
}

/// Contrat du stockage des agendas partagés : `account` est un compte sans
/// agenda principal ni agenda en ligne.
pub async fn calendar_share_store_contract<S>(
    store: &S,
    account: AccountId,
) -> Result<(), CalendarSyncStoreError>
where
    S: CalendarShareStore + CalendarSyncStore + CalendarStore + CalendarQuery,
{
    let shared = PlannedLink {
        remote: remote("/cal/famille", true),
        target: LinkTarget::New(calendar_named("Famille", account)),
    };

    // Compte sans agenda en ligne : rien n'est relié.
    assert_eq!(
        store.link_shared(account, &shared).await,
        Err(CalendarSyncStoreError::NotLinked)
    );
    store
        .create_calendar(&calendar_named("Agenda", account), true)
        .await
        .map_err(store_error)?;
    let home = PlannedLink {
        remote: remote("/cal/home/", true),
        target: LinkTarget::Primary,
    };
    store
        .link(
            account,
            &sample_settings("u@example.com"),
            std::slice::from_ref(&home),
        )
        .await?;
    let before = store
        .calendars()
        .await
        .map_err(CalendarSyncStoreError::Store)?
        .len();

    // Agenda partagé relié en nouvel agenda du compte.
    let link = store.link_shared(account, &shared).await?;
    assert_eq!(link.url, dav_url("https://dav.example.com/cal/famille/"));
    assert!(link.writable);
    assert_eq!(link.state, CollectionState::default());
    assert!(store.remote_calendars(account).await?.contains(&link));
    let listed = store
        .calendars()
        .await
        .map_err(CalendarSyncStoreError::Store)?;
    assert_eq!(listed.len(), before + 1);
    let created = listed
        .iter()
        .find(|c| c.stored.id == link.calendar)
        .unwrap_or_else(|| panic!("agenda créé"));
    assert_eq!(created.stored.calendar, calendar_named("Famille", account));
    assert!(!created.stored.primary);

    // Déjà relié, ou vers l'agenda principal : refusé, rien n'est écrit.
    assert_eq!(
        store.link_shared(account, &shared).await,
        Err(CalendarSyncStoreError::AlreadyLinked)
    );
    assert_eq!(
        store
            .link_shared(
                account,
                &PlannedLink {
                    remote: remote("/cal/autre/", true),
                    target: LinkTarget::Primary,
                }
            )
            .await,
        Err(CalendarSyncStoreError::AlreadyLinked)
    );
    assert_eq!(
        store
            .calendars()
            .await
            .map_err(CalendarSyncStoreError::Store)?
            .len(),
        before + 1
    );

    // Agenda partagé en lecture seule : les écritures de l'agenda sont
    // refusées.
    let read_only = store
        .link_shared(
            account,
            &PlannedLink {
                remote: remote("/cal/lecture/", false),
                target: LinkTarget::New(calendar_named("Lecture", account)),
            },
        )
        .await?;
    let event = single_event(
        "partage@example.com",
        paris(
            norelly_domain::calendar::time::Date::new(2025, 7, 14)
                .unwrap_or_else(|e| panic!("{e}")),
            0,
            0,
        ),
    );
    assert_eq!(
        store.create_object(read_only.calendar, &event).await,
        Err(CalendarStoreError::ReadOnlyCalendar)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar_sync_contracts::FakeCalDavClient;

    #[tokio::test]
    async fn in_memory_store_passes_share_store_contract() -> Result<(), CalendarSyncStoreError> {
        let store = InMemoryCalendarStore::default();
        let account = AccountId::new(1).unwrap_or_else(|e| panic!("{e}"));
        calendar_share_store_contract(&store, account).await
    }

    async fn fake_contract(dialect: ShareDialect) -> Result<(), CalDavError> {
        let model = Arc::new(Mutex::new(CalDavModel::new()));
        lock(&model).add_calendar("/dav/calendars/u@example.com/home/", "Maison", true, true);
        let sharing = FakeCalendarSharing::new(Arc::clone(&model), "u@example.com", "secret");
        calendar_sharing_contract(
            &sharing,
            &model,
            &dav_url("https://dav.example.com/"),
            "/dav/calendars/u@example.com/home/",
            dialect,
            "u@example.com",
            "secret",
        )
        .await
    }

    #[tokio::test]
    async fn fake_sharing_passes_contract() -> Result<(), CalDavError> {
        fake_contract(ShareDialect::CalendarServer).await?;
        fake_contract(ShareDialect::OwnCloud).await
    }

    /// Un agenda accepté est vu par la découverte du faux client.
    #[tokio::test]
    async fn accepted_calendar_is_discovered() -> Result<(), CalDavError> {
        use norelly_domain::ports::CalDavClient;
        let model = Arc::new(Mutex::new(CalDavModel::new()));
        lock(&model).add_calendar("/dav/calendars/u/home/", "Maison", true, true);
        lock(&model).sharing.invites.push(invite(
            "i",
            "/dav/calendars/anne/famille/",
            "u",
            "Famille",
            ShareAccess::Read,
        ));
        let path = lock(&model)
            .reply_invite("u", "i", true)
            .ok()
            .flatten()
            .unwrap_or_else(|| panic!("accepté"));
        let server = dav_url("https://dav.example.com/");
        let client = FakeCalDavClient::new(Arc::clone(&model), "u", "secret");
        let service = client
            .discover(
                &server,
                &SecretOrigin::of(&server),
                &credentials("u", "secret"),
            )
            .await?;
        let found = service
            .calendars
            .iter()
            .find(|c| c.url.path() == path)
            .unwrap_or_else(|| panic!("{service:?}"));
        assert!(!found.writable && found.name == "Famille");
        Ok(())
    }
}
