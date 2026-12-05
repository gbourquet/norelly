//! Agenda en ligne d'un compte mail, synchronisé par CalDAV (ADR-019).
//!
//! Un compte mail relie **un** service d'agenda en ligne, qui peut offrir
//! plusieurs agendas ; chacun est relié à un agenda local du compte (celui
//! par défaut du serveur à l'agenda principal). Ce module porte les
//! règles, sans E/S :
//!
//! - [`RemoteCalendarSettings`] : réglages validés (service, adresse,
//!   identifiant ; jamais le secret) ;
//! - [`Provider`] et [`SecretOrigin`] : table des fournisseurs connus et
//!   hôtes autorisés à recevoir le secret ; toute adresse citée par un
//!   serveur est revalidée ([`SecretOrigin::cite`]) ;
//! - [`discovery_candidates`] : adresses essayées pour trouver les
//!   agendas (fournisseur connu, enregistrement SRV, serveur saisi) ;
//!   [`requires_host_confirmation`] : hôte à faire confirmer par
//!   l'utilisateur avant de lui envoyer le secret ;
//!   [`discovery_expired`] : échéance d'une découverte en attente ;
//! - [`proposed_calendars`], [`chosen_calendars`], [`plan_links`] :
//!   agendas proposés, choix de l'utilisateur, agendas locaux reliés ;
//! - [`plan_sync`] et [`guard_actions`] : à partir de l'état local, de
//!   l'état du serveur et de l'état à la dernière synchronisation, la
//!   liste des écritures ; la dernière modification gagne
//!   ([`newest_side`], horloge en paramètre) ; rapprochement par `UID` ;
//! - [`next_sync_at`] : échéance de la prochaine synchronisation.
//!
//! Le texte iCalendar d'un objet du serveur est décodé par le port
//! [`crate::ports::CalendarCodec`] dans le cas d'usage ; ce module n'en
//! lit que les dates `LAST-MODIFIED` ([`last_modified`]).

use std::collections::{HashMap, HashSet};

use super::agenda::{
    Calendar, CalendarId, CalendarName, CalendarOwner, MAX_CALENDAR_NAME_CHARS,
    PRIMARY_CALENDAR_COLORS, StoredCalendar,
};
use super::codec::DecodedCalendar;
use super::import::same_content;
use super::itip::without_local_marks;
use super::object::CalendarObject;
use crate::account::AccountId;
use crate::address::EmailAddress;
use crate::carddav::parse_rev;
pub use crate::carddav::{
    DavCredentials, DavUrl, DavUrlError, DavUsername, ETag, Href, MAX_DAV_REDIRECTS,
    MAX_DISCOVERY_RESPONSE_BYTES, MAX_LISTING_BYTES, MAX_UNCHECKED_LOCAL_DELETIONS, MAX_XML_DEPTH,
    Side, SyncFailure, newest_side, redirect_target,
};
use crate::discovery::SrvRecord;
use crate::endpoint::Host;
use crate::labels::LabelColor;

pub mod scheduling;

#[cfg(test)]
mod tests;

pub mod sharing;

pub mod tasks;

/// Objets d'agenda au plus par agenda distant.
pub const MAX_REMOTE_OBJECTS: usize = 25_000;
/// Agendas au plus par compte.
pub const MAX_REMOTE_CALENDARS: usize = 100;
/// Taille maximale d'un objet du serveur, en octets.
pub const MAX_OBJECT_BYTES: usize = 1024 * 1024;
/// Objets demandés au plus par lecture groupée (`calendar-multiget`).
pub const MAX_MULTIGET_HREFS: usize = 20;
/// Taille maximale d'une réponse de lecture groupée, en octets.
pub const MAX_MULTIGET_BYTES: usize = MAX_MULTIGET_HREFS * MAX_OBJECT_BYTES + 1024 * 1024;
/// Objets téléchargés au plus par passage, en octets : la suite attend le
/// passage suivant.
pub const MAX_SYNC_FETCH_BYTES: usize = 64 * 1024 * 1024;
/// Lectures d'objets du serveur trop longues (contenu hostile) tolérées
/// par synchronisation d'un compte : au-delà, les objets restants ne sont
/// plus lus pendant ce passage et sont repris au suivant (une lecture
/// trop longue ne peut pas être interrompue, seulement abandonnée).
pub const MAX_READ_TIMEOUTS_PER_SYNC: usize = 3;
/// Délai de connexion, en secondes.
pub const CONNECT_TIMEOUT_SECONDS: u64 = 10;
/// Délai d'une requête, en secondes.
pub const REQUEST_TIMEOUT_SECONDS: u64 = 120;
/// Intervalle entre deux synchronisations automatiques, en secondes.
pub const SYNC_INTERVAL_SECONDS: i64 = 15 * 60;
/// Attente après une modification locale avant de synchroniser, en
/// secondes : les modifications rapprochées partent ensemble.
pub const LOCAL_CHANGE_DELAY_SECONDS: i64 = 5;
/// Longueur maximale d'un jeton de synchronisation (`sync-token`).
pub const MAX_SYNC_TOKEN_CHARS: usize = 1024;
/// Longueur maximale d'une étiquette de collection (`getctag`).
pub const MAX_CTAG_CHARS: usize = 256;
/// Longueur maximale du nom d'une ressource créée ici (sans `.ics`).
pub const MAX_RESOURCE_NAME_CHARS: usize = 100;

// ---------------------------------------------------------------------------
// Service et réglages
// ---------------------------------------------------------------------------

/// Façon de se relier à l'agenda en ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteService {
    /// CalDAV, HTTP Basic sur HTTPS, mot de passe d'application.
    CalDav,
}

impl RemoteService {
    const ALL: [Self; 1] = [Self::CalDav];

    /// Code enregistré.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CalDav => "caldav",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }
}

/// Réglages de l'agenda en ligne d'un compte : service, adresse du
/// serveur (celle où la découverte a trouvé le compte), identifiant. Le
/// secret est au trousseau, jamais ici.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteCalendarSettings {
    service: RemoteService,
    server: DavUrl,
    username: DavUsername,
}

impl RemoteCalendarSettings {
    #[must_use]
    pub const fn new(service: RemoteService, server: DavUrl, username: DavUsername) -> Self {
        Self {
            service,
            server,
            username,
        }
    }

    #[must_use]
    pub const fn service(&self) -> RemoteService {
        self.service
    }

    #[must_use]
    pub const fn server(&self) -> &DavUrl {
        &self.server
    }

    #[must_use]
    pub const fn username(&self) -> &DavUsername {
        &self.username
    }

    /// Hôtes autorisés à recevoir le secret de ce compte.
    #[must_use]
    pub fn origin(&self) -> SecretOrigin {
        SecretOrigin::of(&self.server)
    }
}

// ---------------------------------------------------------------------------
// Fournisseurs et hôtes autorisés
// ---------------------------------------------------------------------------

/// Hôte autorisé d'un fournisseur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostPattern {
    /// Cet hôte exactement.
    Exact(&'static str),
    /// `<prefix><chiffres><suffix>` (`p12-caldav.icloud.com`).
    Numbered {
        prefix: &'static str,
        suffix: &'static str,
    },
}

impl HostPattern {
    fn matches(self, host: &str) -> bool {
        match self {
            Self::Exact(name) => host == name,
            Self::Numbered { prefix, suffix } => host
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(suffix))
                .is_some_and(|digits| {
                    (1..=4).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
                }),
        }
    }
}

/// Fournisseur connu : domaines de ses adresses mail, adresse de son
/// serveur d'agenda, hôtes autorisés à recevoir le secret (port 443).
#[derive(Debug, PartialEq, Eq)]
pub struct Provider {
    domains: &'static [&'static str],
    server: &'static str,
    hosts: &'static [HostPattern],
}

/// Table des fournisseurs connus, essayée avant l'enregistrement SRV et
/// l'adresse bien connue du domaine.
const PROVIDERS: [Provider; 7] = [
    Provider {
        domains: &["fastmail.com", "fastmail.fm"],
        server: "https://caldav.fastmail.com/",
        hosts: &[HostPattern::Exact("caldav.fastmail.com")],
    },
    // iCloud renvoie les agendas sur `pNN-caldav.icloud.com` (ADR-019).
    Provider {
        domains: &["icloud.com", "me.com", "mac.com"],
        server: "https://caldav.icloud.com/",
        hosts: &[
            HostPattern::Exact("caldav.icloud.com"),
            HostPattern::Numbered {
                prefix: "p",
                suffix: "-caldav.icloud.com",
            },
        ],
    },
    Provider {
        domains: &["yahoo.com", "yahoo.fr", "ymail.com"],
        server: "https://caldav.calendar.yahoo.com/",
        hosts: &[HostPattern::Exact("caldav.calendar.yahoo.com")],
    },
    Provider {
        domains: &["gmx.net", "gmx.de", "gmx.com", "gmx.fr"],
        server: "https://caldav.gmx.net/",
        hosts: &[HostPattern::Exact("caldav.gmx.net")],
    },
    Provider {
        domains: &["web.de"],
        server: "https://caldav.web.de/",
        hosts: &[HostPattern::Exact("caldav.web.de")],
    },
    Provider {
        domains: &["mailbox.org"],
        server: "https://dav.mailbox.org/",
        hosts: &[HostPattern::Exact("dav.mailbox.org")],
    },
    Provider {
        domains: &["posteo.de", "posteo.net"],
        server: "https://posteo.de:8443/",
        hosts: &[],
    },
];

impl Provider {
    /// Fournisseur des adresses mail du domaine `domain`.
    #[must_use]
    pub fn for_domain(domain: &Host) -> Option<&'static Self> {
        PROVIDERS
            .iter()
            .find(|p| p.domains.contains(&domain.as_str()))
    }

    /// Fournisseur dont `url` est l'un des hôtes autorisés (ou le
    /// serveur).
    fn for_url(url: &DavUrl) -> Option<&'static Self> {
        PROVIDERS.iter().find(|p| p.knows(url))
    }

    /// `url` est sur le serveur du fournisseur ou l'un de ses hôtes
    /// autorisés.
    fn knows(&self, url: &DavUrl) -> bool {
        self.server().is_some_and(|s| s.same_origin(url)) || self.allows(url)
    }

    /// Adresse du serveur d'agenda.
    #[must_use]
    pub fn server(&self) -> Option<DavUrl> {
        DavUrl::parse(self.server).ok()
    }

    /// `url` est sur l'un des hôtes autorisés du fournisseur, en 443.
    fn allows(&self, url: &DavUrl) -> bool {
        url.port() == 443 && self.hosts.iter().any(|h| h.matches(url.host().as_str()))
    }
}

/// Hôtes autorisés à recevoir le secret d'un compte : l'origine de
/// l'adresse découverte, et les hôtes que la table des fournisseurs
/// déclare pour elle. Aucune autre exception, jamais une règle générale
/// de « même domaine ».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretOrigin {
    origin: DavUrl,
    provider: Option<&'static Provider>,
}

impl SecretOrigin {
    /// Hôtes autorisés pour un compte trouvé à l'adresse `server`.
    #[must_use]
    pub fn of(server: &DavUrl) -> Self {
        Self {
            origin: server.clone(),
            provider: Provider::for_url(server),
        }
    }

    /// `url` peut recevoir le secret.
    #[must_use]
    pub fn allows(&self, url: &DavUrl) -> bool {
        url.same_origin(&self.origin) || self.provider.is_some_and(|p| p.allows(url))
    }

    /// Adresse `href` citée par le serveur dans une réponse à `base` :
    /// relative, sur l'origine de `base` ; complète, seulement sur un hôte
    /// autorisé ([`Self::allows`]). `None` sinon.
    #[must_use]
    pub fn cite(&self, base: &DavUrl, href: &str) -> Option<DavUrl> {
        if !self.allows(base) {
            return None;
        }
        base.join_with(href, |url| self.allows(url))
    }
}

// ---------------------------------------------------------------------------
// Découverte
// ---------------------------------------------------------------------------

/// Proposition du formulaire « Relier l'agenda en ligne » : adresse du
/// serveur déduite du compte (serveur du fournisseur connu, sinon le
/// domaine de l'adresse), identifiant (l'adresse mail).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkProposal {
    pub server: String,
    pub username: String,
}

#[must_use]
pub fn link_proposal(address: &EmailAddress) -> LinkProposal {
    let server = Provider::for_domain(address.domain())
        .and_then(Provider::server)
        .map_or_else(|| address.domain().to_string(), |url| url.to_string());
    LinkProposal {
        server,
        username: address.to_string(),
    }
}

/// Serveur annoncé par l'enregistrement SRV `_caldavs._tcp` : la cible de
/// plus haute priorité (puis de plus fort poids), en HTTPS. Les cibles
/// « . » et les ports nuls sont ignorés.
#[must_use]
pub fn srv_server(records: &[SrvRecord]) -> Option<DavUrl> {
    let mut sorted: Vec<&SrvRecord> = records.iter().collect();
    sorted.sort_by_key(|r| (r.priority, std::cmp::Reverse(r.weight)));
    sorted.into_iter().find_map(|r| {
        let target = r.target.as_ref()?;
        if r.port == 0 || target.is_ip_literal() {
            return None;
        }
        DavUrl::parse(&format!("https://{target}:{}/", r.port)).ok()
    })
}

/// L'enregistrement SRV `_caldavs._tcp` de l'hôte de `server` est à
/// chercher : seulement depuis une racine qui n'est pas le serveur (ou un
/// hôte autorisé) d'un fournisseur connu. Le serveur proposé pour un
/// fournisseur connu n'est jamais détourné par un DNS non authentifié.
#[must_use]
pub fn srv_lookup_wanted(server: &DavUrl) -> bool {
    server.path() == "/" && Provider::for_url(server).is_none()
}

/// Adresse bien connue d'un serveur (RFC 6764).
fn well_known(server: &DavUrl) -> Option<DavUrl> {
    server.join("/.well-known/caldav")
}

/// Provenance d'une adresse essayée pour trouver les agendas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateSource {
    /// Table des fournisseurs connus.
    Provider,
    /// Enregistrement SRV `_caldavs._tcp` (DNS non authentifié).
    Srv,
    /// Adresse saisie (ou proposée) dans le formulaire.
    Server,
}

/// Adresse essayée pour trouver les agendas, et sa provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryCandidate {
    pub url: DavUrl,
    pub source: CandidateSource,
}

/// Adresses à essayer, dans l'ordre, pour trouver les agendas depuis
/// l'adresse `server` saisie (ou proposée) : une adresse avec un chemin
/// est essayée seule ; depuis une racine, le serveur du fournisseur connu
/// du domaine (adresse bien connue, puis racine), puis le serveur de
/// l'enregistrement SRV `srv` (adresse bien connue, puis racine), enfin
/// l'adresse bien connue du serveur saisi et sa racine. La cible SRV,
/// venue d'un DNS non authentifié, ne reçoit le secret sans question que
/// dans les cas de [`requires_host_confirmation`]. Sans doublon.
#[must_use]
pub fn discovery_candidates(server: &DavUrl, srv: Option<&DavUrl>) -> Vec<DiscoveryCandidate> {
    if server.path() != "/" {
        return vec![DiscoveryCandidate {
            url: server.clone(),
            source: CandidateSource::Server,
        }];
    }
    let mut out: Vec<DiscoveryCandidate> = Vec::new();
    let mut push = |url: Option<DavUrl>, source: CandidateSource| {
        if let Some(url) = url
            && !out.iter().any(|c| c.url == url)
        {
            out.push(DiscoveryCandidate { url, source });
        }
    };
    if let Some(provider) = Provider::for_domain(server.host()).and_then(Provider::server) {
        push(well_known(&provider), CandidateSource::Provider);
        push(Some(provider), CandidateSource::Provider);
    }
    if let Some(srv) = srv {
        push(well_known(srv), CandidateSource::Srv);
        push(Some(srv.clone()), CandidateSource::Srv);
    }
    push(well_known(server), CandidateSource::Server);
    push(Some(server.clone()), CandidateSource::Server);
    out
}

/// L'hôte de `candidate` doit être confirmé par l'utilisateur avant de
/// recevoir le secret, pour un compte dont l'adresse mail est dans le
/// domaine `mail_domain`, la découverte partant du serveur saisi (ou
/// proposé) `server` :
///
/// - une cible SRV qui n'est ni de la même origine (hôte et port) que
///   `server` ni un hôte du fournisseur connu de ce domaine : toujours, l'enregistrement SRV venant d'un DNS
///   non authentifié (même dans le domaine, qui peut héberger les
///   sous-domaines de ses utilisateurs) ;
/// - avec le mot de passe du courrier (`reuses_mail_password`) : partout,
///   sauf sur le serveur et les hôtes autorisés du fournisseur connu de ce
///   domaine (le mot de passe du courrier ne part pas sans question vers
///   l'hébergeur web du domaine).
#[must_use]
pub fn requires_host_confirmation(
    candidate: &DiscoveryCandidate,
    server: &DavUrl,
    mail_domain: &Host,
    reuses_mail_password: bool,
) -> bool {
    let url = &candidate.url;
    let provider_knows =
        Provider::for_domain(mail_domain).is_some_and(|provider| provider.knows(url));
    if candidate.source == CandidateSource::Srv && !url.same_origin(server) && !provider_knows {
        return true;
    }
    reuses_mail_password && !provider_knows
}

/// Hôte montré à l'utilisateur pour confirmer l'envoi du secret : le nom
/// d'hôte, suivi du port s'il n'est pas 443.
#[must_use]
pub fn confirmation_host(url: &DavUrl) -> String {
    match url.port() {
        443 => url.host().to_string(),
        port => format!("{}:{port}", url.host()),
    }
}

/// Durée de vie d'une découverte en attente (agendas trouvés ou hôte à
/// confirmer), en secondes : au-delà, elle est oubliée, mot de passe
/// compris, et la recherche est à refaire.
pub const DISCOVERY_TTL_SECONDS: i64 = 10 * 60;

/// Une découverte faite à `started` (secondes Unix) n'est plus valable à
/// `now`.
#[must_use]
pub const fn discovery_expired(started: i64, now: i64) -> bool {
    // Horloge revenue en arrière : l'âge de la découverte n'est plus sûr.
    now < started || now.saturating_sub(started) >= DISCOVERY_TTL_SECONDS
}

/// Agenda proposé par le serveur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteCalendar {
    /// Adresse (collection).
    pub url: DavUrl,
    /// Nom affiché, nettoyé ([`clean_calendar_name`]) ; vide s'il n'en a
    /// pas.
    pub name: String,
    /// Couleur Apple (`calendar-color`), si lisible.
    pub color: Option<LabelColor>,
    /// Accepte les événements (`supported-calendar-component-set`,
    /// [`accepts_events`]).
    pub events: bool,
    /// Accepte les tâches (`supported-calendar-component-set` qui cite
    /// `VTODO`, [`tasks::accepts_tasks`]) : proposé comme liste de tâches.
    pub tasks: bool,
    /// Droit d'écriture (`write-content` ou `write`).
    pub writable: bool,
    /// Le serveur annonce `sync-collection` (RFC 6578).
    pub supports_sync: bool,
}

/// Service découvert : adresse du compte (principal), agendas, agenda par
/// défaut (`schedule-default-calendar-URL`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalDavService {
    pub principal: DavUrl,
    pub calendars: Vec<RemoteCalendar>,
    pub default_calendar: Option<DavUrl>,
}

/// Un agenda accepte les événements : ensemble des composants absent
/// (tous acceptés) ou qui contient `VEVENT`.
#[must_use]
pub fn accepts_events(components: Option<&[String]>) -> bool {
    components.is_none_or(|set| set.iter().any(|c| c.trim().eq_ignore_ascii_case("VEVENT")))
}

/// Couleur Apple (`#RRGGBB` ou `#RRGGBBAA`, transparence ignorée).
#[must_use]
pub fn parse_calendar_color(raw: &str) -> Option<LabelColor> {
    let raw = raw.trim();
    match raw.len() {
        7 => LabelColor::parse(raw),
        9 => LabelColor::parse(raw.get(..7)?).filter(|_| {
            raw.get(7..)
                .is_some_and(|alpha| alpha.bytes().all(|b| b.is_ascii_hexdigit()))
        }),
        _ => None,
    }
}

/// Nom affiché d'un agenda du serveur : caractères de contrôle et de mise
/// en forme remplacés par des espaces, blancs réduits, borné à
/// [`MAX_CALENDAR_NAME_CHARS`].
#[must_use]
pub fn clean_calendar_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || crate::connection::is_format_char(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_CALENDAR_NAME_CHARS)
        .collect()
}

/// Agenda proposé à l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedCalendar {
    pub remote: RemoteCalendar,
    /// Agenda par défaut du serveur : relié à l'agenda principal.
    pub default: bool,
}

/// Agendas proposés : ceux qui acceptent les événements, sans doublon, au
/// plus [`MAX_REMOTE_CALENDARS`] ; l'agenda par défaut du serveur, sinon
/// le premier, est marqué.
#[must_use]
pub fn proposed_calendars(service: &CalDavService) -> Vec<ProposedCalendar> {
    let mut seen = HashSet::new();
    let calendars: Vec<&RemoteCalendar> = service
        .calendars
        .iter()
        .filter(|c| c.events && seen.insert(c.url.collection()))
        .take(MAX_REMOTE_CALENDARS)
        .collect();
    let default = service
        .default_calendar
        .as_ref()
        .map(DavUrl::collection)
        .filter(|d| calendars.iter().any(|c| &c.url.collection() == d))
        .or_else(|| calendars.first().map(|c| c.url.collection()));
    calendars
        .into_iter()
        .map(|remote| ProposedCalendar {
            default: Some(remote.url.collection()) == default,
            remote: remote.clone(),
        })
        .collect()
}

/// Choix refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkChoiceError {
    #[error("aucun agenda choisi")]
    NothingChosen,
    /// Adresse qui n'est pas celle d'un agenda proposé.
    #[error("agenda non proposé")]
    NotProposed,
}

/// Agendas choisis par l'utilisateur, désignés par leur adresse
/// (`chosen`), parmi ceux de la dernière découverte (`proposed`) : une
/// adresse qui n'en est pas une est refusée, jamais suivie. Dans l'ordre
/// de la proposition, sans doublon. Si l'agenda par défaut n'est pas
/// choisi, le premier choisi prend sa place (relié à l'agenda principal).
pub fn chosen_calendars(
    proposed: &[ProposedCalendar],
    chosen: &[String],
) -> Result<Vec<ProposedCalendar>, LinkChoiceError> {
    let mut wanted = HashSet::new();
    for raw in chosen {
        let found = proposed
            .iter()
            .position(|p| p.remote.url.to_string() == *raw)
            .ok_or(LinkChoiceError::NotProposed)?;
        wanted.insert(found);
    }
    let mut out: Vec<ProposedCalendar> = proposed
        .iter()
        .enumerate()
        .filter(|(i, _)| wanted.contains(i))
        .map(|(_, p)| p.clone())
        .collect();
    if out.is_empty() {
        return Err(LinkChoiceError::NothingChosen);
    }
    if !out.iter().any(|p| p.default)
        && let Some(first) = out.first_mut()
    {
        first.default = true;
    }
    Ok(out)
}

/// Agenda local relié à un agenda du serveur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// L'agenda principal du compte.
    Primary,
    /// Un nouvel agenda du compte (nom et couleur du serveur).
    New(Calendar),
}

/// Agenda du serveur et l'agenda local qui le reflète.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedLink {
    pub remote: RemoteCalendar,
    pub target: LinkTarget,
}

/// Agendas locaux à relier aux agendas `chosen` du compte `account` :
/// l'agenda par défaut à l'agenda principal, chacun des autres à un
/// nouvel agenda du compte, nommé comme sur le serveur (`fallback` s'il
/// n'a pas de nom ; suivi d'un numéro si le nom est déjà pris parmi
/// `existing`), de sa couleur (sinon de la palette des agendas).
#[must_use]
pub fn plan_links(
    account: AccountId,
    chosen: &[ProposedCalendar],
    existing: &[StoredCalendar],
    fallback: &CalendarName,
) -> Vec<PlannedLink> {
    let owner = CalendarOwner::Account(account);
    let mut taken: HashSet<String> = existing
        .iter()
        .filter(|s| s.calendar.owner == owner)
        .map(|s| s.calendar.name.as_str().to_lowercase())
        .collect();
    let mut rank = 0usize;
    chosen
        .iter()
        .map(|proposed| {
            let target = if proposed.default {
                LinkTarget::Primary
            } else {
                let base =
                    CalendarName::new(&proposed.remote.name).unwrap_or_else(|_| fallback.clone());
                let name = free_name(&base, &mut taken);
                let color = proposed.remote.color.unwrap_or_else(|| {
                    rank += 1;
                    PRIMARY_CALENDAR_COLORS[rank % PRIMARY_CALENDAR_COLORS.len()]
                });
                LinkTarget::New(Calendar {
                    name,
                    color,
                    visible: true,
                    owner,
                })
            };
            PlannedLink {
                remote: proposed.remote.clone(),
                target,
            }
        })
        .collect()
}

/// `base`, ou `base 2`, `base 3`… : le premier nom libre parmi `taken`
/// (casse indifférente), retenu.
fn free_name(base: &CalendarName, taken: &mut HashSet<String>) -> CalendarName {
    let mut candidate = base.clone();
    let mut n = 1usize;
    while taken.contains(&candidate.as_str().to_lowercase()) {
        n += 1;
        let suffix = format!(" {n}");
        let head: String = base
            .as_str()
            .chars()
            .take(MAX_CALENDAR_NAME_CHARS.saturating_sub(suffix.chars().count()))
            .collect();
        candidate = CalendarName::new(&format!("{}{suffix}", head.trim_end()))
            .unwrap_or_else(|_| base.clone());
    }
    taken.insert(candidate.as_str().to_lowercase());
    candidate
}

// ---------------------------------------------------------------------------
// Suivi des changements
// ---------------------------------------------------------------------------

/// Texte borné en ASCII visible (jeton, étiquette).
fn bounded_token(raw: &str, max: usize) -> Option<String> {
    let raw = raw.trim();
    let valid = !raw.is_empty() && raw.len() <= max && raw.bytes().all(|b| b.is_ascii_graphic());
    valid.then(|| raw.to_owned())
}

/// Jeton de synchronisation d'un agenda (`sync-token`, RFC 6578).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SyncToken(String);

impl SyncToken {
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        bounded_token(raw, MAX_SYNC_TOKEN_CHARS).map(Self)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Étiquette de version d'un agenda (`getctag`) : inchangée, l'agenda n'a
/// pas changé.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CTag(String);

impl CTag {
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        bounded_token(raw, MAX_CTAG_CHARS).map(Self)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// État d'un agenda du serveur.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectionState {
    pub ctag: Option<CTag>,
    pub sync_token: Option<SyncToken>,
}

/// Agenda local relié à un agenda du serveur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteCalendarLink {
    pub calendar: CalendarId,
    pub url: DavUrl,
    pub writable: bool,
    pub supports_sync: bool,
    /// État à la dernière synchronisation réussie.
    pub state: CollectionState,
    /// Date de la liaison (secondes Unix, posée par la base ; 0 :
    /// inconnue) : seules les réunions modifiées ici depuis voient leurs
    /// invitations envoyées par le serveur ([`push_agent`]).
    pub linked_at: i64,
}

/// L'agenda `calendar` est relié (parmi `links`) à un agenda du serveur
/// sans droit d'écriture : en lecture seule ici, comme un abonnement.
/// Un agenda qui n'est pas relié reste local et modifiable.
#[must_use]
pub fn is_read_only(calendar: CalendarId, links: &[RemoteCalendarLink]) -> bool {
    links
        .iter()
        .any(|link| link.calendar == calendar && !link.writable)
}

/// Ressource (objet d'agenda) d'un agenda du serveur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteResource {
    pub href: Href,
    pub etag: ETag,
}

/// Liste d'un agenda du serveur.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceListing {
    pub entries: Vec<RemoteResource>,
    /// Réponses omises (illisibles, hors de l'agenda) : la liste est
    /// incomplète, aucun objet ne doit être tenu pour supprimé.
    pub omitted: usize,
}

/// Changements d'un agenda depuis un jeton (`sync-collection`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceChanges {
    pub changed: Vec<RemoteResource>,
    pub removed: Vec<Href>,
    /// Nouveau jeton.
    pub token: Option<SyncToken>,
    /// Réponses omises.
    pub omitted: usize,
}

/// Objet du serveur téléchargé (texte iCalendar brut).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteObjectData {
    pub href: Href,
    pub etag: ETag,
    pub data: String,
}

/// État d'une ressource connue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceState {
    /// Reliée à l'objet de même `UID` de l'agenda local.
    Linked,
    /// Son objet a été supprimé ici, à cette date.
    Deleted { at: i64 },
    /// Objet que l'agenda ne peut pas reprendre (tâche, invalide, trop
    /// gros…) : revu quand il change, jamais supprimé du serveur.
    Ignored,
}

/// Ressource connue depuis la dernière synchronisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceLink {
    pub href: Href,
    pub etag: ETag,
    /// `UID` de l'objet (absent pour un objet illisible).
    pub uid: Option<String>,
    pub state: ResourceState,
    /// Révision de l'objet local à la dernière synchronisation : une
    /// autre dit qu'il a changé ici depuis.
    pub synced_revision: i64,
}

/// Objet synchronisé avec le serveur : un objet d'agenda (événement seul,
/// ou série et ses occurrences modifiées) ou une tâche
/// ([`tasks`]). Le plan ([`plan_sync`]) ne connaît d'eux que leur `UID`
/// et l'égalité de leur contenu.
pub trait SyncObject: Clone + PartialEq + Eq + std::fmt::Debug {
    /// `UID` de l'objet.
    fn sync_uid(&self) -> &str;

    /// Même contenu, horodatages et marques propres au poste mis à part.
    fn same_content(&self, other: &Self) -> bool;
}

impl SyncObject for CalendarObject {
    fn sync_uid(&self) -> &str {
        self.uid()
    }

    fn same_content(&self, other: &Self) -> bool {
        same_object(self, other)
    }
}

/// Objet de l'agenda (ou de la liste de tâches) local.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalObject<O = CalendarObject> {
    pub object: O,
    /// Révision, augmentée par la base à chaque écriture.
    pub revision: i64,
    /// Date de la dernière écriture ici (secondes Unix ; 0 : inconnue).
    pub modified_at: i64,
}

/// Objets de l'agenda (ou de la liste de tâches) local, tels que la base
/// les rend : les objets lisibles, et la trace de ceux qu'elle n'a pas
/// pu relire (ligne trop grosse ou abîmée), écartés sans être perdus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalObjects<O = CalendarObject> {
    /// Objets relus.
    pub objects: Vec<LocalObject<O>>,
    /// `UID` des objets illisibles.
    pub unreadable: Vec<String>,
    /// Un objet illisible dont même l'`UID` ne se lit pas.
    pub unnamed: bool,
}

impl<O> LocalObjects<O> {
    /// Objets tous lisibles.
    #[must_use]
    pub const fn readable(objects: Vec<LocalObject<O>>) -> Self {
        Self {
            objects,
            unreadable: Vec::new(),
            unnamed: false,
        }
    }
}

/// Objet du serveur téléchargé et lu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedResource<O = CalendarObject> {
    pub entry: RemoteResource,
    /// Objet repris ; `None` : objet que l'agenda ne peut pas reprendre.
    pub object: Option<O>,
    /// Date de sa dernière modification ([`last_modified`]).
    pub last_modified: Option<i64>,
    /// La ressource porte aussi la part de l'autre lien (une tâche pour un
    /// agenda, un événement pour une liste de tâches ; RFC 4791 § 4.1
    /// l'interdit) : elle est laissée de côté et n'est jamais réécrite ni
    /// supprimée sur le serveur, même reliée.
    pub foreign_part: bool,
}

/// Objet téléchargé `data`, lu par le décodeur (`decoded`, `None` s'il a
/// refusé le texte) : repris seulement s'il porte un seul objet d'agenda,
/// sans méthode iTIP, événement écarté ni tâche, et tient sous
/// [`MAX_OBJECT_BYTES`]. Une tâche, lue ou écartée, la marque
/// ([`FetchedResource::foreign_part`]) : la reprendre la ferait réécrire
/// sans sa tâche.
#[must_use]
pub fn read_resource(data: &RemoteObjectData, decoded: Option<DecodedCalendar>) -> FetchedResource {
    let foreign_part = decoded
        .as_ref()
        .is_some_and(|d| !d.tasks.tasks.is_empty() || d.tasks.skipped > 0);
    let object = decoded
        .filter(|d| {
            data.data.len() <= MAX_OBJECT_BYTES
                && !foreign_part
                && d.method.is_none()
                && d.skipped == 0
                && d.objects.len() == 1
        })
        .and_then(|d| d.objects.into_iter().next());
    FetchedResource {
        entry: RemoteResource {
            href: data.href.clone(),
            etag: data.etag.clone(),
        },
        object,
        last_modified: last_modified(&data.data),
        foreign_part,
    }
}

/// Date de dernière modification d'un objet iCalendar : la plus récente des
/// `LAST-MODIFIED` de ses événements et tâches (`VEVENT`, `VTODO`, hors
/// sous-composants), en
/// secondes Unix ; `None` s'il n'y en a aucune de lisible.
#[must_use]
pub fn last_modified(raw: &str) -> Option<i64> {
    let mut latest: Option<i64> = None;
    let mut stack: Vec<String> = Vec::new();
    let mut logical: Vec<String> = Vec::new();
    for physical in raw.split('\n') {
        let physical = physical.strip_suffix('\r').unwrap_or(physical);
        if let Some(rest) = physical.strip_prefix([' ', '\t'])
            && let Some(last) = logical.last_mut()
        {
            last.push_str(rest);
        } else {
            logical.push(physical.to_owned());
        }
    }
    for line in &logical {
        let Some((head, value)) = line.split_once(':') else {
            continue;
        };
        let name = head.split(';').next().unwrap_or_default().trim();
        if name.eq_ignore_ascii_case("BEGIN") {
            stack.push(value.trim().to_ascii_uppercase());
        } else if name.eq_ignore_ascii_case("END") {
            stack.pop();
        } else if name.eq_ignore_ascii_case("LAST-MODIFIED")
            && stack.last().is_some_and(|c| c == "VEVENT" || c == "VTODO")
            && let Some(at) = parse_rev(value)
        {
            latest = Some(latest.map_or(at, |l| l.max(at)));
        }
    }
    latest
}

/// Vue du serveur après des changements : les ressources connues, moins
/// celles supprimées, mises à jour par celles changées.
#[must_use]
pub fn view_after_changes(
    links: &[ResourceLink],
    changes: &ResourceChanges,
) -> Vec<RemoteResource> {
    let removed: HashSet<&Href> = changes.removed.iter().collect();
    let changed: HashMap<&Href, &RemoteResource> =
        changes.changed.iter().map(|r| (&r.href, r)).collect();
    let mut out: Vec<RemoteResource> = links
        .iter()
        .filter(|l| !removed.contains(&l.href) && !changed.contains_key(&l.href))
        .map(|l| RemoteResource {
            href: l.href.clone(),
            etag: l.etag.clone(),
        })
        .collect();
    out.extend(
        changes
            .changed
            .iter()
            .filter(|r| !removed.contains(&r.href))
            .cloned(),
    );
    out
}

/// Vue du serveur inchangé depuis la dernière synchronisation (étiquette
/// `getctag` identique) : les ressources connues.
#[must_use]
pub fn unchanged_view(links: &[ResourceLink]) -> Vec<RemoteResource> {
    view_after_changes(links, &ResourceChanges::default())
}

/// Ressources à télécharger : nouvelles, dont l'ETag a changé, ou, dans
/// une collection modifiable (`writable`), inchangées mais sur le point
/// d'être réécrites ou supprimées par le passage (objet `local` relié
/// modifié ou supprimé ici) : relues d'abord, pour ne jamais écraser une
/// ressource qui porte aussi la part de l'autre lien
/// ([`FetchedResource::foreign_part`]), même reliée par une version qui ne
/// la voyait pas. Une ressource reliée à un objet illisible ici n'est pas
/// relue : rien n'y sera écrit ([`hold_unreadable`]).
#[must_use]
pub fn hrefs_to_fetch<O: SyncObject>(
    links: &[ResourceLink],
    local: &LocalObjects<O>,
    remote: &[RemoteResource],
    writable: bool,
) -> Vec<Href> {
    let known: HashMap<&Href, &ResourceLink> = links.iter().map(|l| (&l.href, l)).collect();
    let held = held_by_unreadable(links, local);
    let local: HashMap<&str, &LocalObject<O>> = local
        .objects
        .iter()
        .map(|l| (l.object.sync_uid(), l))
        .collect();
    let mut seen = HashSet::new();
    remote
        .iter()
        .filter(|e| {
            seen.insert(&e.href)
                && !held.contains(&e.href)
                && known.get(&e.href).is_none_or(|link| {
                    link.etag != e.etag || (writable && writes_over(link, &local))
                })
        })
        .map(|e| e.href.clone())
        .collect()
}

/// Le passage réécrit ou supprime la ressource inchangée `link` : objet
/// relié modifié ici depuis, absent d'ici, ou supprimé ici.
fn writes_over<O>(link: &ResourceLink, local: &HashMap<&str, &LocalObject<O>>) -> bool {
    match link.state {
        ResourceState::Linked => link
            .uid
            .as_deref()
            .and_then(|uid| local.get(uid))
            .is_none_or(|l| l.revision != link.synced_revision),
        ResourceState::Deleted { .. } => true,
        ResourceState::Ignored => false,
    }
}

// ---------------------------------------------------------------------------
// Écritures sur le serveur
// ---------------------------------------------------------------------------

/// Qui envoie les invitations d'une réunion enregistrée sur le serveur
/// (`SCHEDULE-AGENT`, RFC 6638).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleAgent {
    /// Norelly, par mail (iMIP) : `SCHEDULE-AGENT=CLIENT` est écrit sur
    /// l'organisateur et les participants, le serveur n'envoie rien.
    Client,
    /// Le serveur (RFC 6638) : aucun paramètre `SCHEDULE-AGENT` n'est
    /// écrit, Norelly n'envoie pas de mail ([`scheduling`]).
    Server,
}

/// Qui envoie les invitations de l'objet `local` écrit sur le serveur d'un
/// agenda relié à la date `linked_at` (secondes Unix), quand le compte en
/// confie l'envoi à `server`. Le serveur ne les envoie que pour une
/// réunion modifiée ici **après** la liaison : une réunion déjà là
/// (reprise initiale, objet absent du serveur à la liaison, date
/// inconnue) part avec [`ScheduleAgent::Client`], pour que le serveur ne
/// renvoie pas des invitations déjà envoyées par mail.
#[must_use]
pub const fn push_agent(
    server: ScheduleAgent,
    linked_at: i64,
    local: &LocalObject,
) -> ScheduleAgent {
    match server {
        ScheduleAgent::Server if linked_at > 0 && local.modified_at > linked_at => {
            ScheduleAgent::Server
        }
        _ => ScheduleAgent::Client,
    }
}

/// L'objet tel qu'il part sur le serveur : sans ses marques propres au
/// poste (lien vers le mail d'origine, invitation reçue).
#[must_use]
pub fn server_copy(object: &CalendarObject) -> CalendarObject {
    without_local_marks(object)
}

/// L'objet du serveur `remote` tel qu'il s'enregistre ici, à la place de
/// `local` : chaque événement garde les marques propres au poste de
/// l'événement local de même `RECURRENCE-ID` ; celles que le serveur
/// aurait écrites ne sont jamais reprises.
#[must_use]
pub fn pulled_object(remote: &CalendarObject, local: Option<&CalendarObject>) -> CalendarObject {
    remote.with_local_marks_of(local)
}

/// Deux objets de même contenu, événement par événement
/// ([`same_content`] : horodatages et marques propres au poste mis à
/// part).
#[must_use]
pub fn same_object(a: &CalendarObject, b: &CalendarObject) -> bool {
    let same_master = match (a.master(), b.master()) {
        (Some(x), Some(y)) => same_content(x, y),
        (None, None) => true,
        _ => false,
    };
    same_master
        && a.overrides().len() == b.overrides().len()
        && a.overrides().iter().all(|x| {
            b.overrides()
                .iter()
                .find(|y| y.recurrence_id() == x.recurrence_id())
                .is_some_and(|y| same_content(x, y))
        })
}

/// Nom aléatoire d'une ressource créée ici (lettres, chiffres, `-`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceName(String);

impl ResourceName {
    /// Lettres et chiffres ASCII, `-` et `_`, 1 à
    /// [`MAX_RESOURCE_NAME_CHARS`] caractères.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let valid = (1..=MAX_RESOURCE_NAME_CHARS).contains(&raw.len())
            && raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        valid.then(|| Self(raw.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Ressource d'un objet créé ici dans l'agenda `calendar` :
/// `<UID>.ics` si l'`UID` a une forme sûre ([`ResourceName::parse`]),
/// sinon `<random>.ics`.
#[must_use]
pub fn new_resource_href(calendar: &DavUrl, uid: &str, random: &ResourceName) -> Option<Href> {
    let name = ResourceName::parse(uid).unwrap_or_else(|| random.clone());
    Href::parse(&format!("{}{}.ics", calendar.collection().path(), name.0)).ok()
}

// ---------------------------------------------------------------------------
// Plan
// ---------------------------------------------------------------------------

/// Écriture décidée par [`plan_sync`].
// Valeurs passagères d'un plan, presque toutes porteuses d'un objet.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarSyncAction<O = CalendarObject> {
    /// Nouvel objet du serveur : créé ici.
    PullCreate { resource: FetchedResource<O> },
    /// Objet du serveur plus récent : remplace `local` ici, s'il n'a pas
    /// changé depuis sa lecture.
    PullUpdate {
        resource: FetchedResource<O>,
        local: LocalObject<O>,
    },
    /// Même objet des deux côtés : reliés sans rien écrire.
    Link {
        resource: FetchedResource<O>,
        local: LocalObject<O>,
    },
    /// Objet du serveur changé que l'agenda ne peut pas reprendre : l'objet
    /// local reste tel quel, la version du serveur est retenue.
    Refresh {
        resource: FetchedResource<O>,
        local: LocalObject<O>,
    },
    /// Objet du serveur que l'agenda ne peut pas reprendre.
    Ignore { resource: FetchedResource<O> },
    /// Objet supprimé sur le serveur : supprimé ici, s'il n'a pas changé
    /// depuis sa lecture.
    DeleteLocal { href: Href, local: LocalObject<O> },
    /// Nouvel objet ici : créé sur le serveur.
    PushCreate { local: LocalObject<O> },
    /// Objet plus récent ici : écrit sur le serveur, si la ressource est
    /// toujours à la version `etag`.
    PushUpdate {
        href: Href,
        etag: ETag,
        local: LocalObject<O>,
    },
    /// Objet supprimé ici : supprimé sur le serveur, s'il est toujours à
    /// la version `etag`.
    DeleteRemote { href: Href, etag: ETag },
    /// Ressource disparue, ou dont l'objet est recréé : oubliée.
    Forget { href: Href },
    /// Rien n'est écrit, la ressource est revue la prochaine fois.
    Defer { href: Href },
}

impl<O> CalendarSyncAction<O> {
    /// Nom court (tests, journaux).
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::PullCreate { .. } => "pull-create",
            Self::PullUpdate { .. } => "pull-update",
            Self::Link { .. } => "link",
            Self::Refresh { .. } => "refresh",
            Self::Ignore { .. } => "ignore",
            Self::DeleteLocal { .. } => "delete-local",
            Self::PushCreate { .. } => "push-create",
            Self::PushUpdate { .. } => "push-update",
            Self::DeleteRemote { .. } => "delete-remote",
            Self::Forget { .. } => "forget",
            Self::Defer { .. } => "defer",
        }
    }

    /// Ressource visée.
    #[must_use]
    pub fn href(&self) -> Option<&Href> {
        match self {
            Self::PullCreate { resource }
            | Self::PullUpdate { resource, .. }
            | Self::Link { resource, .. }
            | Self::Refresh { resource, .. }
            | Self::Ignore { resource } => Some(&resource.entry.href),
            Self::DeleteLocal { href, .. }
            | Self::PushUpdate { href, .. }
            | Self::DeleteRemote { href, .. }
            | Self::Forget { href }
            | Self::Defer { href } => Some(href),
            Self::PushCreate { .. } => None,
        }
    }

    /// Écriture sur le serveur.
    #[must_use]
    pub const fn writes_remote(&self) -> bool {
        matches!(
            self,
            Self::PushCreate { .. } | Self::PushUpdate { .. } | Self::DeleteRemote { .. }
        )
    }
}

/// Plan de synchronisation d'un agenda entre les ressources connues
/// `links`, les objets locaux `local`, la vue du serveur `remote` et ses
/// objets téléchargés `fetched` ([`hrefs_to_fetch`]) ; les ressources
/// `postponed`, à télécharger mais remises à plus tard (budget du
/// passage), attendent sans rien écrire. À l'heure `now`.
///
/// - Modifié d'un seul côté : l'autre suit (création, modification,
///   suppression).
/// - Modifié des deux côtés : la modification la plus récente gagne
///   ([`newest_side`] : date de l'objet ici, `LAST-MODIFIED` sur le
///   serveur). Une suppression ici est datée ; une suppression sur le
///   serveur ne l'est pas : un objet modifié ici depuis est recréé sur le
///   serveur.
/// - Nouvel objet du serveur dont l'`UID` est celui d'un objet local non
///   relié : reliés (rien n'est écrit s'ils sont égaux, sinon le plus
///   récent gagne) ; `UID` déjà relié : laissé de côté.
/// - Objet que l'agenda ne peut pas reprendre : laissé de côté, revu
///   quand il change, jamais supprimé du serveur. S'il porte aussi la
///   part de l'autre lien ([`FetchedResource::foreign_part`]), il n'est
///   jamais réécrit non plus, même relié et modifié ici depuis.
/// - Ressource inchangée à réécrire ou supprimer : relue d'abord
///   ([`hrefs_to_fetch`]) ; si elle porte la part de l'autre lien (liée
///   par une version qui ne la voyait pas), elle n'est jamais écrite ; si
///   sa lecture est remise à plus tard, l'écriture attend.
/// - Ressource changée que le serveur n'a pas renvoyée : reliée, elle est
///   remise à plus tard ; nouvelle, laissée de côté.
/// - Objet déplacé sur le serveur (ancienne ressource disparue, nouvelle
///   de même `UID`) : reste relié à son objet local.
#[must_use]
pub fn plan_sync<O: SyncObject>(
    links: &[ResourceLink],
    local: &[LocalObject<O>],
    remote: &[RemoteResource],
    fetched: &[FetchedResource<O>],
    postponed: &[Href],
    now: i64,
) -> Vec<CalendarSyncAction<O>> {
    let mut planner = Planner::new(links, local, fetched, now);
    planner.postponed = postponed.iter().collect();
    let present: HashSet<&Href> = remote.iter().map(|e| &e.href).collect();
    for link in links {
        if link.state == ResourceState::Linked
            && !present.contains(&link.href)
            && let Some(uid) = &link.uid
            && planner.local.contains_key(uid.as_str())
        {
            planner.gone_by_uid.insert(uid.as_str(), link);
        }
    }
    planner.run(remote)
}

/// État du calcul de [`plan_sync`].
struct Planner<'a, O> {
    links: HashMap<&'a Href, &'a ResourceLink>,
    local: HashMap<&'a str, &'a LocalObject<O>>,
    local_order: &'a [LocalObject<O>],
    fetched: HashMap<&'a Href, &'a FetchedResource<O>>,
    now: i64,
    /// `UID` des objets locaux reliés ou rapprochés : pas de création sur
    /// le serveur.
    taken: HashSet<&'a str>,
    /// `UID` déjà portés par une ressource reprise.
    claimed: HashSet<&'a str>,
    postponed: HashSet<&'a Href>,
    /// Ressources reliées disparues du serveur, par `UID`.
    gone_by_uid: HashMap<&'a str, &'a ResourceLink>,
    /// Ressources disparues remplacées par une nouvelle.
    moved: HashSet<&'a Href>,
    actions: Vec<CalendarSyncAction<O>>,
}

impl<'a, O: SyncObject> Planner<'a, O> {
    fn new(
        links: &'a [ResourceLink],
        local: &'a [LocalObject<O>],
        fetched: &'a [FetchedResource<O>],
        now: i64,
    ) -> Self {
        let local_map: HashMap<&str, &LocalObject<O>> =
            local.iter().map(|l| (l.object.sync_uid(), l)).collect();
        let taken: HashSet<&str> = links
            .iter()
            .filter(|l| l.state == ResourceState::Linked)
            .filter_map(|l| l.uid.as_deref())
            .filter(|uid| local_map.contains_key(uid))
            .collect();
        Self {
            links: links.iter().map(|l| (&l.href, l)).collect(),
            claimed: taken.clone(),
            local: local_map,
            local_order: local,
            fetched: fetched.iter().map(|c| (&c.entry.href, c)).collect(),
            now,
            taken,
            postponed: HashSet::new(),
            gone_by_uid: HashMap::new(),
            moved: HashSet::new(),
            actions: Vec::new(),
        }
    }

    fn run(mut self, remote: &[RemoteResource]) -> Vec<CalendarSyncAction<O>> {
        let mut seen = HashSet::new();
        for entry in remote {
            if seen.insert(&entry.href) {
                self.entry(entry);
            }
        }
        let mut gone: Vec<&ResourceLink> = self
            .links
            .values()
            .copied()
            .filter(|l| !seen.contains(&l.href))
            .collect();
        gone.sort_by(|a, b| a.href.cmp(&b.href));
        for link in gone {
            self.gone(link);
        }
        for local in self.local_order {
            if !self.taken.contains(local.object.sync_uid()) {
                self.actions.push(CalendarSyncAction::PushCreate {
                    local: local.clone(),
                });
            }
        }
        self.actions
    }

    /// Objet local relié à la ressource `link`.
    fn linked_local(&self, link: &ResourceLink) -> Option<&'a LocalObject<O>> {
        if link.state != ResourceState::Linked {
            return None;
        }
        link.uid
            .as_deref()
            .and_then(|uid| self.local.get(uid).copied())
    }

    fn entry(&mut self, entry: &RemoteResource) {
        let link = self.links.get(&entry.href).copied();
        let changed = link.is_none_or(|l| l.etag != entry.etag);
        if changed && self.postponed.contains(&entry.href) {
            self.actions.push(CalendarSyncAction::Defer {
                href: entry.href.clone(),
            });
            return;
        }
        if !changed {
            if let Some(link) = link {
                self.unchanged(link);
            }
            return;
        }
        self.changed(link, entry);
    }

    /// Ressource connue `link` inchangée sur le serveur. Relue avant
    /// d'être réécrite ou supprimée ([`hrefs_to_fetch`]) : si elle porte
    /// la part de l'autre lien, elle est traitée comme changée (jamais
    /// écrite) ; si sa lecture est remise à plus tard, elle attend.
    fn unchanged(&mut self, link: &'a ResourceLink) {
        match self.fetched.get(&link.href).copied() {
            Some(resource) if resource.foreign_part => {
                self.changed_linked(link, resource);
            }
            _ if self.postponed.contains(&link.href) => {
                self.actions.push(CalendarSyncAction::Defer {
                    href: link.href.clone(),
                });
            }
            _ => self.write_unchanged(link),
        }
    }

    fn changed(&mut self, link: Option<&'a ResourceLink>, entry: &RemoteResource) {
        let Some(resource) = self.fetched.get(&entry.href).copied() else {
            self.not_returned(link, entry);
            return;
        };
        match link {
            Some(link) => self.changed_linked(link, resource),
            None => self.new_remote(resource),
        }
    }

    /// Ressource connue `link`, lue à nouveau (`resource`).
    fn changed_linked(&mut self, link: &'a ResourceLink, resource: &'a FetchedResource<O>) {
        match link.state {
            ResourceState::Linked => match self.linked_local(link) {
                Some(local) => self.both(link, local, resource),
                None => self.deleted_changed(resource, self.now),
            },
            ResourceState::Deleted { at } => self.deleted_changed(resource, at),
            ResourceState::Ignored => self.new_remote(resource),
        }
    }

    fn not_returned(&mut self, link: Option<&ResourceLink>, entry: &RemoteResource) {
        let action = match link.map(|l| l.state) {
            Some(ResourceState::Linked | ResourceState::Deleted { .. }) => {
                CalendarSyncAction::Defer {
                    href: entry.href.clone(),
                }
            }
            Some(ResourceState::Ignored) | None => CalendarSyncAction::Ignore {
                resource: FetchedResource {
                    entry: entry.clone(),
                    object: None,
                    last_modified: None,
                    foreign_part: false,
                },
            },
        };
        self.actions.push(action);
    }

    /// Écriture sur le serveur de ce qui a changé ici pour la ressource
    /// inchangée `link`, sur sa version connue.
    fn write_unchanged(&mut self, link: &ResourceLink) {
        let delete = CalendarSyncAction::DeleteRemote {
            href: link.href.clone(),
            etag: link.etag.clone(),
        };
        match link.state {
            ResourceState::Linked => match self.linked_local(link) {
                Some(local) if local.revision != link.synced_revision => {
                    self.actions.push(CalendarSyncAction::PushUpdate {
                        href: link.href.clone(),
                        etag: link.etag.clone(),
                        local: local.clone(),
                    });
                }
                Some(_) => {}
                None => self.actions.push(delete),
            },
            ResourceState::Deleted { .. } => self.actions.push(delete),
            ResourceState::Ignored => {}
        }
    }

    /// Objet changé sur le serveur, relié à un objet local.
    fn both(
        &mut self,
        link: &ResourceLink,
        local: &LocalObject<O>,
        resource: &'a FetchedResource<O>,
    ) {
        let local_changed = local.revision != link.synced_revision;
        let remote_newer =
            newest_side(local.modified_at, resource.last_modified, self.now) == Side::Remote;
        let action = match &resource.object {
            // Ressource qui porte aussi la part de l'autre lien : jamais
            // réécrite, et sa version jamais retenue (une modification
            // locale ensuite la réécrirait) ; revue à chaque passage.
            None if resource.foreign_part => CalendarSyncAction::Defer {
                href: resource.entry.href.clone(),
            },
            None if local_changed && remote_newer => CalendarSyncAction::Defer {
                href: resource.entry.href.clone(),
            },
            None if local_changed => push_over(resource, local),
            None => CalendarSyncAction::Refresh {
                resource: resource.clone(),
                local: local.clone(),
            },
            // Un `UID` changé sur le serveur : l'objet local n'est plus le
            // sien ; il sera recréé, l'objet du serveur repris à part.
            Some(object) if object.sync_uid() != local.object.sync_uid() => {
                self.taken.remove(local.object.sync_uid());
                self.claimed.remove(local.object.sync_uid());
                self.new_remote(resource);
                return;
            }
            Some(_) if !local_changed || remote_newer => pull(resource, local),
            Some(_) => push_over(resource, local),
        };
        self.actions.push(action);
    }

    /// Objet changé sur le serveur, supprimé ici à la date `at`.
    fn deleted_changed(&mut self, resource: &'a FetchedResource<O>, at: i64) {
        if !resource.foreign_part
            && newest_side(at, resource.last_modified, self.now) == Side::Local
        {
            self.actions.push(CalendarSyncAction::DeleteRemote {
                href: resource.entry.href.clone(),
                etag: resource.entry.etag.clone(),
            });
        } else {
            self.new_remote(resource);
        }
    }

    /// Objet du serveur qu'aucun objet local ne reflète encore.
    fn new_remote(&mut self, resource: &'a FetchedResource<O>) {
        let Some(object) = &resource.object else {
            self.actions.push(CalendarSyncAction::Ignore {
                resource: resource.clone(),
            });
            return;
        };
        let uid = object.sync_uid();
        // Objet déplacé sur le serveur : il reprend le lien de l'ancienne
        // ressource, disparue.
        if let Some(old) = self.gone_by_uid.get(uid).copied()
            && !self.moved.contains(&old.href)
            && let Some(local) = self.linked_local(old)
        {
            self.moved.insert(&old.href);
            self.claimed.insert(uid);
            self.both(old, local, resource);
            return;
        }
        if self.claimed.contains(uid) {
            self.actions.push(CalendarSyncAction::Ignore {
                resource: resource.clone(),
            });
            return;
        }
        self.claimed.insert(uid);
        let Some(local) = self.local.get(uid).copied() else {
            self.actions.push(CalendarSyncAction::PullCreate {
                resource: resource.clone(),
            });
            return;
        };
        self.taken.insert(local.object.sync_uid());
        let same = object.same_content(&local.object);
        let action = if same
            || newest_side(local.modified_at, resource.last_modified, self.now) == Side::Remote
        {
            pull(resource, local)
        } else {
            push_over(resource, local)
        };
        self.actions.push(action);
    }

    /// Ressource connue disparue du serveur.
    fn gone(&mut self, link: &ResourceLink) {
        let href = link.href.clone();
        if self.moved.contains(&link.href) {
            self.actions.push(CalendarSyncAction::Forget { href });
            return;
        }
        match (link.state, self.linked_local(link)) {
            (ResourceState::Linked, Some(local)) if local.revision == link.synced_revision => {
                self.actions.push(CalendarSyncAction::DeleteLocal {
                    href,
                    local: local.clone(),
                });
            }
            (ResourceState::Linked, Some(local)) => {
                // Modifié ici depuis : recréé sur le serveur.
                self.taken.remove(local.object.sync_uid());
                self.actions.push(CalendarSyncAction::Forget { href });
            }
            _ => self.actions.push(CalendarSyncAction::Forget { href }),
        }
    }
}

/// Reprise ici de l'objet du serveur (rien à écrire s'ils sont égaux).
fn pull<O: SyncObject>(
    resource: &FetchedResource<O>,
    local: &LocalObject<O>,
) -> CalendarSyncAction<O> {
    let same = resource
        .object
        .as_ref()
        .is_some_and(|o| o.same_content(&local.object));
    if same {
        CalendarSyncAction::Link {
            resource: resource.clone(),
            local: local.clone(),
        }
    } else {
        CalendarSyncAction::PullUpdate {
            resource: resource.clone(),
            local: local.clone(),
        }
    }
}

/// Écriture de l'objet local sur la version du serveur `resource`.
fn push_over<O: Clone>(
    resource: &FetchedResource<O>,
    local: &LocalObject<O>,
) -> CalendarSyncAction<O> {
    CalendarSyncAction::PushUpdate {
        href: resource.entry.href.clone(),
        etag: resource.entry.etag.clone(),
        local: local.clone(),
    }
}

/// Garde-fous du plan d'un agenda `calendar` :
/// - une écriture qui vise une ressource hors de l'agenda est retenue ;
/// - les suppressions locales aussi, toutes, quand la liste du serveur
///   n'est pas sûre (`listing_complete` faux : réponses omises, ou liste
///   vide) ou qu'elles emporteraient plus de la moitié des objets reliés
///   (au-delà de [`MAX_UNCHECKED_LOCAL_DELETIONS`]) ;
/// - un agenda en lecture seule (`writable` faux) ne reçoit aucune
///   écriture : elle est écartée du plan, sans rien laisser en attente
///   (les objets d'ici restent ici, l'agenda suit le serveur par son
///   jeton ou son étiquette).
///
/// Une écriture retenue devient [`CalendarSyncAction::Defer`].
#[must_use]
pub fn guard_actions<O>(
    actions: Vec<CalendarSyncAction<O>>,
    links: &[ResourceLink],
    calendar: &DavUrl,
    listing_complete: bool,
    writable: bool,
) -> Vec<CalendarSyncAction<O>> {
    let linked = links
        .iter()
        .filter(|l| l.state == ResourceState::Linked)
        .count();
    let deletions = actions
        .iter()
        .filter(|a| matches!(a, CalendarSyncAction::DeleteLocal { .. }))
        .count();
    let massive = deletions > 0
        && (!listing_complete
            || (deletions > MAX_UNCHECKED_LOCAL_DELETIONS && deletions * 2 > linked));
    actions
        .into_iter()
        .filter(|action| writable || !action.writes_remote())
        .map(|action| {
            let outside = action.href().is_some_and(|h| !calendar.contains(h));
            let held = massive && matches!(action, CalendarSyncAction::DeleteLocal { .. });
            if outside || held {
                CalendarSyncAction::Defer {
                    href: action.href().cloned().unwrap_or_else(|| calendar.href()),
                }
            } else {
                action
            }
        })
        .collect()
}

/// Ressources reliées à un objet illisible ici ([`LocalObjects`]) : son
/// `UID` est parmi les illisibles, ou, si un illisible n'a pas d'`UID`
/// lisible, tout objet relié absent des objets lus.
fn held_by_unreadable<'a, O: SyncObject>(
    links: &'a [ResourceLink],
    local: &LocalObjects<O>,
) -> HashSet<&'a Href> {
    if local.unreadable.is_empty() && !local.unnamed {
        return HashSet::new();
    }
    let readable: HashSet<&str> = local.objects.iter().map(|l| l.object.sync_uid()).collect();
    let unreadable: HashSet<&str> = local.unreadable.iter().map(String::as_str).collect();
    links
        .iter()
        .filter(|l| l.state == ResourceState::Linked)
        .filter(|l| match l.uid.as_deref() {
            Some(uid) if readable.contains(uid) => false,
            Some(uid) => local.unnamed || unreadable.contains(uid),
            None => local.unnamed,
        })
        .map(|l| &l.href)
        .collect()
}

/// Garde-fou des objets illisibles ici (`local`, [`LocalObjects`]) : un
/// objet relié que la base n'a pas pu relire n'est pas un objet supprimé
/// ici. Toute action sur sa ressource (suppression ou réécriture sur le
/// serveur, reprise, oubli du lien), et toute reprise d'un objet du
/// serveur de même `UID`, devient [`CalendarSyncAction::Defer`] : rien
/// n'est écrit d'aucun côté, l'objet est revu au prochain passage. Si
/// l'`UID` d'un objet illisible ne se lit pas lui-même, toute ressource
/// reliée à un objet absent ici est retenue.
#[must_use]
pub fn hold_unreadable<O: SyncObject>(
    actions: Vec<CalendarSyncAction<O>>,
    links: &[ResourceLink],
    local: &LocalObjects<O>,
) -> Vec<CalendarSyncAction<O>> {
    if local.unreadable.is_empty() && !local.unnamed {
        return actions;
    }
    let unreadable: HashSet<&str> = local.unreadable.iter().map(String::as_str).collect();
    let held = held_by_unreadable(links, local);
    actions
        .into_iter()
        .map(|action| {
            let pulled_uid = match &action {
                CalendarSyncAction::PullCreate { resource } => {
                    resource.object.as_ref().map(SyncObject::sync_uid)
                }
                _ => None,
            };
            let hold = action.href().is_some_and(|h| held.contains(h))
                || pulled_uid.is_some_and(|uid| unreadable.contains(uid));
            match action.href() {
                Some(href) if hold => CalendarSyncAction::Defer { href: href.clone() },
                _ => action,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Bilan et échéances
// ---------------------------------------------------------------------------

/// Bilan d'une synchronisation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CalendarSyncReport {
    /// Objets créés, modifiés ou supprimés ici.
    pub pulled: usize,
    /// Objets créés, modifiés ou supprimés sur le serveur.
    pub pushed: usize,
    /// Objets que l'agenda ne peut pas reprendre, ou écritures remises à
    /// la prochaine synchronisation.
    pub skipped: usize,
}

impl CalendarSyncReport {
    /// Compte une écriture réussie.
    pub fn count<O>(&mut self, action: &CalendarSyncAction<O>) {
        match action {
            CalendarSyncAction::PullCreate { .. }
            | CalendarSyncAction::PullUpdate { .. }
            | CalendarSyncAction::DeleteLocal { .. } => self.pulled += 1,
            CalendarSyncAction::PushCreate { .. }
            | CalendarSyncAction::PushUpdate { .. }
            | CalendarSyncAction::DeleteRemote { .. } => self.pushed += 1,
            CalendarSyncAction::Ignore { .. } | CalendarSyncAction::Defer { .. } => {
                self.skipped += 1;
            }
            CalendarSyncAction::Link { .. }
            | CalendarSyncAction::Refresh { .. }
            | CalendarSyncAction::Forget { .. } => {}
        }
    }

    /// Ajoute le bilan d'un autre agenda.
    pub fn add(&mut self, other: Self) {
        self.pulled += other.pulled;
        self.pushed += other.pushed;
        self.skipped += other.skipped;
    }
}

/// Échéance de la prochaine synchronisation automatique d'un compte :
/// tout de suite sans synchronisation passée ; sinon
/// [`SYNC_INTERVAL_SECONDS`] après la dernière, ou
/// [`LOCAL_CHANGE_DELAY_SECONDS`] après une modification locale faite
/// depuis (`local_change`), si c'est plus tôt.
#[must_use]
pub fn next_sync_at(last_sync: Option<i64>, local_change: Option<i64>) -> i64 {
    let Some(last) = last_sync else {
        return i64::MIN;
    };
    let periodic = last.saturating_add(SYNC_INTERVAL_SECONDS);
    match local_change {
        Some(change) if change >= last => {
            periodic.min(change.saturating_add(LOCAL_CHANGE_DELAY_SECONDS))
        }
        _ => periodic,
    }
}
