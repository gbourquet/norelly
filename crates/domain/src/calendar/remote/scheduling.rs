//! Invitations envoyées par le serveur de l'agenda en ligne (RFC 6638,
//! ADR-019).
//!
//! Un serveur qui annonce `calendar-auto-schedule` envoie lui-même les
//! invitations, mises à jour, annulations et réponses des réunions
//! enregistrées dans ses agendas, pour les adresses de son compte
//! (`calendar-user-address-set`). Pour un tel agenda, Norelly n'envoie
//! pas de mail (sinon chaque participant recevrait deux messages) et
//! n'écrit pas `SCHEDULE-AGENT=CLIENT` ; sinon, il garde l'envoi par mail.
//!
//! - [`ServerScheduling`] : ce que le serveur annonce, adresses citées
//!   revalidées ([`ServerScheduling::from_server`]) ;
//! - [`invitation_route`] : par où part un message iTIP ;
//! - [`schedule_agent_for`] : qui envoie, écrit sur les réunions
//!   enregistrées sur le serveur ;
//! - [`inbox_sender`], [`in_inbox`] : messages déposés par le serveur
//!   dans la boîte de réception d'agenda (`schedule-inbox`), traités
//!   comme les invitations reçues par mail.

use std::collections::HashSet;

use super::{DavUrl, ETag, Href, RemoteResource, ScheduleAgent, SecretOrigin};
use crate::address::EmailAddress;
use crate::calendar::itip::{ItipMessage, Method, same_address};
use crate::mailbox::Correspondent;

#[cfg(test)]
mod tests;

/// Adresses du compte gardées au plus (`calendar-user-address-set`).
pub const MAX_SCHEDULING_ADDRESSES: usize = 20;

/// Propriétés lues sur le serveur, telles quelles : valeurs de l'en-tête
/// `DAV`, adresses citées de la boîte de réception (`schedule-inbox-URL`)
/// et d'envoi (`schedule-outbox-URL`), adresses du compte
/// (`calendar-user-address-set`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SchedulingProperties {
    pub dav: Vec<String>,
    pub inbox: Option<String>,
    pub outbox: Option<String>,
    pub addresses: Vec<String>,
}

/// Envoi des invitations par le serveur, tel qu'il l'annonce.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerScheduling {
    auto_schedule: bool,
    inbox: Option<DavUrl>,
    outbox: Option<DavUrl>,
    addresses: Vec<EmailAddress>,
}

impl ServerScheduling {
    /// Envoi annoncé par le serveur : `auto_schedule`, boîtes et adresses
    /// du compte (au plus [`MAX_SCHEDULING_ADDRESSES`], sans doublon).
    #[must_use]
    pub fn new(
        auto_schedule: bool,
        inbox: Option<DavUrl>,
        outbox: Option<DavUrl>,
        addresses: Vec<EmailAddress>,
    ) -> Self {
        let mut kept: Vec<EmailAddress> = Vec::new();
        for address in addresses {
            if kept.len() == MAX_SCHEDULING_ADDRESSES {
                break;
            }
            if !kept.iter().any(|k| same_address(k, &address)) {
                kept.push(address);
            }
        }
        Self {
            auto_schedule,
            inbox,
            outbox,
            addresses: kept,
        }
    }

    /// D'après les propriétés `raw` lues au principal `principal` : les
    /// boîtes citées sont retenues si `origin` les admet
    /// ([`SecretOrigin::cite`]), seules les adresses `mailto:` valides du
    /// compte sont gardées.
    #[must_use]
    pub fn from_server(
        origin: &SecretOrigin,
        principal: &DavUrl,
        raw: &SchedulingProperties,
    ) -> Self {
        let cite = |href: &Option<String>| {
            href.as_deref()
                .and_then(|href| origin.cite(principal, href))
                .map(|url| url.collection())
        };
        Self::new(
            raw.dav.iter().any(|value| announces_auto_schedule(value)),
            cite(&raw.inbox),
            cite(&raw.outbox),
            raw.addresses
                .iter()
                .filter_map(|a| scheduling_address(a))
                .collect(),
        )
    }

    /// Le serveur annonce `calendar-auto-schedule`.
    #[must_use]
    pub const fn auto_schedule(&self) -> bool {
        self.auto_schedule
    }

    /// Boîte de réception d'agenda (`schedule-inbox-URL`).
    #[must_use]
    pub const fn inbox(&self) -> Option<&DavUrl> {
        self.inbox.as_ref()
    }

    /// Boîte d'envoi d'agenda (`schedule-outbox-URL`).
    #[must_use]
    pub const fn outbox(&self) -> Option<&DavUrl> {
        self.outbox.as_ref()
    }

    /// Adresses du compte sur le serveur.
    #[must_use]
    pub fn addresses(&self) -> &[EmailAddress] {
        &self.addresses
    }

    /// Le serveur envoie les messages de l'adresse `address` : il annonce
    /// `calendar-auto-schedule` et une boîte d'envoi, et l'adresse est
    /// l'une de celles du compte.
    #[must_use]
    pub fn sends_for(&self, address: &EmailAddress) -> bool {
        self.auto_schedule
            && self.outbox.is_some()
            && self.addresses.iter().any(|a| same_address(a, address))
    }
}

/// Voie d'envoi d'un message iTIP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvitationRoute {
    /// Par mail (iMIP), par la file d'envoi du compte.
    Mail,
    /// Par le serveur de l'agenda, à l'enregistrement de la réunion :
    /// aucun mail.
    Server,
}

/// Voie du message de méthode `method` envoyé sous l'adresse `sender`,
/// pour une réunion rangée dans un agenda dont le serveur annonce
/// `scheduling` (`None` : agenda local, ou non relié).
#[must_use]
pub fn invitation_route(
    method: Method,
    sender: &EmailAddress,
    scheduling: Option<&ServerScheduling>,
) -> InvitationRoute {
    // Seuls l'enregistrement d'une réunion (invitation, mise à jour,
    // annulation) et la réponse d'un participant passent par le serveur ;
    // une proposition d'horaire et son refus partent toujours par mail.
    let scheduled = matches!(method, Method::Request | Method::Cancel | Method::Reply);
    if scheduled && scheduling.is_some_and(|s| s.sends_for(sender)) {
        InvitationRoute::Server
    } else {
        InvitationRoute::Mail
    }
}

/// Qui envoie les invitations des réunions du compte d'adresse `account`
/// enregistrées sur un serveur qui annonce `scheduling`.
#[must_use]
pub fn schedule_agent_for(
    account: &EmailAddress,
    scheduling: Option<&ServerScheduling>,
) -> ScheduleAgent {
    if scheduling.is_some_and(|s| s.sends_for(account)) {
        ScheduleAgent::Server
    } else {
        ScheduleAgent::Client
    }
}

/// Expéditeur présumé d'un message déposé par le serveur dans la boîte de
/// réception d'agenda.
#[must_use]
pub fn inbox_sender(message: &ItipMessage) -> Vec<Correspondent> {
    let Some(event) = message.main_event() else {
        return Vec::new();
    };
    let input = event.input();
    match message.method() {
        Method::Reply | Method::Counter => match input.attendees.as_slice() {
            [attendee] => vec![Correspondent::new(
                &attendee.name,
                &attendee.address.to_string(),
            )],
            _ => Vec::new(),
        },
        _ => input
            .organizer
            .iter()
            .map(|o| Correspondent::new(&o.name, &o.address.to_string()))
            .collect(),
    }
}

/// Le message `href` cité par le serveur est dans la boîte `inbox`.
#[must_use]
pub fn in_inbox(inbox: &DavUrl, href: &Href) -> bool {
    inbox.contains(href)
}

/// Messages de la boîte de réception d'agenda déjà lus et laissés sur le
/// serveur (refusés ou sans effet) : seuls les messages appliqués en sont
/// supprimés, les autres restent pour les autres clients de
/// l'utilisateur. Ils sont sautés tant que leur ETag ne change pas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeenInboxMessages(HashSet<(Href, ETag)>);

impl SeenInboxMessages {
    /// Messages de la boîte `inbox` à lire parmi ceux de la liste
    /// `listed` : sous la boîte, pas déjà vus avec la même ETag, au plus
    /// `limit`. Les messages vus qui ne sont plus listés tels quels sont
    /// oubliés.
    pub fn to_read(
        &mut self,
        inbox: &DavUrl,
        listed: Vec<RemoteResource>,
        limit: usize,
    ) -> Vec<Href> {
        let listed: Vec<(Href, ETag)> = listed
            .into_iter()
            .filter(|item| in_inbox(inbox, &item.href))
            .map(|item| (item.href, item.etag))
            .collect();
        let still_listed: HashSet<&(Href, ETag)> = listed.iter().collect();
        self.0.retain(|seen| still_listed.contains(seen));
        listed
            .iter()
            .filter(|item| !self.0.contains(*item))
            .take(limit)
            .map(|(href, _)| href.clone())
            .collect()
    }

    /// Retient le message `href`, dans sa version `etag`, laissé sur le
    /// serveur.
    pub fn remember(&mut self, href: Href, etag: ETag) {
        self.0.insert((href, etag));
    }
}

/// Une valeur de l'en-tête `DAV` (liste séparée par des virgules) annonce
/// `calendar-auto-schedule`.
fn announces_auto_schedule(value: &str) -> bool {
    value
        .split(',')
        .any(|token| token.trim().eq_ignore_ascii_case("calendar-auto-schedule"))
}

/// Adresse mail d'une adresse du compte (`mailto:…`, casse indifférente) ;
/// `None` pour une autre forme (chemin du principal, `urn:uuid:`).
fn scheduling_address(raw: &str) -> Option<EmailAddress> {
    let raw = raw.trim();
    let scheme = raw.get(..7)?;
    if !scheme.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    EmailAddress::parse(raw.get(7..)?).ok()
}
