//! Invitations par mail : modèle iTIP (RFC 5546) porté par iMIP
//! (RFC 6047), sans E/S.
//!
//! Une invitation est un message iCalendar accompagné d'une méthode
//! (`METHOD`) : `REQUEST` invite (ou met à jour), `REPLY` répond,
//! `CANCEL` annule, `COUNTER` propose un autre créneau,
//! `DECLINECOUNTER` refuse la proposition. L'événement porte son
//! organisateur (`ORGANIZER`), ses participants (`ATTENDEE`, avec leur
//! rôle et leur réponse `PARTSTAT`) et son statut (`STATUS`).
//!
//! Un événement reçu par invitation porte en plus, propre au poste et
//! jamais écrit en iCalendar, une marque [`ReceivedInvitation`] : il est
//! « en attente » tant que l'utilisateur n'a pas répondu
//! ([`super::event::Event::invitation_state`]).
//!
//! Règles : identifier l'utilisateur parmi les participants
//! ([`own_attendee`]), vérifier l'organisateur d'après l'expéditeur
//! authentifié ([`check_organizer`]), décider de l'effet d'une invitation
//! reçue sur l'agenda ([`effect_of`]), repérer un conflit avec un autre
//! événement ([`conflicts`]).

use super::codec::DecodedCalendar;
use super::event::{Event, EventError, MAX_EVENT_UID_CHARS};
use super::mail_link::MailLink;
use super::object::CalendarObject;
use super::proposal::SentCounter;
use super::time::Instant;
use crate::address::EmailAddress;
use crate::mailbox::{Correspondent, MailboxRole};
use crate::sender_auth::SenderAuth;

pub mod replies;
pub mod updates;
pub use updates::Reception;

/// Participants (`ATTENDEE`) au plus dans le modèle d'un événement ; les
/// suivants restent dans ses propriétés inconnues.
pub const MAX_ATTENDEES: usize = 500;
/// Longueur maximale du nom d'un organisateur ou d'un participant
/// (`CN`), en caractères.
pub const MAX_PARTICIPANT_NAME_CHARS: usize = 256;

/// Caractères retirés du nom d'un organisateur ou d'un participant : le
/// guillemet borne la valeur du paramètre `CN` (RFC 5545 § 3.2), et ni
/// RFC 5545 ni RFC 6868 ne prévoient d'en échapper un autrement que par
/// `^'`, que tous les lecteurs ne comprennent pas ; le circonflexe
/// introduit ces échappements (RFC 6868). Gardés, un nom comme
/// `Bob";PARTSTAT=ACCEPTED:…` ajouterait des paramètres à la ligne écrite.
pub const PARTICIPANT_NAME_FORBIDDEN: [char; 2] = ['"', '^'];

/// Nom d'un organisateur ou d'un participant saisi, venu du carnet ou
/// reçu, rendu acceptable : texte d'une ligne
/// ([`super::event::clean_single_line`]), sans guillemet ni circonflexe
/// ([`PARTICIPANT_NAME_FORBIDDEN`]), blancs de début et de fin retirés.
#[must_use]
pub fn participant_name(raw: &str) -> String {
    let kept: String = raw
        .chars()
        .filter(|c| !PARTICIPANT_NAME_FORBIDDEN.contains(c))
        .collect();
    super::event::clean_single_line(&kept, MAX_PARTICIPANT_NAME_CHARS)
}

/// Nom d'une personne reçu d'un tiers (participant d'un événement,
/// invitant ou personne qui a accès à un agenda partagé), nettoyé pour
/// l'affichage : caractères invisibles et de mise en forme retirés
/// (contrôles bidirectionnels compris), sauf un liant entre deux
/// caractères visibles (persan, émoji composé, voir
/// [`super::event::clean_single_line`]) et un sélecteur de variante
/// (émoji) ; caractères de contrôle remplacés par une espace, blancs
/// réduits à une espace, au plus `max_chars` caractères. Vide s'il ne
/// garde rien de visible : ni lettre, ni chiffre, ni symbole, seulement
/// des blancs, des invisibles ou des marques combinantes seules. Les
/// règles d'imitation (adresse, domaine) restent à appliquer par
/// l'appelant.
#[must_use]
pub fn received_person_name(raw: &str, max_chars: usize) -> String {
    let kept: String = raw
        .chars()
        .filter(|&c| !crate::contacts::is_invisible(c) || is_joiner(c) || is_variation_selector(c))
        .collect();
    let cleaned = super::event::clean_single_line(&kept, max_chars);
    let shown = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let has_visible = shown.chars().any(|c| {
        !c.is_whitespace() && !crate::contacts::is_invisible(c) && !crate::sender::is_combining(c)
    });
    if has_visible { shown } else { String::new() }
}

/// Nom d'un organisateur ou d'un participant à afficher
/// ([`received_person_name`]). Vide aussi s'il imite une adresse
/// ([`crate::sender::imitates_address`]) ou s'il contient un nom de
/// domaine ([`crate::sender::names_a_domain`]) : comme pour l'expéditeur
/// d'un mail, l'adresse, seule information fiable, s'affiche alors à sa
/// place.
#[must_use]
pub fn shown_participant_name(name: &str) -> String {
    let shown = received_person_name(name, MAX_PARTICIPANT_NAME_CHARS);
    if crate::sender::imitates_address(&shown) || crate::sender::names_a_domain(&shown) {
        String::new()
    } else {
        shown
    }
}

/// Liant de largeur nulle (U+200C, U+200D) : gardé ou non selon sa place
/// par [`super::event::clean_single_line`].
const fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// Sélecteur de variante (VS1 à VS256) : choisit la forme d'un émoji ou
/// d'un idéogramme, sans rien afficher seul.
const fn is_variation_selector(c: char) -> bool {
    matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// Taille maximale des paramètres inconnus d'un organisateur ou d'un
/// participant, en octets.
pub const MAX_PARTICIPANT_PARAMS_BYTES: usize = 1024;
/// Taille maximale de la partie iCalendar d'une invitation reçue, en
/// octets : au-delà, le message est traité comme un mail ordinaire.
pub const MAX_INVITATION_BYTES: usize = 1 << 20;
/// Invitations reçues au plus dont l'effet sur l'agenda d'un compte est
/// décidé par passe ([`effect_of`]) : les suivantes attendent la passe
/// d'après. Borne le travail d'une passe (chaque invitation est relue,
/// avec son historique) et le nombre d'événements qu'un flot
/// d'invitations ajoute d'un coup à l'agenda.
pub const MAX_INVITATIONS_PER_PASS: usize = 20;

/// Méthode iTIP d'un message iCalendar (`METHOD`, RFC 5546 § 1.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    Publish,
    Request,
    Reply,
    Add,
    Cancel,
    Refresh,
    Counter,
    DeclineCounter,
}

impl Method {
    pub const ALL: [Self; 8] = [
        Self::Publish,
        Self::Request,
        Self::Reply,
        Self::Add,
        Self::Cancel,
        Self::Refresh,
        Self::Counter,
        Self::DeclineCounter,
    ];

    /// Valeur iCalendar (`REQUEST`…), aussi code stable du stockage.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Publish => "PUBLISH",
            Self::Request => "REQUEST",
            Self::Reply => "REPLY",
            Self::Add => "ADD",
            Self::Cancel => "CANCEL",
            Self::Refresh => "REFRESH",
            Self::Counter => "COUNTER",
            Self::DeclineCounter => "DECLINECOUNTER",
        }
    }

    /// Méthode d'une valeur iCalendar, casse indifférente.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|m| m.as_str().eq_ignore_ascii_case(raw.trim()))
    }
}

/// Réponse d'un participant (`PARTSTAT`, RFC 5545 § 3.2.12).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PartStat {
    /// Pas encore répondu (valeur par défaut).
    #[default]
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
    Delegated,
}

impl PartStat {
    pub const ALL: [Self; 5] = [
        Self::NeedsAction,
        Self::Accepted,
        Self::Declined,
        Self::Tentative,
        Self::Delegated,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NeedsAction => "NEEDS-ACTION",
            Self::Accepted => "ACCEPTED",
            Self::Declined => "DECLINED",
            Self::Tentative => "TENTATIVE",
            Self::Delegated => "DELEGATED",
        }
    }

    /// Réponse d'une valeur iCalendar, casse indifférente ; une valeur
    /// inconnue (ou propre aux tâches) vaut `NEEDS-ACTION`, comme le veut
    /// RFC 5545 § 3.2.12.
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|p| p.as_str().eq_ignore_ascii_case(raw.trim()))
            .unwrap_or_default()
    }
}

/// Rôle d'un participant (`ROLE`, RFC 5545 § 3.2.16).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum AttendeeRole {
    /// Préside la réunion.
    Chair,
    /// Participation requise (valeur par défaut).
    #[default]
    Required,
    /// Participation facultative.
    Optional,
    /// Pour information seulement.
    NonParticipant,
}

impl AttendeeRole {
    pub const ALL: [Self; 4] = [
        Self::Chair,
        Self::Required,
        Self::Optional,
        Self::NonParticipant,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chair => "CHAIR",
            Self::Required => "REQ-PARTICIPANT",
            Self::Optional => "OPT-PARTICIPANT",
            Self::NonParticipant => "NON-PARTICIPANT",
        }
    }

    /// Rôle d'une valeur iCalendar, casse indifférente ; une valeur
    /// inconnue vaut `REQ-PARTICIPANT` (RFC 5545 § 3.2.16).
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|r| r.as_str().eq_ignore_ascii_case(raw.trim()))
            .unwrap_or_default()
    }
}

/// Statut d'un événement (`STATUS`, RFC 5545 § 3.8.1.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventStatus {
    /// Provisoire.
    Tentative,
    Confirmed,
    Cancelled,
}

impl EventStatus {
    pub const ALL: [Self; 3] = [Self::Tentative, Self::Confirmed, Self::Cancelled];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tentative => "TENTATIVE",
            Self::Confirmed => "CONFIRMED",
            Self::Cancelled => "CANCELLED",
        }
    }

    /// Statut d'une valeur iCalendar, casse indifférente ; `None` pour
    /// une valeur inconnue ou propre aux tâches et aux journaux.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|s| s.as_str().eq_ignore_ascii_case(raw.trim()))
    }
}

/// Paramètres d'un organisateur ou d'un participant que le modèle ne
/// connaît pas (`CUTYPE`, `SENT-BY`, `DELEGATED-TO`, `X-…`), gardés tels
/// quels par le traducteur iCalendar pour les réécrire : opaques pour le
/// domaine, qui n'en borne que la taille.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ParticipantParams(String);

impl ParticipantParams {
    /// Au plus [`MAX_PARTICIPANT_PARAMS_BYTES`] octets.
    pub fn new(raw: String) -> Result<Self, EventError> {
        if raw.len() > MAX_PARTICIPANT_PARAMS_BYTES {
            return Err(EventError::OpaqueTooLarge);
        }
        Ok(Self(raw))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Organisateur d'un événement (`ORGANIZER`), désigné par son adresse.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Organizer {
    pub address: EmailAddress,
    /// Nom affiché (`CN`) ; vide s'il n'y en a pas.
    pub name: String,
    pub params: ParticipantParams,
}

impl Organizer {
    #[must_use]
    pub fn new(address: EmailAddress) -> Self {
        Self {
            address,
            name: String::new(),
            params: ParticipantParams::default(),
        }
    }
}

/// Participant d'un événement (`ATTENDEE`), désigné par son adresse.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Attendee {
    pub address: EmailAddress,
    /// Nom affiché (`CN`) ; vide s'il n'y en a pas.
    pub name: String,
    pub role: AttendeeRole,
    pub partstat: PartStat,
    /// L'organisateur attend une réponse (`RSVP=TRUE`).
    pub rsvp: bool,
    pub params: ParticipantParams,
}

impl Attendee {
    /// Participant requis, sans réponse ni nom.
    #[must_use]
    pub fn new(address: EmailAddress) -> Self {
        Self {
            address,
            name: String::new(),
            role: AttendeeRole::Required,
            partstat: PartStat::NeedsAction,
            rsvp: false,
            params: ParticipantParams::default(),
        }
    }
}

/// Marque d'un événement reçu par invitation, propre au poste (jamais
/// écrite en iCalendar) : l'utilisateur y répond, sous l'adresse
/// `invited_as` s'il figure parmi les participants (sinon, invité par
/// une liste de diffusion par exemple : sans réponse enregistrée).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ReceivedInvitation {
    pub invited_as: Option<EmailAddress>,
    /// Dernier autre horaire proposé par l'utilisateur à l'organisateur
    /// ([`super::proposal`]), et son refus éventuel.
    pub counter: Option<SentCounter>,
}

impl ReceivedInvitation {
    /// Invitation reçue sous l'adresse `invited_as`, sans proposition.
    #[must_use]
    pub const fn new(invited_as: Option<EmailAddress>) -> Self {
        Self {
            invited_as,
            counter: None,
        }
    }
}

/// Même adresse, casse indifférente : les fournisseurs ignorent la casse
/// de la partie locale, et un organisateur l'écrit souvent autrement que
/// l'expéditeur.
#[must_use]
pub fn same_address(a: &EmailAddress, b: &EmailAddress) -> bool {
    a.to_string().to_lowercase() == b.to_string().to_lowercase()
}

/// L'utilisateur parmi les participants : le premier dont l'adresse est
/// l'une de `own` (adresses du compte).
#[must_use]
pub fn own_attendee<'a>(attendees: &'a [Attendee], own: &[EmailAddress]) -> Option<&'a Attendee> {
    attendees
        .iter()
        .find(|a| own.iter().any(|o| same_address(&a.address, o)))
}

/// Confiance dans l'organisateur annoncé d'une invitation reçue, d'après
/// l'expéditeur du message et son authentification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrganizerCheck {
    /// L'expéditeur est l'organisateur, attesté par le serveur du compte.
    Authenticated,
    /// L'expéditeur est l'organisateur, sans attestation (le cas courant
    /// d'un serveur qui n'en pose pas).
    Unverified,
    /// L'expéditeur n'est pas l'organisateur annoncé (ou il n'y en a
    /// pas) : invitation transférée, envoyée pour quelqu'un d'autre, ou
    /// usurpation. À signaler.
    Mismatch,
    /// Le serveur du compte a constaté que l'expéditeur est falsifié. À
    /// signaler.
    Forged,
}

impl OrganizerCheck {
    /// L'invitation doit être signalée à l'utilisateur comme douteuse.
    #[must_use]
    pub const fn warns(self) -> bool {
        matches!(self, Self::Mismatch | Self::Forged)
    }
}

/// Vérifie l'organisateur `organizer` d'une invitation reçue de `from`
/// (expéditeurs du message), d'authentification `auth` : expéditeur
/// falsifié d'abord (`Forged`), puis un seul expéditeur dont l'adresse est
/// celle de l'organisateur (sinon `Mismatch`), attesté (`Authenticated`)
/// ou non (`Unverified`).
#[must_use]
pub fn check_organizer(
    organizer: Option<&Organizer>,
    from: &[Correspondent],
    auth: SenderAuth,
) -> OrganizerCheck {
    if auth == SenderAuth::Fail {
        return OrganizerCheck::Forged;
    }
    let [from] = from else {
        return OrganizerCheck::Mismatch;
    };
    let (Some(organizer), Ok(sender)) = (organizer, EmailAddress::parse(&from.address)) else {
        return OrganizerCheck::Mismatch;
    };
    if !same_address(&organizer.address, &sender) {
        return OrganizerCheck::Mismatch;
    }
    match auth {
        SenderAuth::Pass => OrganizerCheck::Authenticated,
        SenderAuth::Fail | SenderAuth::Unknown => OrganizerCheck::Unverified,
    }
}

/// Message iTIP refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ItipError {
    /// Fichier iCalendar sans `METHOD` : une simple pièce jointe.
    #[error("iCalendar sans METHOD")]
    NoMethod,
    /// Aucun événement valide.
    #[error("invitation sans événement")]
    NoEvent,
    /// Plusieurs `UID` : RFC 5546 § 1.4 n'en admet qu'un par message.
    #[error("invitation de plusieurs événements")]
    SeveralEvents,
}

/// Message iTIP reçu : une méthode et un seul objet d'agenda (un
/// événement, ou une série et ses occurrences modifiées).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItipMessage {
    method: Method,
    object: CalendarObject,
}

impl ItipMessage {
    /// Message iTIP d'un fichier iCalendar lu : une méthode, exactement
    /// un objet.
    pub fn new(decoded: DecodedCalendar) -> Result<Self, ItipError> {
        let method = decoded.method.ok_or(ItipError::NoMethod)?;
        let mut objects = decoded.objects.into_iter();
        let object = objects.next().ok_or(ItipError::NoEvent)?;
        if objects.next().is_some() {
            return Err(ItipError::SeveralEvents);
        }
        Ok(Self { method, object })
    }

    #[must_use]
    pub const fn method(&self) -> Method {
        self.method
    }

    #[must_use]
    pub const fn object(&self) -> &CalendarObject {
        &self.object
    }

    #[must_use]
    pub fn into_object(self) -> CalendarObject {
        self.object
    }

    #[must_use]
    pub fn uid(&self) -> &str {
        self.object.uid()
    }

    /// Événement qui décrit l'invitation : la série, sinon la première
    /// occurrence modifiée (toujours présent dans un objet validé).
    #[must_use]
    pub fn main_event(&self) -> Option<&Event> {
        main_event(&self.object)
    }
}

/// Événement qui décrit un objet : la série, sinon la première
/// occurrence modifiée (toujours présent dans un objet validé).
#[must_use]
pub fn main_event(object: &CalendarObject) -> Option<&Event> {
    object.master().or_else(|| object.overrides().first())
}

/// Identification d'une invitation reçue, telle que gardée avec son
/// message : méthode, `UID` et texte iCalendar d'origine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawInvitation {
    method: Method,
    uid: String,
    icalendar: Vec<u8>,
}

/// Invitation brute refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RawInvitationError {
    #[error("invitation de plus de {MAX_INVITATION_BYTES} octets")]
    TooLarge,
    #[error("UID d'invitation invalide")]
    InvalidUid,
}

impl RawInvitation {
    /// Invitation de méthode `method`, d'objet `uid`, de texte
    /// `icalendar` (au plus [`MAX_INVITATION_BYTES`] octets).
    pub fn new(method: Method, uid: &str, icalendar: Vec<u8>) -> Result<Self, RawInvitationError> {
        if icalendar.len() > MAX_INVITATION_BYTES {
            return Err(RawInvitationError::TooLarge);
        }
        if super::event::check_uid(uid).is_err() || uid.chars().count() > MAX_EVENT_UID_CHARS {
            return Err(RawInvitationError::InvalidUid);
        }
        Ok(Self {
            method,
            uid: uid.to_owned(),
            icalendar,
        })
    }

    #[must_use]
    pub const fn method(&self) -> Method {
        self.method
    }

    #[must_use]
    pub fn uid(&self) -> &str {
        &self.uid
    }

    #[must_use]
    pub fn icalendar(&self) -> &[u8] {
        &self.icalendar
    }
}

/// Effet d'une invitation reçue sur l'agenda du compte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvitationEffect {
    /// Ajouter l'événement, en attente de réponse, à l'agenda principal
    /// du compte.
    Add(Box<CalendarObject>),
    /// Remplacer l'objet de l'agenda par sa version mise à jour ou
    /// annulée.
    Replace(Box<CalendarObject>),
    /// Rien à faire (déjà dans l'agenda, ou méthode pas encore traitée).
    Nothing,
}

/// Effet de l'invitation `message` sur un agenda où l'objet de même
/// `UID` est `existing`, reçue dans les conditions `reception` :
/// - `REQUEST` d'un événement absent de l'agenda : ajouté, marqué reçu
///   ([`ReceivedInvitation`], sous l'adresse de l'utilisateur parmi les
///   participants) et lié au mail, donc en attente de réponse ; sauf si
///   l'invitation n'entre pas d'elle-même dans l'agenda
///   ([`added_on_receipt`]) ou si une version plus ancienne a déjà été
///   reçue (l'utilisateur l'a retiré de l'agenda) : la carte du message
///   propose alors de l'ajouter ;
/// - `REQUEST` plus récent que l'agenda, de l'organisateur connu :
///   l'événement est mis à jour ([`updates::updated`]) ;
/// - `CANCEL` pas plus ancien que l'agenda, de l'organisateur connu :
///   l'événement (ou l'occurrence) est marqué annulé
///   ([`updates::cancelled`]) ; le retirer est proposé sur la carte ;
/// - `DECLINECOUNTER` de l'organisateur connu : l'autre horaire proposé
///   par l'utilisateur est marqué refusé
///   ([`super::proposal::counter_declined`]) ;
/// - sinon : rien (version plus ancienne ou déjà appliquée, organisateur
///   inconnu ou douteux, autre méthode) ; et jamais rien pour une
///   réunion de l'utilisateur ([`updates::organized_by_own`]) : seul
///   l'utilisateur la modifie.
#[must_use]
pub fn effect_of(
    message: &ItipMessage,
    existing: Option<&CalendarObject>,
    reception: &Reception<'_>,
) -> InvitationEffect {
    use updates::{Freshness, cancelled, freshness, from_known_organizer, updated};
    let Reception {
        own,
        link,
        mailbox,
        organizer,
        history,
    } = *reception;
    if matches!(
        message.method(),
        Method::Request | Method::Cancel | Method::DeclineCounter
    ) && updates::organized_by_own(message, existing, own)
    {
        return InvitationEffect::Nothing;
    }
    match (message.method(), existing) {
        (Method::Request, None) => {
            if !added_on_receipt(organizer, mailbox)
                || updates::older_version_known(message, history)
            {
                return InvitationEffect::Nothing;
            }
            match received_object(message.object(), own, link) {
                Some(object) => InvitationEffect::Add(Box::new(object)),
                None => InvitationEffect::Nothing,
            }
        }
        (Method::Request, Some(existing))
            if from_known_organizer(message, existing, organizer)
                && freshness(message.object(), existing) == Freshness::Newer =>
        {
            replacement(updated(existing, message, own, link), existing)
        }
        (Method::Cancel, Some(existing))
            if from_known_organizer(message, existing, organizer)
                && freshness(message.object(), existing) != Freshness::Older =>
        {
            replacement(cancelled(existing, message, own, link), existing)
        }
        (Method::DeclineCounter, Some(existing)) => replacement(
            super::proposal::counter_declined(existing, message, organizer),
            existing,
        ),
        _ => InvitationEffect::Nothing,
    }
}

/// Une invitation nouvelle, d'organisateur vérifié `organizer`, reçue
/// dans une boîte de rôle `mailbox`, entre d'elle-même dans l'agenda (en
/// attente de réponse) : son organisateur n'est pas douteux, et le
/// message n'est rangé ni dans les indésirables, ni dans la corbeille, ni
/// dans les envoyés. Sinon, l'utilisateur l'ajoute lui-même depuis la
/// carte du message, s'il le veut : un inconnu ne remplit pas l'agenda
/// (et ses rappels) d'un simple envoi.
#[must_use]
pub const fn added_on_receipt(organizer: OrganizerCheck, mailbox: MailboxRole) -> bool {
    !organizer.warns()
        && !matches!(
            mailbox,
            MailboxRole::Junk | MailboxRole::Trash | MailboxRole::Sent
        )
}

/// Remplacer `existing` par `object`, s'il en diffère.
fn replacement(object: Option<CalendarObject>, existing: &CalendarObject) -> InvitationEffect {
    match object {
        Some(object) if object != *existing => InvitationEffect::Replace(Box::new(object)),
        _ => InvitationEffect::Nothing,
    }
}

/// L'objet reçu, chaque événement marqué reçu par le compte d'adresses
/// `own` et lié au mail `link`.
#[must_use]
pub fn received_object(
    object: &CalendarObject,
    own: &[EmailAddress],
    link: Option<&MailLink>,
) -> Option<CalendarObject> {
    let mark = |event: &Event| updates::mark(event, own, link);
    CalendarObject::new(
        object.master().map(mark),
        object.overrides().iter().map(mark).collect(),
    )
    .ok()
}

/// L'objet sans ses marques propres au poste (lien vers un mail,
/// invitation reçue), tel qu'il se partage (export, message iTIP).
#[must_use]
pub fn without_local_marks(object: &CalendarObject) -> CalendarObject {
    object.without_local_marks()
}

/// Créneau d'une occurrence : début et fin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub start: Instant,
    pub end: Instant,
}

impl Slot {
    /// Les deux créneaux se recoupent (un créneau de durée nulle recoupe
    /// celui qui le contient strictement).
    #[must_use]
    pub fn overlaps(self, other: Self) -> bool {
        let (a_end, b_end) = (self.end.max(self.start), other.end.max(other.start));
        if self.start == a_end {
            return other.start < self.start && self.start < b_end;
        }
        if other.start == b_end {
            return self.start < other.start && other.start < a_end;
        }
        self.start < b_end && other.start < a_end
    }
}

/// Un autre événement de l'agenda, au créneau `slot`, entre en conflit
/// avec l'invitation `uid` au créneau `invited` : autre `UID`, créneaux
/// qui se recoupent, et l'autre occupe le créneau (ni libre, ni annulé,
/// ni une invitation refusée).
#[must_use]
pub fn conflicts(uid: &str, invited: Slot, other: &Event, slot: Slot) -> bool {
    let input = other.input();
    other.uid() != uid
        && input.transparency == super::event::Transparency::Busy
        && input.status != Some(EventStatus::Cancelled)
        && other.invitation_state() != Some(PartStat::Declined)
        && invited.overlaps(slot)
}

#[cfg(test)]
mod tests;
