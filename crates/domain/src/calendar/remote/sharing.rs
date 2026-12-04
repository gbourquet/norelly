//! Partage d'un agenda en ligne (extension de partage de CalendarServer,
//! reprise par iCloud, Fastmail et, dans l'espace de noms d'ownCloud, par
//! Nextcloud). Règles, sans E/S :
//!
//! - [`ShareeId`], [`Sharee`] : personne invitée, désignée par le serveur
//!   (`mailto:`, principal), revalidée ; nom nettoyé ;
//! - [`sharing_available`], [`server_sharing`] : un agenda se partage s'il
//!   est synchronisé, modifiable, à soi, et si son serveur le permet ;
//!   sinon la raison, que l'interface explique ;
//! - [`invite`], [`removal`] : invitation (adresse validée, pas la sienne,
//!   bornée) et retrait (seulement d'une personne que le serveur liste) ;
//! - [`read_invitation`], [`pending_invitations`] : invitations reçues,
//!   adresse de l'agenda revalidée ([`SecretOrigin::cite`]) ;
//!   [`shared_calendar_name`] : nom de l'agenda d'une invitation sans
//!   nom ;
//! - [`accepted_calendar`] : agenda à relier au compte une fois
//!   l'invitation acceptée.
//!
//! L'interface ne désigne jamais une adresse de serveur : une personne à
//! retirer ou une invitation à accepter sont cherchées dans la réponse du
//! serveur, relue à chaque action.

use std::collections::HashSet;

use super::{
    CalDavService, DavUrl, Href, MAX_REMOTE_CALENDARS, RemoteCalendar, RemoteCalendarLink,
    SecretOrigin, clean_calendar_name,
};
use crate::address::EmailAddress;
use crate::calendar::agenda::{CalendarName, MAX_CALENDAR_NAME_CHARS};
use crate::calendar::itip::received_person_name;
use crate::carddav::MAX_DAV_URL_CHARS;
use crate::sender::{imitates_address, names_a_domain};

#[cfg(test)]
mod tests;

/// Personnes listées au plus pour un agenda (au-delà, omises) ; une
/// invitation de plus est refusée.
pub const MAX_SHAREES: usize = 100;
/// Invitations reçues lues au plus.
pub const MAX_SHARE_INVITATIONS: usize = 50;
/// Taille maximale d'une notification du serveur, en octets.
pub const MAX_NOTIFICATION_BYTES: usize = 64 * 1024;
/// Longueur maximale de l'identifiant d'une invitation.
pub const MAX_INVITE_UID_CHARS: usize = 256;

/// Droit donné à une personne invitée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShareAccess {
    /// Lecture seule.
    Read,
    /// Lecture et modification.
    ReadWrite,
}

impl ShareAccess {
    const ALL: [Self; 2] = [Self::Read, Self::ReadWrite];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::ReadWrite => "read-write",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.as_str() == raw)
    }
}

/// Réponse d'une personne invitée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShareStatus {
    Accepted,
    /// Pas encore de réponse.
    Pending,
    Declined,
    /// Adresse inconnue du serveur.
    Invalid,
}

/// Personne désignée par le serveur : `mailto:<adresse>` (adresse
/// validée), `principal:<chemin>` (Nextcloud) ou chemin absolu d'un
/// principal. Sous forme canonique : c'est elle qui est renvoyée au
/// serveur pour retirer un partage.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShareeId(String);

/// Préfixe d'une adresse mail.
const MAILTO: &str = "mailto:";
/// Préfixe d'un principal Nextcloud.
const PRINCIPAL: &str = "principal:";

/// Préfixe `prefix` en tête de `raw`, casse indifférente ; reste.
fn strip_prefix_ci<'a>(raw: &'a str, prefix: &str) -> Option<&'a str> {
    let head = raw.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| raw.get(prefix.len()..))
        .flatten()
}

impl ShareeId {
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if let Some(rest) = strip_prefix_ci(raw, MAILTO) {
            return EmailAddress::parse(rest)
                .ok()
                .map(|a| Self::for_address(&a));
        }
        if let Some(rest) = strip_prefix_ci(raw, PRINCIPAL) {
            let valid = !rest.is_empty()
                && rest.len() <= MAX_DAV_URL_CHARS
                && rest.bytes().all(|b| b.is_ascii_graphic() && b != b'\\')
                && !rest.split('/').any(|s| s == "." || s == "..");
            return valid.then(|| Self(format!("{PRINCIPAL}{rest}")));
        }
        if raw.starts_with('/') {
            return Href::parse(raw).ok().map(|h| Self(h.as_str().to_owned()));
        }
        None
    }

    /// Personne désignée par son adresse mail.
    #[must_use]
    pub fn for_address(address: &EmailAddress) -> Self {
        Self(format!("{MAILTO}{address}"))
    }

    /// Adresse mail, si la personne est désignée par elle.
    #[must_use]
    pub fn address(&self) -> Option<EmailAddress> {
        self.0
            .strip_prefix(MAILTO)
            .and_then(|a| EmailAddress::parse(a).ok())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Personne qui a accès à un agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sharee {
    pub id: ShareeId,
    /// Nom donné par le serveur, nettoyé comme celui d'un participant
    /// ([`received_person_name`]) ; vide s'il n'en donne pas, s'il ne
    /// garde rien de visible, ou s'il pourrait faire passer la personne
    /// pour une autre (même règle que pour l'invitant, voir
    /// `inviter_name`).
    pub name: String,
    pub access: ShareAccess,
    pub status: ShareStatus,
}

impl Sharee {
    /// Personne lue dans la réponse du serveur ; `None` si elle n'est pas
    /// désignée par une forme admise.
    #[must_use]
    pub fn read(id: &str, name: &str, access: ShareAccess, status: ShareStatus) -> Option<Self> {
        let id = ShareeId::parse(id)?;
        let name = inviter_name(name, id.address().is_some());
        Some(Self {
            id,
            name,
            access,
            status,
        })
    }
}

/// Forme de l'extension de partage annoncée par le serveur : mêmes
/// éléments, espace de noms différent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShareDialect {
    /// `http://calendarserver.org/ns/` (iCloud, Fastmail).
    CalendarServer,
    /// `http://owncloud.org/ns` (Nextcloud).
    OwnCloud,
}

/// Partage d'un agenda, tel que le serveur le décrit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CalendarShares {
    /// Extension annoncée pour cet agenda (`allowed-sharing-modes`,
    /// `invite`) ; `None` : le serveur ne permet pas de le partager.
    pub dialect: Option<ShareDialect>,
    /// L'agenda est partagé avec l'utilisateur par quelqu'un d'autre.
    pub shared_with_me: bool,
    /// Personnes qui ont accès, au plus [`MAX_SHAREES`], sans doublon.
    pub sharees: Vec<Sharee>,
    /// Personnes omises (illisibles, en double, au-delà de la borne).
    pub omitted: usize,
}

/// Personnes lues, sans doublon, au plus [`MAX_SHAREES`] ; les autres
/// sont comptées dans `omitted`.
#[must_use]
pub fn bounded_sharees(read: Vec<Option<Sharee>>) -> (Vec<Sharee>, usize) {
    let total = read.len();
    let mut seen = HashSet::new();
    let sharees: Vec<Sharee> = read
        .into_iter()
        .flatten()
        .filter(|s| seen.insert(s.id.clone()))
        .take(MAX_SHAREES)
        .collect();
    let omitted = total - sharees.len();
    (sharees, omitted)
}

/// Raison pour laquelle un agenda ne peut pas être partagé, expliquée à
/// l'utilisateur à la place de l'action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SharingUnavailable {
    /// Agenda sur cet ordinateur seulement (pas d'agenda en ligne relié).
    #[error("agenda non synchronisé")]
    NotSynchronized,
    /// Agenda en lecture seule ou partagé avec l'utilisateur : seul son
    /// propriétaire peut le partager.
    #[error("agenda d'un autre propriétaire")]
    NotOwner,
    /// Le serveur ne permet pas de partager cet agenda.
    #[error("partage non pris en charge par le serveur")]
    NotSupported,
}

/// Premier contrôle, sans le serveur : agenda relié (`link`) et
/// modifiable.
pub fn sharing_available(link: Option<&RemoteCalendarLink>) -> Result<(), SharingUnavailable> {
    match link {
        None => Err(SharingUnavailable::NotSynchronized),
        Some(l) if !l.writable => Err(SharingUnavailable::NotOwner),
        Some(_) => Ok(()),
    }
}

/// L'agenda `calendar` appartient à un autre que l'utilisateur : son
/// propriétaire (`DAV:owner`, RFC 3744) et l'utilisateur
/// (`DAV:current-user-principal`, RFC 5397), cités par le serveur dans sa
/// réponse sur l'agenda, désignent deux principaux différents. C'est la
/// seule marque d'un agenda partagé avec l'utilisateur en lecture-écriture
/// sur Nextcloud, qui ne le marque pas `shared`. Chemins comparés décodés,
/// sans `/` final ; l'un des deux absent ou illisible (hors de l'origine
/// de l'agenda) : non, rien ne le montre.
#[must_use]
pub fn owned_by_someone_else(calendar: &DavUrl, owner: Option<&str>, me: Option<&str>) -> bool {
    let principal = |href: Option<&str>| {
        href.and_then(|h| calendar.join(h))
            .map(|u| decoded(u.path()))
    };
    match (principal(owner), principal(me)) {
        (Some(owner), Some(me)) => owner != me,
        _ => false,
    }
}

/// Chemin décodé (`%XX`), sans `/` final : deux écritures d'un même
/// principal se comparent égales.
fn decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out)
        .trim_end_matches('/')
        .to_owned()
}

/// Contrôle du serveur : extension annoncée, agenda qui n'est pas partagé
/// avec l'utilisateur.
pub fn server_sharing(shares: &CalendarShares) -> Result<ShareDialect, SharingUnavailable> {
    if shares.shared_with_me {
        return Err(SharingUnavailable::NotOwner);
    }
    shares.dialect.ok_or(SharingUnavailable::NotSupported)
}

/// Changement demandé au serveur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareChange {
    /// Invite la personne, ou change son droit.
    Set {
        sharee: ShareeId,
        access: ShareAccess,
    },
    /// Retire le partage.
    Remove(ShareeId),
}

/// Invitation ou retrait refusé, sans effet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ShareError {
    /// Inviter sa propre adresse.
    #[error("propre adresse")]
    OwnAddress,
    #[error("trop de personnes invitées")]
    TooManySharees,
    /// Personne que le serveur ne liste pas pour cet agenda.
    #[error("personne inconnue")]
    UnknownSharee,
}

/// Invitation de `address` avec le droit `access` sur un agenda partagé
/// comme `shares` : refusée pour l'une des adresses du compte (`own`,
/// casse du domaine indifférente) ; une personne déjà invitée voit son
/// droit changer ; une de plus au-delà de [`MAX_SHAREES`] est refusée.
pub fn invite(
    shares: &CalendarShares,
    own: &[EmailAddress],
    address: &EmailAddress,
    access: ShareAccess,
) -> Result<ShareChange, ShareError> {
    let same = |a: &EmailAddress| a.to_string().eq_ignore_ascii_case(&address.to_string());
    if own.iter().any(same) {
        return Err(ShareError::OwnAddress);
    }
    let known = shares
        .sharees
        .iter()
        .find(|s| s.id.address().as_ref().is_some_and(same));
    if known.is_none() && shares.sharees.len() + shares.omitted >= MAX_SHAREES {
        return Err(ShareError::TooManySharees);
    }
    let sharee = known.map_or_else(|| ShareeId::for_address(address), |s| s.id.clone());
    Ok(ShareChange::Set { sharee, access })
}

/// Retrait du partage de la personne `raw` (sa forme canonique, reçue de
/// l'interface) : seulement si le serveur la liste pour cet agenda.
pub fn removal(shares: &CalendarShares, raw: &str) -> Result<ShareChange, ShareError> {
    shares
        .sharees
        .iter()
        .find(|s| s.id.as_str() == raw)
        .map(|s| ShareChange::Remove(s.id.clone()))
        .ok_or(ShareError::UnknownSharee)
}

// ---------------------------------------------------------------------------
// Invitations reçues
// ---------------------------------------------------------------------------

/// Identifiant d'une invitation reçue (`uid` de la notification).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InviteUid(String);

impl InviteUid {
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let valid = !raw.is_empty()
            && raw.len() <= MAX_INVITE_UID_CHARS
            && raw.bytes().all(|b| b.is_ascii_graphic());
        valid.then(|| Self(raw.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Invitation telle que lue dans une notification, avant validation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawInvitation {
    pub uid: String,
    /// Adresse de l'agenda partagé (`hosturl`).
    pub calendar: String,
    /// Personne invitée (l'utilisateur), renvoyée dans la réponse.
    pub sharee: String,
    /// Propriétaire (`organizer`), s'il est désigné.
    pub owner: Option<String>,
    pub owner_name: String,
    /// Nom de l'agenda (`summary`).
    pub name: String,
    pub access: Option<ShareAccess>,
    pub status: Option<ShareStatus>,
}

/// Invitation reçue, validée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareInvitation {
    pub uid: InviteUid,
    pub dialect: ShareDialect,
    /// Adresse de l'agenda partagé, revalidée.
    pub calendar: DavUrl,
    pub sharee: ShareeId,
    /// Adresse du propriétaire, si le serveur la donne.
    pub owner: Option<EmailAddress>,
    /// Nom du propriétaire, nettoyé ; vide s'il n'en a pas, ou s'il
    /// pourrait faire passer l'invitant pour un autre ([`read_invitation`]).
    pub owner_name: String,
    /// Nom de l'agenda, nettoyé ; vide s'il n'en a pas ou s'il imite une
    /// adresse ([`read_invitation`]).
    pub name: String,
    pub access: ShareAccess,
    pub status: ShareStatus,
}

/// Invitation `raw` lue dans une notification de `base` : identifiant,
/// personne invitée et adresse de l'agenda valides (l'adresse citée est
/// retenue si `origin` l'admet, [`SecretOrigin::cite`]) ; droit absent :
/// lecture seule ; réponse absente : en attente. `None` sinon.
#[must_use]
pub fn read_invitation(
    raw: &RawInvitation,
    dialect: ShareDialect,
    origin: &SecretOrigin,
    base: &DavUrl,
) -> Option<ShareInvitation> {
    let owner = raw
        .owner
        .as_deref()
        .and_then(ShareeId::parse)
        .and_then(|o| o.address());
    let owner_name = inviter_name(&raw.owner_name, owner.is_some());
    Some(ShareInvitation {
        uid: InviteUid::parse(&raw.uid)?,
        dialect,
        calendar: origin.cite(base, &raw.calendar)?.collection(),
        sharee: ShareeId::parse(&raw.sharee)?,
        owner,
        owner_name,
        name: invited_calendar_name(&raw.name),
        access: raw.access.unwrap_or(ShareAccess::Read),
        status: raw.status.unwrap_or(ShareStatus::Pending),
    })
}

/// Nom `raw` de l'agenda d'une invitation, nettoyé
/// ([`clean_calendar_name`]) ; vide s'il imite une adresse : ce nom vient
/// de l'invitant et s'affiche comme le sien. Un nom de domaine reste admis
/// (« Jours fériés fr.wikipedia.org »).
fn invited_calendar_name(raw: &str) -> String {
    let name = clean_calendar_name(raw);
    if imitates_address(&name) {
        String::new()
    } else {
        name
    }
}

/// Nom `raw` de l'invitant ou d'une personne qui a accès à l'agenda, à
/// afficher, nettoyé comme celui d'un participant
/// ([`received_person_name`], vide s'il ne garde rien de visible) ; vide
/// aussi s'il imite une adresse, ou s'il contient un nom de domaine sans
/// adresse connue pour le démentir (comme pour l'expéditeur d'un mail,
/// [`crate::sender`]). L'adresse, quand elle est connue, s'affiche
/// toujours à côté.
fn inviter_name(raw: &str, address_known: bool) -> String {
    let name = received_person_name(raw, MAX_CALENDAR_NAME_CHARS);
    if imitates_address(&name) || (!address_known && names_a_domain(&name)) {
        String::new()
    } else {
        name
    }
}

/// Nom donné à l'agenda d'une invitation acceptée que ni le serveur ni
/// l'invitation ne nomment : l'invitant, comme l'interface le montre (nom
/// suivi de l'adresse entre parenthèses, ou l'un des deux), sinon l'hôte
/// de l'agenda ; au plus [`MAX_CALENDAR_NAME_CHARS`] caractères. Trop
/// long, le nom de l'invitant est raccourci (« … ») et l'adresse gardée
/// entière tant qu'elle tient à côté ; sinon l'adresse seule est montrée,
/// raccourcie si besoin par [`shorten_address`] (jamais une partie locale
/// tronquée, qui se lirait comme une autre adresse : « …@domaine »). Un
/// hôte trop long perd ses premiers labels entiers. `None` seulement si
/// aucun nom valable ne peut être formé (inatteignable : l'hôte n'est
/// jamais vide).
#[must_use]
pub fn shared_calendar_name(invitation: &ShareInvitation) -> Option<CalendarName> {
    let name = invitation.owner_name.as_str();
    let address = invitation.owner.as_ref().map(ToString::to_string);
    let shown = match (name.is_empty(), address) {
        (false, Some(address)) => {
            // « nom (adresse) » : le nom cède la place, au moins un
            // caractère suivi de « … ».
            let suffix = format!(" ({address})");
            let room = MAX_CALENDAR_NAME_CHARS.saturating_sub(suffix.chars().count());
            if room >= 2 {
                format!("{}{suffix}", keep_start(name, room))
            } else {
                shorten_address(&address, MAX_CALENDAR_NAME_CHARS)
            }
        }
        (false, None) => keep_start(name, MAX_CALENDAR_NAME_CHARS),
        (true, Some(address)) => shorten_address(&address, MAX_CALENDAR_NAME_CHARS),
        (true, None) => keep_labels(
            &super::confirmation_host(&invitation.calendar),
            MAX_CALENDAR_NAME_CHARS,
        ),
    };
    CalendarName::new(&clean_calendar_name(&shown)).ok()
}

/// `text` en au plus `max` caractères : coupé à la fin, marqué « … ».
fn keep_start(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

/// `address` en au plus `max` caractères. Trop longue, sa partie locale
/// n'est jamais gardée en partie (elle se lirait comme une autre
/// adresse) : « …@domaine », et un domaine encore trop long perd ses
/// premiers labels ([`keep_labels`]).
fn shorten_address(address: &str, max: usize) -> String {
    if address.chars().count() <= max {
        return address.to_owned();
    }
    let domain = address.rsplit_once('@').map_or(address, |(_, d)| d);
    if domain.chars().count() + 2 <= max {
        format!("…@{domain}")
    } else {
        keep_labels(domain, max)
    }
}

/// `host` en au plus `max` caractères : trop long, ses premiers labels
/// sont retirés entiers et remplacés par « … » ; la fin (le domaine)
/// reste. Un dernier label plus long que `max` (inatteignable : un label
/// DNS a 63 caractères au plus) est coupé au début.
fn keep_labels(host: &str, max: usize) -> String {
    if host.chars().count() <= max {
        return host.to_owned();
    }
    host.match_indices('.')
        .map(|(i, _)| &host[i + 1..])
        .find(|rest| rest.chars().count() < max)
        .map_or_else(|| keep_end(host, max), |rest| format!("…{rest}"))
}

/// `text` en au plus `max` caractères : coupé au début, marqué « … ».
fn keep_end(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().skip(count - max.saturating_sub(1)).collect();
    format!("…{kept}")
}

/// Invitations à présenter : en attente de réponse, sans doublon
/// (identifiant ou agenda), au plus [`MAX_SHARE_INVITATIONS`].
#[must_use]
pub fn pending_invitations(read: Vec<ShareInvitation>) -> Vec<ShareInvitation> {
    let mut uids = HashSet::new();
    let mut calendars = HashSet::new();
    read.into_iter()
        .filter(|i| i.status == ShareStatus::Pending)
        .filter(|i| uids.insert(i.uid.clone()) && calendars.insert(i.calendar.clone()))
        .take(MAX_SHARE_INVITATIONS)
        .collect()
}

/// Boîte des invitations reçues d'un compte : adresse où répondre
/// (`calendar-home-set`), invitations lues.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShareInbox {
    /// `None` : le serveur n'a pas de boîte de notifications (aucune
    /// invitation à accepter, ou acceptation automatique).
    pub home: Option<DavUrl>,
    pub invitations: Vec<ShareInvitation>,
}

/// Agenda à relier au compte après l'acceptation d'une invitation : celui
/// que le serveur a désigné (`shared_as`), sinon le seul agenda
/// d'événements de `service` qui n'est pas déjà relié. `None` s'il n'y en
/// a pas, s'il est déjà relié ou si le compte a déjà
/// [`MAX_REMOTE_CALENDARS`] agendas reliés.
#[must_use]
pub fn accepted_calendar(
    service: &CalDavService,
    shared_as: Option<&DavUrl>,
    linked: &[RemoteCalendarLink],
) -> Option<RemoteCalendar> {
    if linked.len() >= MAX_REMOTE_CALENDARS {
        return None;
    }
    let is_linked = |c: &RemoteCalendar| {
        linked
            .iter()
            .any(|l| l.url.collection() == c.url.collection())
    };
    let mut candidates = service
        .calendars
        .iter()
        .filter(|c| c.events && !is_linked(c));
    match shared_as {
        Some(target) => candidates
            .find(|c| c.url.collection() == target.collection())
            .cloned(),
        None => {
            let first = candidates.next()?;
            candidates.next().is_none().then(|| first.clone())
        }
    }
}
