//! Client CalDAV en HTTPS (ADR-019), sur le transport du client CardDAV
//! ([`crate::client`]) : même politique (HTTPS seul, certificats de la
//! plateforme, HTTP Basic, ni cookies ni `Referer`, réponses bornées).
//!
//! - découverte : le mot de passe ne part qu'après un 401 du serveur ;
//!   toute adresse citée (redirection, principal, dossier des agendas,
//!   agenda, agenda par défaut) n'est suivie que si l'origine du secret
//!   l'admet ([`SecretOrigin::cite`]) ;
//! - objets : seules les ressources sous le chemin de leur agenda sont
//!   retenues ; écritures conditionnelles (`If-Match`,
//!   `If-None-Match: *`).

use norelly_domain::calendar::remote::scheduling::{SchedulingProperties, ServerScheduling};
use norelly_domain::calendar::remote::tasks::accepts_tasks;
use norelly_domain::calendar::remote::{
    CTag, CalDavService, CollectionState, DavCredentials, DavUrl, ETag, Href,
    MAX_DISCOVERY_RESPONSE_BYTES, MAX_LISTING_BYTES, MAX_MULTIGET_BYTES, MAX_MULTIGET_HREFS,
    MAX_OBJECT_BYTES, MAX_REMOTE_CALENDARS, MAX_REMOTE_OBJECTS, RemoteCalendar, RemoteObjectData,
    RemoteResource, ResourceChanges, ResourceListing, ResourceName, SecretOrigin, SyncToken,
    accepts_events, clean_calendar_name, parse_calendar_color,
};
use norelly_domain::ports::{CalDavClient, CalDavError, CardDavError};

use crate::client::{Auth, WebDavClient, if_match};
use crate::xml::{self, DavResponse};

/// Réponses lues au plus dans une découverte (dossier des agendas : les
/// agendas, la boîte de réception et d'autres collections).
const MAX_DISCOVERY_RESPONSES: usize = 2 * MAX_REMOTE_CALENDARS + 10;
/// Redirections suivies au plus dans une découverte.
const MAX_REDIRECTS: usize = norelly_domain::calendar::remote::MAX_DAV_REDIRECTS;

/// Erreur du transport commun traduite pour CalDAV.
pub(crate) fn from_transport(error: CardDavError) -> CalDavError {
    match error {
        CardDavError::Network(e) => CalDavError::Network(e),
        CardDavError::Timeout => CalDavError::Timeout,
        CardDavError::Certificate(e) => CalDavError::Certificate(e),
        CardDavError::Unauthorized => CalDavError::Unauthorized,
        CardDavError::NotFound => CalDavError::NotFound,
        CardDavError::PreconditionFailed => CalDavError::PreconditionFailed,
        CardDavError::TooLarge => CalDavError::TooLarge,
        CardDavError::NoAddressBook => CalDavError::NoCalendar,
        CardDavError::Protocol(e) => CalDavError::Protocol(e),
        CardDavError::Server(code) => CalDavError::Server(code),
    }
}

/// Erreur d'une réponse hors succès.
pub(crate) fn status_error(status: u16) -> CalDavError {
    match status {
        401 | 403 => CalDavError::Unauthorized,
        404 | 410 => CalDavError::NotFound,
        412 => CalDavError::PreconditionFailed,
        413 | 507 => CalDavError::TooLarge,
        code => CalDavError::Server(code),
    }
}

fn protocol(message: &str) -> CalDavError {
    CalDavError::Protocol(message.to_owned())
}

/// L'utilisateur peut écrire les objets de l'agenda : droits non annoncés
/// (supposés), ou `write-content`, `write`, `all` annoncé.
fn writable(privileges: Option<&[String]>) -> bool {
    privileges.is_none_or(|set| {
        set.iter()
            .any(|p| matches!(p.as_str(), "write-content" | "write" | "all"))
    })
}

/// Agenda d'une réponse de découverte, si son adresse est admise.
fn calendar_of(
    origin: &SecretOrigin,
    base: &DavUrl,
    response: &DavResponse,
) -> Option<RemoteCalendar> {
    if !response.calendar {
        return None;
    }
    let url = origin.cite(base, &response.href)?.collection();
    Some(RemoteCalendar {
        url,
        name: clean_calendar_name(response.displayname.as_deref().unwrap_or_default()),
        color: response
            .calendar_color
            .as_deref()
            .and_then(parse_calendar_color),
        events: accepts_events(response.components.as_deref()),
        tasks: accepts_tasks(response.components.as_deref()),
        writable: writable(response.privileges.as_deref()),
        supports_sync: response.reports.iter().any(|r| r == "sync-collection"),
    })
}

/// Ressource d'une réponse d'objet : sous l'agenda, avec une ETag.
fn resource_of(calendar: &DavUrl, response: &DavResponse) -> Option<RemoteResource> {
    let href = calendar
        .join(&response.href)
        .map(|url| url.href())
        .filter(|href| calendar.contains(href))?;
    Some(RemoteResource {
        href,
        etag: ETag::parse(response.etag.as_deref()?)?,
    })
}

impl WebDavClient {
    /// `PROPFIND` de profondeur `depth` vers `url`, lu en `207`.
    #[allow(clippy::too_many_arguments)]
    async fn caldav_propfind(
        &self,
        url: &DavUrl,
        credentials: &DavCredentials,
        auth: Auth<'_>,
        depth: &str,
        body: &str,
        max_bytes: usize,
        max_responses: usize,
    ) -> Result<(Vec<DavResponse>, Option<String>), CalDavError> {
        let answer = self
            .send_with(
                "PROPFIND",
                url,
                credentials,
                auth,
                &[
                    ("Depth", depth),
                    ("Content-Type", "application/xml; charset=utf-8"),
                ],
                Some(body.to_owned()),
                max_bytes,
            )
            .await
            .map_err(from_transport)?;
        if answer.status.as_u16() != 207 {
            return Err(status_error(answer.status.as_u16()));
        }
        xml::parse_multistatus_token(&answer.body, max_responses).map_err(from_transport)
    }

    /// `PROPFIND` de découverte (profondeur 0) depuis `start`, en suivant
    /// les redirections que l'origine admet ; renvoie l'adresse atteinte
    /// et sa réponse.
    async fn caldav_discover_at(
        &self,
        start: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
        confirmed: &mut bool,
    ) -> Result<(DavUrl, DavResponse), CalDavError> {
        let mut url = start.clone();
        let mut followed = 0;
        loop {
            let answer = self
                .send_with(
                    "PROPFIND",
                    &url,
                    credentials,
                    Auth::OnChallenge(&mut *confirmed),
                    &[
                        ("Depth", "0"),
                        ("Content-Type", "application/xml; charset=utf-8"),
                    ],
                    Some(xml::CALDAV_DISCOVERY_PROPFIND.to_owned()),
                    MAX_DISCOVERY_RESPONSE_BYTES,
                )
                .await
                .map_err(from_transport)?;
            match answer.status.as_u16() {
                207 => {
                    let responses = xml::parse_multistatus(&answer.body, MAX_DISCOVERY_RESPONSES)
                        .map_err(from_transport)?;
                    let found = responses
                        .into_iter()
                        .next()
                        .ok_or_else(|| protocol("réponse vide"))?;
                    return Ok((url, found));
                }
                301 | 302 | 303 | 307 | 308 => {
                    let location = answer.location.unwrap_or_default();
                    if followed >= MAX_REDIRECTS {
                        return Err(protocol("trop de redirections"));
                    }
                    url = origin
                        .cite(&url, &location)
                        .ok_or_else(|| protocol("redirection hors du serveur"))?;
                    followed += 1;
                }
                code => return Err(status_error(code)),
            }
        }
    }

    /// Écriture `PUT` conditionnelle d'un objet de l'agenda.
    async fn put_object(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        href: &Href,
        condition: (&str, &str),
        body: &str,
    ) -> Result<Option<ETag>, CalDavError> {
        let calendar = calendar.collection();
        if !calendar.contains(href) {
            return Err(protocol("objet hors de l'agenda"));
        }
        let answer = self
            .send(
                "PUT",
                &calendar.at(href),
                credentials,
                &[("Content-Type", "text/calendar; charset=utf-8"), condition],
                Some(body.to_owned()),
                MAX_DISCOVERY_RESPONSE_BYTES,
            )
            .await
            .map_err(from_transport)?;
        if !answer.status.is_success() {
            return Err(status_error(answer.status.as_u16()));
        }
        Ok(answer.etag.as_deref().and_then(ETag::parse))
    }
}

impl CalDavClient for WebDavClient {
    async fn scheduling(
        &self,
        start: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<ServerScheduling, CalDavError> {
        if !origin.allows(start) {
            return Err(protocol("adresse hors de l'origine"));
        }
        let mut confirmed = false;
        let (url, found) = self
            .caldav_discover_at(start, origin, credentials, &mut confirmed)
            .await?;
        let principal = match &found.current_user_principal {
            Some(cited) => origin
                .cite(&url, cited)
                .ok_or_else(|| protocol("principal hors du serveur"))?,
            None => url,
        };
        let (responses, _) = self
            .caldav_propfind(
                &principal,
                credentials,
                Auth::OnChallenge(&mut confirmed),
                "0",
                xml::SCHEDULING_PROPFIND,
                MAX_DISCOVERY_RESPONSE_BYTES,
                1,
            )
            .await?;
        let props = responses.into_iter().next().unwrap_or_default();
        // Fonctions annoncées par l'en-tête `DAV` (RFC 6638 :
        // `calendar-auto-schedule`) ; sans réponse lisible, rien d'annoncé.
        let answer = self
            .send_with(
                "OPTIONS",
                &principal,
                credentials,
                Auth::OnChallenge(&mut confirmed),
                &[],
                None,
                MAX_DISCOVERY_RESPONSE_BYTES,
            )
            .await
            .map_err(from_transport)?;
        let dav = if answer.status.is_success() {
            answer.dav
        } else {
            Vec::new()
        };
        let raw = SchedulingProperties {
            dav,
            inbox: props.schedule_inbox,
            outbox: props.schedule_outbox,
            addresses: props.user_addresses,
        };
        Ok(ServerScheduling::from_server(origin, &principal, &raw))
    }

    async fn discover(
        &self,
        start: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<CalDavService, CalDavError> {
        if !origin.allows(start) {
            return Err(protocol("adresse hors de l'origine"));
        }
        // Le mot de passe ne part qu'une fois demandé par le serveur.
        let mut confirmed = false;
        let (url, found) = self
            .caldav_discover_at(start, origin, credentials, &mut confirmed)
            .await?;
        // Adresse d'un agenda : lui seul.
        if let Some(calendar) = calendar_of(
            origin,
            &url,
            &DavResponse {
                href: url.path().to_owned(),
                ..found.clone()
            },
        ) {
            return Ok(CalDavService {
                principal: url.clone(),
                calendars: vec![calendar],
                default_calendar: None,
            });
        }
        let mut principal = url.clone();
        let mut default = found.default_calendar.clone().map(|d| (url.clone(), d));
        let home = if let Some(home) = &found.calendar_home_set {
            origin.cite(&url, home)
        } else if let Some(cited) = &found.current_user_principal {
            principal = origin
                .cite(&url, cited)
                .ok_or_else(|| protocol("principal hors du serveur"))?;
            let (reached, props) = self
                .caldav_discover_at(&principal, origin, credentials, &mut confirmed)
                .await?;
            principal = reached;
            if let Some(d) = props.default_calendar {
                default = Some((principal.clone(), d));
            }
            props
                .calendar_home_set
                .as_deref()
                .and_then(|home| origin.cite(&principal, home))
        } else {
            Some(url.clone())
        }
        .ok_or(CalDavError::NoCalendar)?
        .collection();
        let (responses, _) = self
            .caldav_propfind(
                &home,
                credentials,
                Auth::OnChallenge(&mut confirmed),
                "1",
                xml::CALDAV_DISCOVERY_PROPFIND,
                MAX_DISCOVERY_RESPONSE_BYTES,
                MAX_DISCOVERY_RESPONSES,
            )
            .await?;
        let mut calendars = Vec::new();
        for response in &responses {
            if let Some(d) = &response.default_calendar {
                default = Some((home.clone(), d.clone()));
            }
            if calendars.len() < MAX_REMOTE_CALENDARS
                && let Some(calendar) = calendar_of(origin, &home, response)
                && !calendars
                    .iter()
                    .any(|c: &RemoteCalendar| c.url == calendar.url)
            {
                calendars.push(calendar);
            }
        }
        if calendars.is_empty() {
            return Err(CalDavError::NoCalendar);
        }
        Ok(CalDavService {
            principal,
            calendars,
            default_calendar: default
                .and_then(|(base, d)| origin.cite(&base, &d))
                .map(|d| d.collection()),
        })
    }

    async fn probe(&self, start: &DavUrl, origin: &SecretOrigin) -> Result<(), CalDavError> {
        if !origin.allows(start) {
            return Err(protocol("adresse hors de l'origine"));
        }
        let mut url = start.clone();
        let mut followed = 0;
        loop {
            // Jamais d'identifiants : l'hôte n'est pas encore confirmé.
            let answer = self
                .send_anonymous(
                    "PROPFIND",
                    &url,
                    &[
                        ("Depth", "0"),
                        ("Content-Type", "application/xml; charset=utf-8"),
                    ],
                    Some(xml::CALDAV_DISCOVERY_PROPFIND.to_owned()),
                    MAX_DISCOVERY_RESPONSE_BYTES,
                )
                .await
                .map_err(from_transport)?;
            match answer.status.as_u16() {
                207 => return Ok(()),
                401 if answer.basic_challenge => return Ok(()),
                301 | 302 | 303 | 307 | 308 => {
                    if followed >= MAX_REDIRECTS {
                        return Err(protocol("trop de redirections"));
                    }
                    url = origin
                        .cite(&url, answer.location.as_deref().unwrap_or_default())
                        .ok_or_else(|| protocol("redirection hors du serveur"))?;
                    followed += 1;
                }
                code => return Err(status_error(code)),
            }
        }
    }

    async fn collection_state(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
    ) -> Result<CollectionState, CalDavError> {
        let calendar = calendar.collection();
        let (responses, _) = self
            .caldav_propfind(
                &calendar,
                credentials,
                Auth::Always,
                "0",
                xml::CALENDAR_STATE_PROPFIND,
                MAX_DISCOVERY_RESPONSE_BYTES,
                1,
            )
            .await?;
        let found = responses
            .into_iter()
            .next()
            .ok_or_else(|| protocol("réponse vide"))?;
        Ok(CollectionState {
            ctag: found.ctag.as_deref().and_then(CTag::parse),
            sync_token: found.sync_token.as_deref().and_then(SyncToken::parse),
        })
    }

    async fn list(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
    ) -> Result<ResourceListing, CalDavError> {
        let calendar = calendar.collection();
        let (responses, _) = self
            .caldav_propfind(
                &calendar,
                credentials,
                Auth::Always,
                "1",
                xml::ENTRIES_PROPFIND,
                MAX_LISTING_BYTES,
                MAX_REMOTE_OBJECTS + 1,
            )
            .await?;
        let mut entries = Vec::new();
        let mut omitted = 0;
        for response in responses {
            if response.collection {
                continue;
            }
            // Ressource hors de l'agenda, sans ETag ou illisible : omise,
            // et comptée (la liste n'est plus sûre pour des suppressions).
            let Some(entry) = resource_of(&calendar, &response) else {
                omitted += 1;
                continue;
            };
            if entries.len() >= MAX_REMOTE_OBJECTS {
                return Err(CalDavError::TooLarge);
            }
            entries.push(entry);
        }
        Ok(ResourceListing { entries, omitted })
    }

    async fn changes(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        token: &SyncToken,
    ) -> Result<ResourceChanges, CalDavError> {
        let calendar = calendar.collection();
        let answer = self
            .send(
                "REPORT",
                &calendar,
                credentials,
                &[
                    ("Depth", "1"),
                    ("Content-Type", "application/xml; charset=utf-8"),
                ],
                Some(xml::sync_collection(token.as_str())),
                MAX_LISTING_BYTES,
            )
            .await
            .map_err(from_transport)?;
        let code = answer.status.as_u16();
        if code != 207 {
            // Jeton refusé (RFC 6578, `valid-sync-token`) : liste complète.
            let refused = matches!(code, 400 | 403 | 409 | 412)
                && String::from_utf8_lossy(&answer.body).contains("valid-sync-token");
            return Err(if refused {
                CalDavError::InvalidSyncToken
            } else {
                status_error(code)
            });
        }
        let (responses, next) = xml::parse_multistatus_token(&answer.body, MAX_REMOTE_OBJECTS + 1)
            .map_err(from_transport)?;
        let mut changes = ResourceChanges {
            changed: Vec::new(),
            removed: Vec::new(),
            token: next.as_deref().and_then(SyncToken::parse),
            omitted: 0,
        };
        for response in responses {
            let href = calendar
                .join(&response.href)
                .map(|url| url.href())
                .filter(|href| calendar.contains(href));
            match (href, response.status) {
                // L'agenda lui-même (réponse tronquée, 507) : ignoré.
                (None, _) if calendar.join(&response.href) == Some(calendar.clone()) => {}
                (Some(href), Some(404 | 410)) => changes.removed.push(href),
                (Some(_), _) if response.collection => {}
                (Some(_), _) => match resource_of(&calendar, &response) {
                    Some(entry) => changes.changed.push(entry),
                    None => changes.omitted += 1,
                },
                (None, _) => changes.omitted += 1,
            }
        }
        Ok(changes)
    }

    async fn fetch(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        hrefs: &[Href],
    ) -> Result<Vec<RemoteObjectData>, CalDavError> {
        if hrefs.is_empty() {
            return Ok(Vec::new());
        }
        if hrefs.len() > MAX_MULTIGET_HREFS {
            return Err(protocol("trop d'objets demandés"));
        }
        let calendar = calendar.collection();
        let answer = self
            .send(
                "REPORT",
                &calendar,
                credentials,
                &[
                    ("Depth", "1"),
                    ("Content-Type", "application/xml; charset=utf-8"),
                ],
                Some(xml::calendar_multiget(hrefs)),
                MAX_MULTIGET_BYTES,
            )
            .await
            .map_err(from_transport)?;
        if answer.status.as_u16() != 207 {
            return Err(status_error(answer.status.as_u16()));
        }
        let responses =
            xml::parse_multistatus(&answer.body, hrefs.len()).map_err(from_transport)?;
        Ok(responses
            .into_iter()
            .filter_map(|r| {
                let resource = resource_of(&calendar, &r)?;
                // Seuls les objets demandés sont repris.
                if !hrefs.contains(&resource.href) {
                    return None;
                }
                let data = r.calendar_data?;
                if data.len() > MAX_OBJECT_BYTES {
                    return None;
                }
                Some(RemoteObjectData {
                    href: resource.href,
                    etag: resource.etag,
                    data,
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
        self.put_object(calendar, credentials, href, ("If-None-Match", "*"), body)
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
        self.put_object(
            calendar,
            credentials,
            href,
            ("If-Match", if_match(etag)),
            body,
        )
        .await
    }

    async fn delete(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        href: &Href,
        etag: &ETag,
    ) -> Result<(), CalDavError> {
        let calendar = calendar.collection();
        if !calendar.contains(href) {
            return Err(protocol("objet hors de l'agenda"));
        }
        let answer = self
            .send(
                "DELETE",
                &calendar.at(href),
                credentials,
                &[("If-Match", if_match(etag))],
                None,
                MAX_DISCOVERY_RESPONSE_BYTES,
            )
            .await
            .map_err(from_transport)?;
        match answer.status.as_u16() {
            200..=299 | 404 | 410 => Ok(()),
            code => Err(status_error(code)),
        }
    }

    fn new_resource_name(&self) -> ResourceName {
        let mut bytes = [0u8; 16];
        if getrandom::fill(&mut bytes).is_err() {
            // Aléa indisponible : horloge, pour un nom unique en pratique
            // (il ne protège rien).
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default();
            bytes = nanos.to_le_bytes();
        }
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        // Toujours valide : 32 caractères hexadécimaux.
        ResourceName::parse(&hex).unwrap_or_else(|| unreachable!("nom hexadécimal"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rights_and_statuses_are_read() {
        assert!(writable(None));
        assert!(writable(Some(&["read".into(), "write-content".into()])));
        assert!(writable(Some(&["all".into()])));
        assert!(!writable(Some(&["read".into()])));
        assert_eq!(status_error(403), CalDavError::Unauthorized);
        assert_eq!(status_error(410), CalDavError::NotFound);
        assert_eq!(status_error(412), CalDavError::PreconditionFailed);
        assert_eq!(status_error(507), CalDavError::TooLarge);
        assert_eq!(status_error(502), CalDavError::Server(502));
        assert_eq!(
            from_transport(CardDavError::NoAddressBook),
            CalDavError::NoCalendar
        );
    }

    #[test]
    fn resource_names_are_random() {
        let client = WebDavClient::new(&norelly_tls::TlsClientFactory::platform())
            .unwrap_or_else(|e| panic!("{e}"));
        let a = client.new_resource_name();
        assert_eq!(a.as_str().len(), 32);
        assert_ne!(a, client.new_resource_name());
    }
}
