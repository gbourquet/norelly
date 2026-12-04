//! Partage d'un agenda en HTTPS (`CalendarSharing`), sur le transport du
//! client CalDAV ([`crate::caldav`]) : même politique (HTTPS seul,
//! certificats de la plateforme, HTTP Basic, ni cookies ni `Referer`,
//! réponses bornées).
//!
//! - partage d'un agenda : `PROPFIND` (profondeur 0) des propriétés de
//!   partage, `POST` de `share` à l'adresse de l'agenda relié ;
//! - invitations reçues : boîte de notifications et dossier des agendas
//!   lus sur le principal découvert, chaque notification lue sous la
//!   boîte seulement ; toute adresse citée par le serveur (boîte,
//!   notification, dossier, agenda partagé, `shared-as`) n'est suivie que
//!   si l'origine du secret l'admet ([`SecretOrigin::cite`]) ;
//! - aucune décision ici : personnes et invitations sont revalidées par le
//!   domaine (`calendar::remote::sharing`).

use norelly_domain::calendar::remote::sharing::{
    CalendarShares, MAX_NOTIFICATION_BYTES, MAX_SHARE_INVITATIONS, ShareChange, ShareDialect,
    ShareInbox, ShareInvitation, Sharee, bounded_sharees, owned_by_someone_else, read_invitation,
};
use norelly_domain::calendar::remote::{
    DavCredentials, DavUrl, MAX_DISCOVERY_RESPONSE_BYTES, SecretOrigin,
};
use norelly_domain::ports::{CalDavError, CalendarSharing};

use crate::caldav::{from_transport, status_error};
use crate::client::WebDavClient;
use crate::sharing_xml::{
    INBOX_PROPFIND, NOTIFICATIONS_PROPFIND, SHARES_PROPFIND, parse_inbox, parse_notification,
    parse_notification_list, parse_reply, parse_shares, reply_body, share_body,
};

/// Réponses lues au plus dans la liste d'une boîte de notifications
/// (invitations et autres notifications).
const MAX_NOTIFICATION_RESPONSES: usize = 1000;
/// Notifications lues au plus par passage (invitations et autres).
const MAX_NOTIFICATIONS_READ: usize = 2 * MAX_SHARE_INVITATIONS;

const XML_CONTENT: (&str, &str) = ("Content-Type", "application/xml; charset=utf-8");

fn protocol(message: &str) -> CalDavError {
    CalDavError::Protocol(message.to_owned())
}

impl WebDavClient {
    /// `PROPFIND` de profondeur `depth` vers `url`, corps de la réponse
    /// `207`.
    async fn sharing_propfind(
        &self,
        url: &DavUrl,
        credentials: &DavCredentials,
        depth: &str,
        body: &str,
    ) -> Result<Vec<u8>, CalDavError> {
        let answer = self
            .send(
                "PROPFIND",
                url,
                credentials,
                &[("Depth", depth), XML_CONTENT],
                Some(body.to_owned()),
                MAX_DISCOVERY_RESPONSE_BYTES,
            )
            .await
            .map_err(from_transport)?;
        if answer.status.as_u16() != 207 {
            return Err(status_error(answer.status.as_u16()));
        }
        Ok(answer.body)
    }

    /// `POST` d'un corps XML vers `url`, corps de la réponse en succès.
    async fn sharing_post(
        &self,
        url: &DavUrl,
        credentials: &DavCredentials,
        body: String,
    ) -> Result<Vec<u8>, CalDavError> {
        let answer = self
            .send(
                "POST",
                url,
                credentials,
                &[XML_CONTENT],
                Some(body),
                MAX_DISCOVERY_RESPONSE_BYTES,
            )
            .await
            .map_err(from_transport)?;
        if !answer.status.is_success() {
            return Err(status_error(answer.status.as_u16()));
        }
        Ok(answer.body)
    }

    /// Invitation lue à l'adresse `url` d'une notification ; `None` si ce
    /// n'en est pas une, si elle est illisible ou refusée par le domaine.
    async fn read_notification(
        &self,
        url: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<Option<ShareInvitation>, CalDavError> {
        let answer = match self
            .send("GET", url, credentials, &[], None, MAX_NOTIFICATION_BYTES)
            .await
            .map_err(from_transport)
        {
            Ok(answer) => answer,
            Err(CalDavError::TooLarge) => return Ok(None),
            Err(e) => return Err(e),
        };
        if !answer.status.is_success() {
            return Ok(None);
        }
        Ok(parse_notification(&answer.body)
            .ok()
            .flatten()
            .and_then(|(dialect, raw)| read_invitation(&raw, dialect, origin, url)))
    }
}

impl CalendarSharing for WebDavClient {
    async fn shares(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
    ) -> Result<CalendarShares, CalDavError> {
        let calendar = calendar.collection();
        let body = self
            .sharing_propfind(&calendar, credentials, "0", SHARES_PROPFIND)
            .await?;
        let raw = parse_shares(&body)?;
        let (sharees, omitted) = bounded_sharees(
            raw.sharees
                .iter()
                .map(|s| Sharee::read(&s.href, &s.name, s.access, s.status))
                .collect(),
        );
        Ok(CalendarShares {
            dialect: raw.dialect,
            shared_with_me: raw.shared_with_me
                || owned_by_someone_else(&calendar, raw.owner.as_deref(), raw.me.as_deref()),
            sharees,
            omitted: omitted + raw.unreadable,
        })
    }

    async fn update_share(
        &self,
        calendar: &DavUrl,
        credentials: &DavCredentials,
        dialect: ShareDialect,
        change: &ShareChange,
    ) -> Result<(), CalDavError> {
        self.sharing_post(
            &calendar.collection(),
            credentials,
            share_body(dialect, change),
        )
        .await
        .map(|_| ())
    }

    async fn inbox(
        &self,
        principal: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<ShareInbox, CalDavError> {
        if !origin.allows(principal) {
            return Err(protocol("principal hors du serveur"));
        }
        let body = self
            .sharing_propfind(principal, credentials, "0", INBOX_PROPFIND)
            .await?;
        let raw = parse_inbox(&body)?;
        let cite = |href: Option<String>| {
            href.and_then(|h| origin.cite(principal, &h))
                .map(|u| u.collection())
        };
        let (Some(notifications), home) = (cite(raw.notifications), cite(raw.home)) else {
            return Ok(ShareInbox::default());
        };
        let body = self
            .sharing_propfind(&notifications, credentials, "1", NOTIFICATIONS_PROPFIND)
            .await?;
        let hrefs = parse_notification_list(
            &body,
            MAX_NOTIFICATION_RESPONSES,
            MAX_NOTIFICATIONS_READ + 1,
        )?;
        let mut invitations = Vec::new();
        for href in hrefs {
            let Some(url) = origin
                .cite(&notifications, &href)
                .filter(|u| u.same_origin(&notifications) && notifications.contains(&u.href()))
            else {
                continue;
            };
            if let Some(invitation) = self.read_notification(&url, origin, credentials).await? {
                invitations.push(invitation);
            }
            if invitations.len() >= MAX_SHARE_INVITATIONS {
                break;
            }
        }
        Ok(ShareInbox { home, invitations })
    }

    async fn reply(
        &self,
        home: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
        invitation: &ShareInvitation,
        accept: bool,
    ) -> Result<Option<DavUrl>, CalDavError> {
        if !origin.allows(home) {
            return Err(protocol("dossier des agendas hors du serveur"));
        }
        let body = self
            .sharing_post(
                &home.collection(),
                credentials,
                reply_body(invitation, accept),
            )
            .await?;
        if !accept {
            return Ok(None);
        }
        Ok(parse_reply(&body)
            .ok()
            .flatten()
            .and_then(|href| origin.cite(home, &href))
            .map(|u| u.collection()))
    }
}
