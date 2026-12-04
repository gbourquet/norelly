//! Abonnement à un agenda publié par lien (`webcal://` ou `https://`) :
//! adresse du flux, validateurs du rafraîchissement conditionnel,
//! échéance du prochain rafraîchissement, objets gardés d'un flux. Sans
//! E/S : la récupération passe par le port
//! [`crate::ports::CalendarFeedFetcher`], l'instant courant est reçu en
//! paramètre.
//!
//! Un agenda abonné est en lecture seule : ses événements ne viennent que
//! du flux, chaque rafraîchissement remplace tout son contenu. Il est
//! rangé « Sur cet ordinateur ».
//!
//! L'adresse d'un flux porte souvent un jeton d'accès (dans son chemin ou
//! sa requête) : elle est traitée comme un secret. Son `Debug` ne montre
//! que l'origine, elle n'a pas de `Display` ; seule [`FeedUrl::expose`]
//! la rend en entier, pour la requête et le stockage.

use std::collections::HashSet;
use std::fmt;
use std::net::IpAddr;

use super::agenda::{CalendarError, CalendarId, CalendarName, MAX_CALENDAR_NAME_CHARS};
use super::codec::{CalendarCodecError, DecodedCalendar, MAX_ICALENDAR_BYTES};
use super::object::CalendarObject;
use super::time::Instant;
use crate::carddav::{DavUrlError, canonical_path, split_authority};
use crate::credentials::Secret;
use crate::endpoint::Host;
use crate::reading::is_public_address;

/// Longueur maximale de l'adresse d'un flux, en caractères.
pub const MAX_FEED_URL_CHARS: usize = 2048;
/// Redirections suivies au plus pour atteindre un flux.
pub const MAX_FEED_REDIRECTS: usize = 5;
/// Taille maximale d'un flux lu, en octets : celle d'un fichier iCalendar.
pub const MAX_FEED_BYTES: usize = MAX_ICALENDAR_BYTES;
/// Longueur maximale d'un validateur (`ETag`, `Last-Modified`) gardé.
pub const MAX_FEED_VALIDATOR_CHARS: usize = 256;
/// Délai entre deux rafraîchissements réussis d'un abonnement : quatre
/// heures.
pub const REFRESH_INTERVAL_SECONDS: i64 = 4 * 3600;
/// Délai avant de réessayer après un échec : trente minutes.
pub const RETRY_INTERVAL_SECONDS: i64 = 30 * 60;

/// Adresse de flux refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FeedUrlError {
    #[error("adresse vide")]
    Empty,
    #[error("adresse trop longue")]
    TooLong,
    /// Seuls `webcal://`, `webcals://` et `https://` sont permis : un flux
    /// n'est jamais lu en clair.
    #[error("adresse ni webcal ni HTTPS")]
    NotHttps,
    /// Identifiants dans l'adresse.
    #[error("identifiants dans l'adresse")]
    UserInfo,
    #[error("nom d'hôte invalide")]
    InvalidHost,
    #[error("port invalide")]
    InvalidPort,
    #[error("chemin invalide")]
    InvalidPath,
    #[error("requête invalide")]
    InvalidQuery,
}

impl From<DavUrlError> for FeedUrlError {
    fn from(error: DavUrlError) -> Self {
        match error {
            DavUrlError::Empty => Self::Empty,
            DavUrlError::TooLong => Self::TooLong,
            DavUrlError::NotHttps => Self::NotHttps,
            DavUrlError::UserInfo => Self::UserInfo,
            DavUrlError::InvalidHost => Self::InvalidHost,
            DavUrlError::InvalidPort => Self::InvalidPort,
            DavUrlError::QueryOrFragment => Self::InvalidQuery,
            DavUrlError::InvalidPath => Self::InvalidPath,
        }
    }
}

/// Adresse HTTPS d'un flux iCalendar : `webcal://` et `webcals://`
/// traduits en `https://` (sans schéma, HTTPS est supposé), hôte validé
/// ([`Host`]), port, chemin absolu en ASCII sans `.` ni `..`, requête
/// gardée (souvent un jeton), fragment retiré (jamais envoyé), sans
/// identifiants.
///
/// Le chemin et la requête sont gardés comme un secret ([`Secret`] :
/// effacé à la destruction, masqué dans `Debug`).
#[derive(Clone)]
pub struct FeedUrl {
    origin: FeedOrigin,
    /// Chemin, suivi de `?` et de la requête s'il y en a une.
    target: Secret,
}

impl PartialEq for FeedUrl {
    fn eq(&self, other: &Self) -> bool {
        self.origin == other.origin && self.target.expose() == other.target.expose()
    }
}

impl Eq for FeedUrl {}

impl std::hash::Hash for FeedUrl {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.origin.hash(state);
        self.target.expose().hash(state);
    }
}

/// Origine d'un flux (`https://hôte[:port]`, crochets autour d'une
/// adresse IPv6), sans chemin ni requête : ce qui peut s'afficher, se
/// journaliser ou se stocker en clair.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FeedOrigin {
    host: Host,
    port: Option<u16>,
}

impl FeedOrigin {
    /// Origine écrite par son `Display` (relue d'un stockage) ; `None`
    /// pour toute autre forme.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let url = FeedUrl::parse(raw).ok()?;
        (url.origin.to_string() == raw && url.target.expose() == "/").then_some(url.origin)
    }

    #[must_use]
    pub fn host(&self) -> &Host {
        &self.host
    }

    /// Hôte, et port s'il n'est pas 443 (`exemple.org:8443`, `[::1]`) :
    /// ce que l'interface montre d'un abonnement.
    #[must_use]
    pub fn authority(&self) -> String {
        match self.port {
            Some(port) => format!("{}:{port}", self.host),
            None => self.host.to_string(),
        }
    }
}

impl fmt::Display for FeedOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "https://{}", self.authority())
    }
}

/// Requête d'une adresse, sous une forme envoyable : `%XX` gardés,
/// espace et caractères hors ASCII encodés, caractères de contrôle
/// refusés ; vide : absente.
fn canonical_query(query: &str) -> Result<Option<String>, FeedUrlError> {
    let bytes = query.as_bytes();
    let mut out = String::with_capacity(query.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            let hex = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_hexdigit);
            if !hex(i + 1) || !hex(i + 2) {
                return Err(FeedUrlError::InvalidQuery);
            }
            out.push_str(&query[i..i + 3]);
            i += 3;
            continue;
        }
        if b.is_ascii_graphic() && b != b'#' {
            out.push(char::from(b));
        } else if b == b' ' || !b.is_ascii() {
            out.push_str(&format!("%{b:02X}"));
        } else {
            return Err(FeedUrlError::InvalidQuery);
        }
        i += 1;
    }
    if out.chars().count() > MAX_FEED_URL_CHARS {
        return Err(FeedUrlError::TooLong);
    }
    Ok((!out.is_empty()).then_some(out))
}

/// L'hôte se termine par un nombre (dernier label décimal, ou `0x` suivi
/// de chiffres hexadécimaux) sans être une adresse IPv4 pointée complète
/// et canonique. Un client HTTP qui suit les règles des navigateurs
/// (WHATWG) lit un tel hôte comme une adresse IPv4 : `2130706433`,
/// `127.1` ou `0x7f000001` mènent à 127.0.0.1, sans que la vérification
/// des adresses locales ([`FeedUrl::redirect`]) puisse les reconnaître.
fn ends_in_a_number(host: &Host) -> bool {
    let name = host.as_str();
    if name.contains(':') {
        return false;
    }
    let last = name.rsplit('.').next().unwrap_or(name);
    let decimal = !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit());
    let hexadecimal = last
        .strip_prefix("0x")
        .is_some_and(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()));
    (decimal || hexadecimal) && name.parse::<std::net::Ipv4Addr>().is_err()
}

/// `localhost` ou l'un de ses sous-domaines : la machine elle-même, quel
/// que soit le résolveur.
fn is_loopback_name(host: &Host) -> bool {
    let name = host.as_str();
    name == "localhost" || name.ends_with(".localhost")
}

/// Schéma d'une adresse absolue (`schéma://reste`) et le reste ; `None`
/// si l'adresse n'en a pas (un `://` plus loin, dans un chemin ou une
/// requête, n'est pas un schéma).
fn split_scheme(raw: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = raw.split_once("://")?;
    let valid = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some((scheme, rest))
}

impl FeedUrl {
    /// Adresse saisie ou collée par l'utilisateur.
    pub fn parse(raw: &str) -> Result<Self, FeedUrlError> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err(FeedUrlError::Empty);
        }
        if raw.chars().count() > MAX_FEED_URL_CHARS {
            return Err(FeedUrlError::TooLong);
        }
        let rest = match split_scheme(raw) {
            Some((scheme, rest)) => {
                let known = ["https", "webcal", "webcals"]
                    .iter()
                    .any(|s| scheme.eq_ignore_ascii_case(s));
                if !known {
                    return Err(FeedUrlError::NotHttps);
                }
                rest
            }
            None => raw,
        };
        let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
        let (rest, query) = match rest.split_once('?') {
            Some((before, query)) => (before, canonical_query(query)?),
            None => (rest, None),
        };
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        if authority.is_empty() {
            return Err(FeedUrlError::InvalidHost);
        }
        let (host, port) = split_authority(authority)?;
        if ends_in_a_number(&host) {
            return Err(FeedUrlError::InvalidHost);
        }
        let mut target = canonical_path(path, true)?;
        if let Some(query) = query {
            target.push('?');
            target.push_str(&query);
        }
        Ok(Self {
            origin: FeedOrigin { host, port },
            target: Secret::new(target),
        })
    }

    #[must_use]
    pub fn host(&self) -> &Host {
        &self.origin.host
    }

    /// Port (443 par défaut).
    #[must_use]
    pub fn port(&self) -> u16 {
        self.origin.port.unwrap_or(443)
    }

    /// Origine, sans chemin ni requête : ce qui peut s'afficher, se
    /// journaliser ou se stocker en clair.
    #[must_use]
    pub fn origin(&self) -> &FeedOrigin {
        &self.origin
    }

    /// Adresse complète, jeton compris : pour la requête HTTPS et le
    /// trousseau seulement, jamais pour un journal, une erreur ou la base.
    #[must_use]
    pub fn expose(&self) -> Secret {
        Secret::new(format!("{}{}", self.origin, self.target.expose()))
    }

    /// Même hôte et même port que `other`.
    #[must_use]
    pub fn same_origin(&self, other: &Self) -> bool {
        self.origin == other.origin
    }

    /// L'hôte est une adresse IP littérale hors d'Internet (boucle locale,
    /// réseau privé, lien local…, [`is_public_address`]).
    fn is_local_address(&self) -> bool {
        self.origin
            .host
            .as_str()
            .parse::<IpAddr>()
            .is_ok_and(|ip| !is_public_address(ip))
    }

    /// Cible d'une redirection reçue de cette adresse (`location` :
    /// adresse HTTPS complète, chemin absolu ou relatif), après `followed`
    /// redirections : en HTTPS seulement, dans la limite de
    /// [`MAX_FEED_REDIRECTS`] ; sinon `None`. Le flux est public (aucun
    /// identifiant n'est envoyé) : une autre origine est permise, sauf,
    /// quand cette adresse-ci n'est pas elle-même locale (un serveur
    /// public ne fait pas sonder le réseau de l'utilisateur) :
    /// - une adresse IP littérale du réseau local (toute écriture qu'un
    ///   client HTTP lirait comme une adresse IPv4 est déjà refusée par
    ///   [`FeedUrl::parse`]) ;
    /// - `localhost` et ses sous-domaines, sauf depuis une adresse IP
    ///   locale ou `localhost` même.
    ///
    /// Un nom ordinaire peut encore désigner une adresse locale : le
    /// client des flux le vérifie à la résolution.
    #[must_use]
    pub fn redirect(&self, location: &str, followed: usize) -> Option<Self> {
        let target = self.redirect_target(location, followed)?;
        let from_local_ip = self.is_local_address();
        if target.is_local_address() && !from_local_ip {
            return None;
        }
        if is_loopback_name(target.host()) && !from_local_ip && !is_loopback_name(self.host()) {
            return None;
        }
        Some(target)
    }

    /// Les redirections de ce flux, servi par le pair `peer` (adresse de
    /// la première réponse, `None` si inconnue), ne doivent mener qu'à des
    /// adresses publiques, vérifiées à la résolution des noms : vrai sauf
    /// pour un flux local (adresse IP locale, `localhost`) ou servi depuis
    /// le réseau local (nom d'intranet, mandataire local), qui garde ses
    /// redirections libres. Faux aussi derrière un mandataire (`proxied`) :
    /// `peer` est alors l'adresse du mandataire, et les adresses publiques
    /// ne se vérifient qu'en se connectant en direct, ce qui ferait sortir
    /// les redirections hors du mandataire (adresse réelle dévoilée).
    #[must_use]
    pub fn redirects_stay_public(&self, peer: Option<IpAddr>, proxied: bool) -> bool {
        !proxied
            && !self.is_local_address()
            && !is_loopback_name(self.host())
            && peer.is_none_or(is_public_address)
    }

    fn redirect_target(&self, location: &str, followed: usize) -> Option<Self> {
        if followed >= MAX_FEED_REDIRECTS {
            return None;
        }
        let location = location.trim();
        if location.is_empty() {
            return None;
        }
        let target = if let Some((scheme, _)) = split_scheme(location) {
            if !scheme.eq_ignore_ascii_case("https") {
                return None;
            }
            location.to_owned()
        } else if let Some(rest) = location.strip_prefix("//") {
            format!("https://{rest}")
        } else if location.starts_with('/') {
            format!("{}{location}", self.origin())
        } else {
            let target = self.target.expose();
            let path = target.split_once('?').map_or(target, |(path, _)| path);
            let dir = &path[..=path.rfind('/')?];
            format!("{}{dir}{location}", self.origin())
        };
        Self::parse(&target).ok()
    }
}

impl fmt::Debug for FeedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FeedUrl({}/…)", self.origin())
    }
}

/// Validateurs du dernier flux reçu (`ETag`, `Last-Modified`), renvoyés
/// au rafraîchissement suivant (`If-None-Match`, `If-Modified-Since`) :
/// un flux inchangé n'est pas retéléchargé. Une valeur vide, trop longue
/// ou hors ASCII visible est écartée.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedValidators {
    etag: Option<String>,
    last_modified: Option<String>,
}

fn validator(raw: Option<&str>, space: bool) -> Option<String> {
    let raw = raw?.trim();
    let valid = !raw.is_empty()
        && raw.chars().count() <= MAX_FEED_VALIDATOR_CHARS
        && raw
            .bytes()
            .all(|b| b.is_ascii_graphic() || (space && b == b' '));
    valid.then(|| raw.to_owned())
}

impl FeedValidators {
    #[must_use]
    pub fn new(etag: Option<&str>, last_modified: Option<&str>) -> Self {
        Self {
            etag: validator(etag, false),
            last_modified: validator(last_modified, true),
        }
    }

    /// Validateurs à envoyer à `to`, cible d'une redirection reçue de
    /// `from` : les mêmes dans la même origine, aucun dans une autre
    /// (ils ne valent que pour le serveur qui les a donnés).
    #[must_use]
    pub fn toward(&self, from: &FeedUrl, to: &FeedUrl) -> Self {
        if from.same_origin(to) {
            self.clone()
        } else {
            Self::default()
        }
    }

    #[must_use]
    pub fn etag(&self) -> Option<&str> {
        self.etag.as_deref()
    }

    #[must_use]
    pub fn last_modified(&self) -> Option<&str> {
        self.last_modified.as_deref()
    }
}

/// Cause du dernier échec d'un rafraîchissement, gardée pour l'affichage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedFailure {
    /// Serveur injoignable (réseau, nom inconnu, connexion coupée).
    Unreachable,
    Timeout,
    /// Certificat du serveur refusé.
    Certificate,
    /// Le flux n'existe pas (ou plus) à cette adresse.
    NotFound,
    /// Le serveur refuse l'accès (lien expiré, jeton révoqué).
    Unauthorized,
    /// Réponse d'erreur du serveur.
    Server,
    /// Flux de plus de [`MAX_FEED_BYTES`] octets.
    TooLarge,
    /// Redirection refusée (hors HTTPS, ou trop de redirections).
    Redirect,
    /// Le contenu n'est pas un agenda iCalendar.
    NotICalendar,
    /// Trop d'événements dans le flux.
    TooManyEvents,
    /// Le lien de l'abonnement n'est plus lisible dans le trousseau
    /// (trousseau verrouillé, effacé ou remplacé).
    LinkUnavailable,
}

impl FeedFailure {
    const ALL: [Self; 11] = [
        Self::Unreachable,
        Self::Timeout,
        Self::Certificate,
        Self::NotFound,
        Self::Unauthorized,
        Self::Server,
        Self::TooLarge,
        Self::Redirect,
        Self::NotICalendar,
        Self::TooManyEvents,
        Self::LinkUnavailable,
    ];

    /// Code stable de la cause (stockage, IPC).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Unreachable => "unreachable",
            Self::Timeout => "timeout",
            Self::Certificate => "certificate",
            Self::NotFound => "not_found",
            Self::Unauthorized => "unauthorized",
            Self::Server => "server",
            Self::TooLarge => "too_large",
            Self::Redirect => "redirect",
            Self::NotICalendar => "not_icalendar",
            Self::TooManyEvents => "too_many_events",
            Self::LinkUnavailable => "link_unavailable",
        }
    }

    /// Cause d'après son code ; `None` s'il est inconnu.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|failure| failure.code() == code)
    }
}

/// Flux reçu mais illisible : la cause gardée.
impl From<CalendarCodecError> for FeedFailure {
    fn from(error: CalendarCodecError) -> Self {
        match error {
            CalendarCodecError::TooLarge => Self::TooLarge,
            CalendarCodecError::TooManyEvents => Self::TooManyEvents,
            CalendarCodecError::NotICalendar => Self::NotICalendar,
        }
    }
}

/// Identifiant du lien d'un abonnement au trousseau
/// ([`crate::ports::SecretKey::for_calendar_feed`]) : propre à chaque
/// abonnement et **jamais repris**, même après sa suppression (au
/// contraire de l'identifiant d'un agenda). Un abonnement ne peut donc
/// jamais lire le lien d'un abonnement supprimé, ni voir le sien effacé à
/// la place de celui-ci.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FeedLinkId(i64);

impl FeedLinkId {
    /// Identifiant strictement positif ; `None` sinon.
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub fn get(self) -> i64 {
        self.0
    }
}

/// Abonnement enregistré : l'agenda qu'il remplit, son lien au trousseau,
/// l'origine du flux, les validateurs du dernier flux reçu, le dernier
/// essai, le dernier succès et la cause du dernier échec (effacée par un
/// succès). L'adresse complète du flux n'en fait pas partie : elle est
/// rangée dans le trousseau, sous la clé de son lien
/// ([`crate::ports::SecretKey::for_calendar_feed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    pub calendar: CalendarId,
    pub link: FeedLinkId,
    pub origin: FeedOrigin,
    pub validators: FeedValidators,
    pub last_attempt: Option<Instant>,
    pub last_success: Option<Instant>,
    pub failure: Option<FeedFailure>,
}

impl Subscription {
    /// Abonnement jamais rafraîchi.
    #[must_use]
    pub fn new(calendar: CalendarId, link: FeedLinkId, origin: FeedOrigin) -> Self {
        Self {
            calendar,
            link,
            origin,
            validators: FeedValidators::default(),
            last_attempt: None,
            last_success: None,
            failure: None,
        }
    }

    /// Échéance du prochain rafraîchissement : [`REFRESH_INTERVAL_SECONDS`]
    /// après le dernier essai réussi, [`RETRY_INTERVAL_SECONDS`] après un
    /// échec ; `None` s'il n'a jamais été essayé (tout de suite).
    #[must_use]
    pub fn next_refresh(&self) -> Option<Instant> {
        let last = self.last_attempt?;
        let delay = if self.failure.is_some() {
            RETRY_INTERVAL_SECONDS
        } else {
            REFRESH_INTERVAL_SECONDS
        };
        Some(Instant::saturating_from_unix_seconds(
            last.unix_seconds().saturating_add(delay),
        ))
    }

    /// Le rafraîchissement est dû à l'instant `now` ; aussi quand
    /// l'horloge a reculé avant le dernier essai (elle a été changée).
    #[must_use]
    pub fn refresh_due(&self, now: Instant) -> bool {
        match (self.next_refresh(), self.last_attempt) {
            (Some(at), Some(last)) => now >= at || now < last,
            _ => true,
        }
    }
}

/// L'agenda `calendar` est abonné (parmi `subscriptions`) : ses
/// événements ne se créent, ne se modifient et ne se suppriment pas ici.
#[must_use]
pub fn is_read_only(calendar: CalendarId, subscriptions: &[Subscription]) -> bool {
    subscriptions.iter().any(|s| s.calendar == calendar)
}

/// Prochain réveil du rafraîchissement d'abonnements à l'instant `now` :
/// la plus proche échéance ([`Subscription::next_refresh`]), au plus tôt
/// `now` ; `None` sans abonnement.
#[must_use]
pub fn next_refresh_at(subscriptions: &[Subscription], now: Instant) -> Option<Instant> {
    subscriptions
        .iter()
        .map(|subscription| {
            if subscription.refresh_due(now) {
                now
            } else {
                subscription.next_refresh().unwrap_or(now)
            }
        })
        .min()
}

/// Abonnement refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SubscriptionError {
    /// Un agenda est déjà abonné à cette adresse (même adresse une fois
    /// mise en forme par [`FeedUrl::parse`] : `webcal://` et `https://`
    /// se valent). Vérifié par le stockage, qui ne garde de l'adresse
    /// qu'une empreinte ([`crate::ports::CalendarSubscriptionStore`]).
    #[error("déjà abonné à ce lien")]
    AlreadySubscribed,
}

/// Nom d'un nouvel agenda abonné : celui saisi, ou, sans saisie, le nom
/// d'hôte du flux (raccourci à [`MAX_CALENDAR_NAME_CHARS`] caractères).
///
/// # Errors
/// Le nom saisi est refusé ([`CalendarName::new`]).
pub fn subscription_name(raw: &str, url: &FeedUrl) -> Result<CalendarName, CalendarError> {
    if raw.trim().is_empty() {
        let host: String = url
            .host()
            .as_str()
            .chars()
            .take(MAX_CALENDAR_NAME_CHARS)
            .collect();
        return CalendarName::new(&host);
    }
    CalendarName::new(raw)
}

/// Objets gardés d'un flux lu : un seul par `UID` (le premier), le flux
/// remplaçant tout le contenu de l'agenda ; sans leurs rappels
/// (`VALARM`) : ceux de l'éditeur du flux ne déclenchent jamais de
/// notification ici.
#[must_use]
pub fn feed_objects(decoded: DecodedCalendar) -> Vec<CalendarObject> {
    let mut seen = HashSet::new();
    decoded
        .objects
        .into_iter()
        .filter(|object| seen.insert(object.uid().to_owned()))
        .map(|object| object.without_reminders())
        .collect()
}

#[cfg(test)]
mod tests;
