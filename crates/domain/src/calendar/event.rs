//! Événement validé (VEVENT, RFC 5545 § 3.6.1), calqué sur iCalendar
//! (ADR-018).
//!
//! Un événement commence et finit en date seule (journée entière), en
//! heure flottante (la même heure murale partout) ou à une heure UTC ou
//! d'un fuseau IANA. Il garde son `UID`, sa `SEQUENCE`, sa règle de
//! récurrence, ses `RDATE` et `EXDATE`, son `RECURRENCE-ID` s'il remplace
//! une occurrence d'une série, son lien de visioconférence (`CONFERENCE`,
//! RFC 7986), son adresse (`URL`), sa disponibilité (`TRANSP`), et les
//! propriétés qu'il ne connaît pas, en données opaques réécrites telles
//! quelles.

use super::itip::{
    Attendee, EventStatus, MAX_ATTENDEES, MAX_PARTICIPANT_NAME_CHARS, Organizer,
    PARTICIPANT_NAME_FORBIDDEN, PartStat, ReceivedInvitation, same_address,
};
use super::mail_link::MailLink;
use super::recurrence::{RecurrenceEnd, RecurrenceRule};
use super::reminder::{MAX_REMINDERS_PER_EVENT, Reminder};
use super::time::{Date, DateTime, Instant, TimeZoneId};
use super::zone::{TimeZoneError, zoned_instant};
use crate::connection::is_format_char;
use crate::ports::TimeZones;

mod changes;

/// Longueur maximale d'un `UID`, en caractères.
pub const MAX_EVENT_UID_CHARS: usize = 1000;
/// Longueur maximale d'un titre, en caractères.
pub const MAX_EVENT_TITLE_CHARS: usize = 1000;
/// Longueur maximale d'un lieu, en caractères.
pub const MAX_EVENT_LOCATION_CHARS: usize = 1000;
/// Longueur maximale d'une description, en caractères.
pub const MAX_EVENT_DESCRIPTION_CHARS: usize = 100_000;
/// Longueur maximale d'un commentaire (`COMMENT`), en caractères.
pub const MAX_EVENT_COMMENT_CHARS: usize = 10_000;
/// Longueur maximale d'un lien (visioconférence, adresse), en caractères.
pub const MAX_EVENT_LINK_CHARS: usize = 2048;
/// Dates ajoutées (`RDATE`) ou retirées (`EXDATE`) au plus, chacune.
pub const MAX_EVENT_EXCEPTIONS: usize = 1000;
/// Durée maximale d'un événement, en jours (une dizaine d'années).
pub const MAX_EVENT_DURATION_DAYS: u32 = 3660;
/// Taille maximale des propriétés inconnues conservées, en octets.
pub const MAX_OPAQUE_PROPERTIES_BYTES: usize = 1 << 20;

/// Début, fin ou date d'exception d'un événement.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EventTime {
    /// Journée entière (valeur `DATE`).
    Date(Date),
    /// Heure flottante : la même heure murale quel que soit le fuseau.
    Floating(DateTime),
    /// Heure UTC (suffixe `Z`).
    Utc(DateTime),
    /// Heure murale d'un fuseau IANA (`TZID`).
    Zoned { local: DateTime, zone: TimeZoneId },
}

/// Forme d'un [`EventTime`], qui doit être la même pour le début, la fin
/// et les exceptions d'un événement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeKind {
    AllDay,
    Floating,
    /// Heure UTC ou d'un fuseau : un instant précis.
    Fixed,
}

impl EventTime {
    #[must_use]
    pub const fn kind(&self) -> TimeKind {
        match self {
            Self::Date(_) => TimeKind::AllDay,
            Self::Floating(_) => TimeKind::Floating,
            Self::Utc(_) | Self::Zoned { .. } => TimeKind::Fixed,
        }
    }

    /// Fuseau de cette heure, s'il en a un.
    #[must_use]
    pub const fn zone(&self) -> Option<&TimeZoneId> {
        match self {
            Self::Zoned { zone, .. } => Some(zone),
            _ => None,
        }
    }

    /// Instant de cette heure. Une date seule est lue à minuit et une
    /// heure flottante telle quelle dans `floating_zone` (le fuseau de
    /// l'utilisateur) ; une heure dans un trou ou en double suit RFC 5545
    /// (§ 3.3.5).
    pub fn instant(
        &self,
        floating_zone: &TimeZoneId,
        zones: &impl TimeZones,
    ) -> Result<Instant, TimeZoneError> {
        match self {
            Self::Date(date) => zoned_instant(
                zones,
                floating_zone,
                DateTime::new(*date, super::time::Time::MIDNIGHT),
            ),
            Self::Floating(local) => zoned_instant(zones, floating_zone, *local),
            Self::Utc(utc) => Ok(Instant::from_utc(*utc)),
            Self::Zoned { local, zone } => zoned_instant(zones, zone, *local),
        }
    }
}

/// Durée d'un événement (`DURATION`) : des jours nominaux, qui gardent
/// l'heure murale à travers un changement d'heure, puis des secondes
/// exactes (RFC 5545 § 3.3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EventDuration {
    days: u32,
    seconds: u32,
}

impl EventDuration {
    /// Durée validée : au plus [`MAX_EVENT_DURATION_DAYS`] jours au total.
    pub fn new(days: u32, seconds: u32) -> Result<Self, EventError> {
        let total = u64::from(days) * 86_400 + u64::from(seconds);
        if total > u64::from(MAX_EVENT_DURATION_DAYS) * 86_400 {
            return Err(EventError::DurationTooLong);
        }
        Ok(Self { days, seconds })
    }

    #[must_use]
    pub const fn days(self) -> u32 {
        self.days
    }

    #[must_use]
    pub const fn seconds(self) -> u32 {
        self.seconds
    }
}

/// Fin d'un événement : une date ou une heure (`DTEND`), ou une durée.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EventEnd {
    At(EventTime),
    Duration(EventDuration),
}

/// Propriétés et sous-composants (rappels compris, tant qu'ils ne sont pas
/// interprétés) qu'un événement ne connaît pas, gardés tels quels par le
/// traducteur iCalendar pour les réécrire : opaques pour le domaine, qui
/// n'en borne que la taille.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct OpaqueProperties(String);

impl OpaqueProperties {
    /// Au plus [`MAX_OPAQUE_PROPERTIES_BYTES`] octets.
    pub fn new(raw: String) -> Result<Self, EventError> {
        if raw.len() > MAX_OPAQUE_PROPERTIES_BYTES {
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

    /// Les mêmes propriétés sans leurs rappels (`VALARM`) : chaque ligne
    /// de `BEGIN:VALARM` à son `END:` (casse indifférente, sous-composants
    /// compris) est retirée. Une ligne repliée (qui commence par une
    /// espace) continue la précédente : elle n'ouvre ni ne ferme rien.
    #[must_use]
    pub fn without_alarms(&self) -> Self {
        let starts = |line: &str, prefix: &str| {
            line.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        };
        let mut kept = String::with_capacity(self.0.len());
        let mut depth = 0_usize;
        for line in self.0.split_inclusive('\n') {
            let content = line.trim_end_matches(['\r', '\n']);
            if depth == 0 {
                if content.eq_ignore_ascii_case("BEGIN:VALARM") {
                    depth = 1;
                } else {
                    kept.push_str(line);
                }
            } else if starts(content, "BEGIN:") {
                depth += 1;
            } else if starts(content, "END:") {
                depth -= 1;
            }
        }
        Self(kept)
    }
}

/// Disponibilité pendant l'événement (`TRANSP`, RFC 5545 § 3.8.2.7).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Transparency {
    /// Occupé (`OPAQUE`, valeur par défaut).
    #[default]
    Busy,
    /// Libre (`TRANSPARENT`) : n'occupe pas le créneau.
    Free,
}

/// Champ texte d'un événement, pour situer une erreur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventField {
    Uid,
    Title,
    Location,
    Description,
    /// Lien de visioconférence (`CONFERENCE`).
    Conference,
    /// Adresse de l'événement (`URL`).
    Url,
    /// Nom d'un organisateur ou d'un participant (`CN`).
    ParticipantName,
    /// Commentaire (`COMMENT`).
    Comment,
}

/// Événement refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EventError {
    #[error("événement sans UID")]
    NoUid,
    #[error("champ {0:?} trop long")]
    TooLong(EventField),
    #[error("champ {0:?} avec un caractère de contrôle")]
    InvalidCharacter(EventField),
    #[error("fin avant le début")]
    EndBeforeStart,
    #[error("fin d'une autre forme que le début")]
    EndKindMismatch,
    #[error("durée d'une journée entière en jours seulement, au moins un")]
    AllDayDuration,
    #[error("durée de plus de {MAX_EVENT_DURATION_DAYS} jours")]
    DurationTooLong,
    #[error("fuseau inconnu")]
    UnknownTimeZone,
    #[error("heure hors des années 1 à 9999")]
    OutOfRange,
    #[error("règle à l'heure ou plus fréquente que le jour pour une journée entière")]
    RuleNotAllDay,
    #[error("fin de série (UNTIL) d'une autre forme que le début")]
    UntilKindMismatch,
    #[error("date d'exception d'une autre forme que le début")]
    ExceptionKindMismatch,
    #[error("plus de {MAX_EVENT_EXCEPTIONS} dates d'exception")]
    TooManyExceptions,
    #[error("occurrence modifiée avec sa propre récurrence")]
    RecurringOverride,
    #[error("propriétés inconnues trop volumineuses")]
    OpaqueTooLarge,
    #[error("plus de {MAX_REMINDERS_PER_EVENT} rappels")]
    TooManyReminders,
    #[error("plus de {MAX_ATTENDEES} participants")]
    TooManyAttendees,
    /// L'adresse sous laquelle l'utilisateur est invité n'est pas celle
    /// d'un participant.
    #[error("invité absent des participants")]
    UnknownInvitee,
}

impl From<TimeZoneError> for EventError {
    fn from(error: TimeZoneError) -> Self {
        match error {
            TimeZoneError::UnknownZone => Self::UnknownTimeZone,
            TimeZoneError::OutOfRange => Self::OutOfRange,
        }
    }
}

/// Événement saisi ou lu, non validé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventInput {
    pub uid: String,
    pub sequence: u32,
    /// Horodatage de cette version (`DTSTAMP`, UTC), tel que reçu : avec
    /// `sequence`, il ordonne les versions d'une invitation (RFC 5546
    /// § 2.1.5). Lu seulement : le texte d'origine reste parmi les
    /// propriétés inconnues, d'où il est réécrit.
    pub stamp: Option<Instant>,
    pub start: EventTime,
    /// Sans fin : un jour pour une journée entière, une durée nulle sinon.
    pub end: Option<EventEnd>,
    pub title: String,
    pub location: String,
    pub description: String,
    /// Lien de visioconférence (`CONFERENCE`, RFC 7986), tel que reçu ;
    /// vide s'il n'y en a pas. Son ouverture repasse par
    /// [`crate::reading::ExternalLink`].
    pub conference: String,
    /// Adresse de l'événement (`URL`), telle que reçue ; vide sinon.
    pub url: String,
    pub transparency: Transparency,
    pub rule: Option<RecurrenceRule>,
    pub rdates: Vec<EventTime>,
    pub exdates: Vec<EventTime>,
    /// Occurrence de la série remplacée par cet événement.
    pub recurrence_id: Option<EventTime>,
    /// Mail d'où l'événement a été créé, à rouvrir depuis sa fiche.
    pub mail_link: Option<MailLink>,
    /// Rappels affichés (`VALARM` `ACTION:DISPLAY`) ; les autres rappels
    /// (courriel, son) restent dans `extra`.
    pub reminders: Vec<Reminder>,
    /// Statut (`STATUS`) ; absent s'il n'est pas donné.
    pub status: Option<EventStatus>,
    /// Organisateur (`ORGANIZER`) d'une réunion.
    pub organizer: Option<Organizer>,
    /// Participants (`ATTENDEE`), au plus [`MAX_ATTENDEES`].
    pub attendees: Vec<Attendee>,
    /// Marque d'un événement reçu par invitation, propre au poste.
    pub invitation: Option<ReceivedInvitation>,
    /// Commentaire (`COMMENT`, le premier) : le mot d'une réponse ou d'une
    /// proposition d'horaire (iTIP) ; vide s'il n'y en a pas. Les suivants
    /// restent dans `extra`.
    pub comment: String,
    pub extra: OpaqueProperties,
}

impl EventInput {
    /// Événement `uid` commençant à `start`, sans fin, texte, récurrence
    /// ni propriété inconnue.
    #[must_use]
    pub fn new(uid: impl Into<String>, start: EventTime) -> Self {
        Self {
            uid: uid.into(),
            sequence: 0,
            stamp: None,
            start,
            end: None,
            title: String::new(),
            location: String::new(),
            description: String::new(),
            conference: String::new(),
            url: String::new(),
            transparency: Transparency::Busy,
            rule: None,
            rdates: Vec::new(),
            exdates: Vec::new(),
            recurrence_id: None,
            mail_link: None,
            reminders: Vec::new(),
            status: None,
            organizer: None,
            attendees: Vec::new(),
            invitation: None,
            comment: String::new(),
            extra: OpaqueProperties::default(),
        }
    }
}

/// Événement validé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event(EventInput);

impl Event {
    /// Événement validé :
    /// - `UID` non vide, sans caractère de contrôle ; titre et lieu sans
    ///   caractère de contrôle, description sans autre que saut de ligne
    ///   et tabulation ; liens (visioconférence, adresse) sans caractère
    ///   de contrôle ; aucun texte avec un caractère de mise en forme
    ///   invisible ou bidirectionnel, hormis un liant (U+200C, U+200D)
    ///   entre deux caractères visibles ; longueurs bornées ;
    /// - fin de la même forme que le début (journée entière, flottante,
    ///   UTC ou fuseau), pas avant lui ; une journée entière finit au plus
    ///   tôt le lendemain, sa durée est en jours ;
    /// - fuseaux connus du port `zones` ;
    /// - règle sans heure fixée ni fréquence sous le jour pour une journée
    ///   entière ; `UNTIL` en date pour une journée entière, flottant pour
    ///   un début flottant, UTC sinon ; `RDATE`, `EXDATE` et
    ///   `RECURRENCE-ID` de la forme du début, au plus
    ///   [`MAX_EVENT_EXCEPTIONS`] de chaque ;
    /// - au plus [`MAX_REMINDERS_PER_EVENT`] rappels ;
    /// - une occurrence modifiée (`RECURRENCE-ID`) n'a ni règle, ni
    ///   `RDATE`, ni `EXDATE`.
    pub fn new(input: EventInput, zones: &impl TimeZones) -> Result<Self, EventError> {
        Self::validate(input, Some(zones))
    }

    /// Événement relu par un adaptateur de stockage, et seulement pour
    /// cela (toute saisie passe par [`Self::new`]) : mêmes règles que
    /// `new`, sans consulter les fuseaux. Un fuseau retiré de la base
    /// depuis l'écriture ne rend pas l'événement illisible (son
    /// développement le signale) ; une fin à l'heure d'un fuseau n'est
    /// comparée au début que si les deux sont en UTC.
    pub fn from_stored(input: EventInput) -> Result<Self, EventError> {
        Self::validate(input, None::<&NoZones>)
    }

    fn validate<Z: TimeZones>(input: EventInput, zones: Option<&Z>) -> Result<Self, EventError> {
        check_uid(&input.uid)?;
        check_text(
            EventField::Title,
            &input.title,
            MAX_EVENT_TITLE_CHARS,
            false,
        )?;
        check_text(
            EventField::Location,
            &input.location,
            MAX_EVENT_LOCATION_CHARS,
            false,
        )?;
        check_text(
            EventField::Description,
            &input.description,
            MAX_EVENT_DESCRIPTION_CHARS,
            true,
        )?;
        check_text(
            EventField::Conference,
            &input.conference,
            MAX_EVENT_LINK_CHARS,
            false,
        )?;
        check_text(EventField::Url, &input.url, MAX_EVENT_LINK_CHARS, false)?;
        check_text(
            EventField::Comment,
            &input.comment,
            MAX_EVENT_COMMENT_CHARS,
            true,
        )?;

        let kind = input.start.kind();
        check_known_zone(&input.start, zones)?;
        check_end(&input, zones)?;

        if input.recurrence_id.is_some()
            && (input.rule.is_some() || !input.rdates.is_empty() || !input.exdates.is_empty())
        {
            return Err(EventError::RecurringOverride);
        }
        if let Some(rule) = &input.rule {
            check_rule_fits(rule, &input.start)?;
        }
        if input.rdates.len() > MAX_EVENT_EXCEPTIONS || input.exdates.len() > MAX_EVENT_EXCEPTIONS {
            return Err(EventError::TooManyExceptions);
        }
        if input.reminders.len() > MAX_REMINDERS_PER_EVENT {
            return Err(EventError::TooManyReminders);
        }
        check_participants(&input)?;
        for time in input
            .rdates
            .iter()
            .chain(&input.exdates)
            .chain(&input.recurrence_id)
        {
            if time.kind() != kind {
                return Err(EventError::ExceptionKindMismatch);
            }
            check_known_zone(time, zones)?;
        }
        Ok(Self(input))
    }

    #[must_use]
    pub const fn input(&self) -> &EventInput {
        &self.0
    }

    #[must_use]
    pub fn into_input(self) -> EventInput {
        self.0
    }

    /// Le même événement sans lien vers un mail (toujours valide : le lien
    /// n'entre dans aucune règle).
    #[must_use]
    pub fn without_mail_link(&self) -> Self {
        let mut input = self.0.clone();
        input.mail_link = None;
        Self(input)
    }

    /// Le même événement sans ses marques propres au poste (lien vers un
    /// mail, invitation reçue) : toujours valide, elles n'entrent dans
    /// aucune autre règle.
    #[must_use]
    pub fn without_local_marks(&self) -> Self {
        let mut input = self.0.clone();
        input.mail_link = None;
        input.invitation = None;
        Self(input)
    }

    /// Le même événement avec les marques propres au poste de `other` (lien
    /// vers un mail, invitation reçue) à la place des siennes : celles
    /// d'un événement de l'agenda remplacé par une nouvelle version. Une
    /// invitation garde l'adresse sous laquelle elle a été reçue seulement
    /// si elle reste celle d'un participant ([`Self::received`]).
    #[must_use]
    pub fn with_local_marks_of(&self, other: &Self) -> Self {
        let bare = self.without_local_marks();
        match &other.0.invitation {
            Some(invitation) => bare.received(invitation.clone(), other.0.mail_link.clone()),
            None => {
                let mut input = bare.0;
                input.mail_link.clone_from(&other.0.mail_link);
                Self(input)
            }
        }
    }

    #[must_use]
    pub fn uid(&self) -> &str {
        &self.0.uid
    }

    #[must_use]
    pub const fn start(&self) -> &EventTime {
        &self.0.start
    }

    #[must_use]
    pub const fn recurrence_id(&self) -> Option<&EventTime> {
        self.0.recurrence_id.as_ref()
    }

    /// Journée entière ?
    #[must_use]
    pub const fn is_all_day(&self) -> bool {
        matches!(self.0.start, EventTime::Date(_))
    }

    /// Série : une règle ou des dates ajoutées.
    #[must_use]
    pub fn is_recurring(&self) -> bool {
        self.0.rule.is_some() || !self.0.rdates.is_empty()
    }

    /// Le même événement marqué reçu par invitation (`invitation`) et lié
    /// au mail `link`. L'adresse `invitation.invited_as` doit être celle
    /// d'un participant, sinon elle est oubliée (l'événement reste
    /// valide).
    #[must_use]
    pub fn received(&self, mut invitation: ReceivedInvitation, link: Option<MailLink>) -> Self {
        let mut input = self.0.clone();
        if invitation.invited_as.as_ref().is_some_and(|own| {
            !input
                .attendees
                .iter()
                .any(|a| same_address(&a.address, own))
        }) {
            invitation.invited_as = None;
        }
        input.invitation = Some(invitation);
        input.mail_link = link;
        Self(input)
    }

    /// Réponse de l'utilisateur à un événement reçu par invitation :
    /// celle du participant sous l'adresse duquel il est invité, en
    /// attente (`NeedsAction`) s'il n'y figure pas ; `None` pour un
    /// événement qui n'est pas une invitation reçue.
    #[must_use]
    pub fn invitation_state(&self) -> Option<PartStat> {
        let invitation = self.0.invitation.as_ref()?;
        Some(
            invitation
                .invited_as
                .as_ref()
                .and_then(|own| {
                    self.0
                        .attendees
                        .iter()
                        .find(|a| same_address(&a.address, own))
                })
                .map_or(PartStat::NeedsAction, |a| a.partstat),
        )
    }

    /// Invitation reçue à laquelle l'utilisateur n'a pas encore répondu :
    /// affichée « en attente » dans l'agenda.
    #[must_use]
    pub fn is_pending_invitation(&self) -> bool {
        self.invitation_state() == Some(PartStat::NeedsAction)
    }
}

/// Au plus [`MAX_ATTENDEES`] participants ; noms d'organisateur et de
/// participants d'une ligne, bornés, sans guillemet ni circonflexe
/// ([`PARTICIPANT_NAME_FORBIDDEN`] ; un nom saisi ou reçu passe par
/// [`super::itip::participant_name`]) ; l'adresse d'invitation est celle
/// d'un participant.
fn check_participants(input: &EventInput) -> Result<(), EventError> {
    if input.attendees.len() > MAX_ATTENDEES {
        return Err(EventError::TooManyAttendees);
    }
    let names = input
        .organizer
        .iter()
        .map(|o| &o.name)
        .chain(input.attendees.iter().map(|a| &a.name));
    for name in names {
        check_text(
            EventField::ParticipantName,
            name,
            MAX_PARTICIPANT_NAME_CHARS,
            false,
        )?;
        if name.contains(PARTICIPANT_NAME_FORBIDDEN) {
            return Err(EventError::InvalidCharacter(EventField::ParticipantName));
        }
    }
    if let Some(own) = input
        .invitation
        .as_ref()
        .and_then(|i| i.invited_as.as_ref())
        && !input
            .attendees
            .iter()
            .any(|a| same_address(&a.address, own))
    {
        return Err(EventError::UnknownInvitee);
    }
    Ok(())
}

/// La règle `rule` s'applique-t-elle à une série qui commence à `start`
/// (début d'un événement, échéance d'une tâche) ? Sans heure fixée ni
/// fréquence sous le jour pour une journée entière (`RuleNotAllDay`) ;
/// `UNTIL` en date pour une journée entière, flottant pour un début
/// flottant, UTC sinon (`UntilKindMismatch`).
pub fn check_rule_fits(rule: &RecurrenceRule, start: &EventTime) -> Result<(), EventError> {
    let kind = start.kind();
    if kind == TimeKind::AllDay && rule.sets_time_of_day() {
        return Err(EventError::RuleNotAllDay);
    }
    if let RecurrenceEnd::Until(until) = rule.end() {
        let expected = match kind {
            TimeKind::AllDay => matches!(until, EventTime::Date(_)),
            TimeKind::Floating => matches!(until, EventTime::Floating(_)),
            TimeKind::Fixed => matches!(until, EventTime::Utc(_)),
        };
        if !expected {
            return Err(EventError::UntilKindMismatch);
        }
    }
    Ok(())
}

/// `UID` reçu pour désigner un événement (interface, commande) : celui
/// qu'accepte [`Event::new`].
pub fn check_uid(uid: &str) -> Result<(), EventError> {
    check_text(EventField::Uid, uid, MAX_EVENT_UID_CHARS, false)?;
    if uid.trim().is_empty() {
        return Err(EventError::NoUid);
    }
    Ok(())
}

/// Texte borné à `max_chars` caractères, sans caractère de contrôle (sauf
/// saut de ligne et tabulation si `multi_line`) ni caractère de mise en
/// forme invisible ou bidirectionnel (U+202E retourne le texte affiché),
/// hormis un liant entre deux caractères visibles ([`hidden_format`]).
fn check_text(
    field: EventField,
    text: &str,
    max_chars: usize,
    multi_line: bool,
) -> Result<(), EventError> {
    match text_fault(text, max_chars, multi_line) {
        None => Ok(()),
        Some(TextFault::TooLong) => Err(EventError::TooLong(field)),
        Some(TextFault::InvalidCharacter) => Err(EventError::InvalidCharacter(field)),
    }
}

/// Défaut d'un texte d'agenda ou de tâche ([`text_fault`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextFault {
    TooLong,
    InvalidCharacter,
}

/// Défaut du texte `text` selon les règles de [`check_text`] : plus de
/// `max_chars` caractères, ou un caractère refusé ; `None` s'il est
/// acceptable. Règle partagée par les textes des événements et des
/// tâches.
pub(crate) fn text_fault(text: &str, max_chars: usize, multi_line: bool) -> Option<TextFault> {
    if text.chars().count() > max_chars {
        return Some(TextFault::TooLong);
    }
    let allowed = |c: char| !c.is_control() || (multi_line && matches!(c, '\n' | '\t'));
    if text.chars().all(allowed) && !has_hidden_format(text) {
        None
    } else {
        Some(TextFault::InvalidCharacter)
    }
}

/// Liants de largeur nulle (U+200C antiliant, U+200D liant) : ils
/// s'écrivent dans les séquences d'émoji (famille, métiers), en persan,
/// en arabe et dans les écritures indiennes. Ils ne changent pas le sens
/// d'écriture et ne servent à rien hors d'un mot.
fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// Caractère qui s'affiche : ni blanc, ni contrôle, ni mise en forme.
fn is_visible(c: char) -> bool {
    !c.is_control() && !c.is_whitespace() && !is_format_char(c)
}

/// Positions des caractères de mise en forme à refuser ou retirer d'un
/// texte d'agenda : tous ceux de [`is_format_char`], sauf un liant placé
/// entre deux caractères visibles. Le courrier garde la règle stricte de
/// `is_format_char` (en-têtes, adresses, dossiers, identifiants) : seuls
/// les textes d'agenda, écrits et lus par une personne, ont besoin des
/// liants.
fn hidden_format(chars: &[char]) -> impl Iterator<Item = usize> + '_ {
    chars.iter().enumerate().filter_map(|(i, &c)| {
        let joined = is_joiner(c)
            && i > 0
            && chars.get(i - 1).is_some_and(|&p| is_visible(p))
            && chars.get(i + 1).is_some_and(|&n| is_visible(n));
        (is_format_char(c) && !joined).then_some(i)
    })
}

/// Le texte contient un caractère de mise en forme refusé dans l'agenda
/// (voir [`hidden_format`]).
pub(crate) fn has_hidden_format(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    hidden_format(&chars).next().is_some()
}

/// Texte sans les caractères de mise en forme refusés dans l'agenda.
fn strip_hidden_format(raw: &str) -> Vec<char> {
    let chars: Vec<char> = raw.chars().collect();
    let hidden: Vec<usize> = hidden_format(&chars).collect();
    chars
        .iter()
        .enumerate()
        .filter(|(i, _)| hidden.binary_search(i).is_err())
        .map(|(_, &c)| c)
        .collect()
}

/// Les `max_chars` premiers caractères, sans liant final que la coupe
/// aurait laissé isolé.
fn truncate(chars: impl Iterator<Item = char>, max_chars: usize) -> String {
    let mut out: String = chars.take(max_chars).collect();
    while out.ends_with(is_joiner) {
        out.pop();
    }
    out
}

/// Fuseaux jamais consultés : relecture d'un événement enregistré
/// ([`Event::from_stored`]).
pub(crate) struct NoZones;

impl TimeZones for NoZones {
    fn resolve(
        &self,
        _zone: &TimeZoneId,
        _local: DateTime,
    ) -> Result<super::zone::LocalResolution, TimeZoneError> {
        Err(TimeZoneError::UnknownZone)
    }

    fn to_local(
        &self,
        _zone: &TimeZoneId,
        _instant: Instant,
    ) -> Result<super::zone::LocalTime, TimeZoneError> {
        Err(TimeZoneError::UnknownZone)
    }
}

/// Le fuseau d'une heure, s'il en a un, est connu du port (sans port :
/// rien à vérifier).
fn check_known_zone<Z: TimeZones>(time: &EventTime, zones: Option<&Z>) -> Result<(), EventError> {
    if let (EventTime::Zoned { local, zone }, Some(zones)) = (time, zones) {
        zones.resolve(zone, *local)?;
    }
    Ok(())
}

/// Fin de la même forme que le début, pas avant lui (sans port de
/// fuseaux : comparée seulement en date, flottant ou UTC).
fn check_end<Z: TimeZones>(input: &EventInput, zones: Option<&Z>) -> Result<(), EventError> {
    let start = &input.start;
    let Some(end) = &input.end else {
        return Ok(());
    };
    let end = match end {
        EventEnd::Duration(duration) => {
            if start.kind() == TimeKind::AllDay && (duration.seconds() != 0 || duration.days() == 0)
            {
                return Err(EventError::AllDayDuration);
            }
            return Ok(());
        }
        EventEnd::At(end) => end,
    };
    if end.kind() != start.kind() {
        return Err(EventError::EndKindMismatch);
    }
    check_known_zone(end, zones)?;
    let in_order = match (start, end) {
        (EventTime::Date(start), EventTime::Date(end)) => end > start,
        (EventTime::Floating(start), EventTime::Floating(end)) => end >= start,
        (EventTime::Utc(start), EventTime::Utc(end)) => end >= start,
        _ => {
            let Some(zones) = zones else {
                return Ok(());
            };
            // Heures UTC ou de fuseaux : le fuseau flottant ne sert pas.
            let utc = TimeZoneId::utc();
            end.instant(&utc, zones)? >= start.instant(&utc, zones)?
        }
    };
    if in_order {
        Ok(())
    } else {
        Err(EventError::EndBeforeStart)
    }
}

/// Texte d'une ligne reçu d'un fichier, d'un serveur ou d'un mail, rendu
/// acceptable : caractères de contrôle remplacés par une espace,
/// caractères de mise en forme invisibles ou bidirectionnels retirés
/// (sauf un liant entre deux caractères visibles, voir
/// [`hidden_format`]), blancs de début et de fin retirés, tronqué à
/// `max_chars` caractères sans liant final.
#[must_use]
pub fn clean_single_line(raw: &str, max_chars: usize) -> String {
    let spaced: String = strip_hidden_format(raw)
        .into_iter()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    truncate(spaced.trim().chars(), max_chars)
}

/// Texte de plusieurs lignes reçu d'un fichier, d'un serveur ou d'un
/// mail, rendu acceptable : fins de ligne ramenées à `\n`, autres
/// caractères de contrôle que la tabulation et caractères de mise en
/// forme invisibles ou bidirectionnels retirés (sauf un liant entre deux
/// caractères visibles), tronqué à `max_chars` caractères sans liant
/// final.
#[must_use]
pub fn clean_multi_line(raw: &str, max_chars: usize) -> String {
    let lines = raw.replace("\r\n", "\n").replace('\r', "\n");
    truncate(
        strip_hidden_format(&lines)
            .into_iter()
            .filter(|&c| !c.is_control() || matches!(c, '\n' | '\t')),
        max_chars,
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;
    use crate::calendar::recurrence::{Frequency, RecurrenceRuleInput};
    use crate::calendar::time::{Time, UtcOffset};
    use crate::calendar::zone::{LocalResolution, LocalTime};

    /// Fuseaux d'essai à décalage fixe : Paris +1, New York -5, UTC ;
    /// tout autre est inconnu.
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct ZoneTable;

    impl ZoneTable {
        fn offset(zone: &TimeZoneId) -> Result<UtcOffset, TimeZoneError> {
            let hours = match zone.as_str() {
                "Europe/Paris" => 1,
                "America/New_York" => -5,
                "UTC" => 0,
                _ => return Err(TimeZoneError::UnknownZone),
            };
            Ok(UtcOffset::from_seconds(hours * 3600).unwrap())
        }
    }

    impl TimeZones for ZoneTable {
        fn resolve(
            &self,
            zone: &TimeZoneId,
            _local: DateTime,
        ) -> Result<LocalResolution, TimeZoneError> {
            Ok(LocalResolution::Unique(Self::offset(zone)?))
        }

        fn to_local(
            &self,
            zone: &TimeZoneId,
            instant: Instant,
        ) -> Result<LocalTime, TimeZoneError> {
            let offset = Self::offset(zone)?;
            let local = instant
                .to_utc()
                .add_seconds(i64::from(offset.seconds()))
                .ok_or(TimeZoneError::OutOfRange)?;
            Ok(LocalTime { local, offset })
        }
    }

    pub(crate) fn day(y: i32, m: u8, d: u8) -> Date {
        Date::new(y, m, d).unwrap()
    }

    pub(crate) fn wall(d: Date, h: u8, mi: u8) -> DateTime {
        DateTime::new(d, Time::new(h, mi, 0).unwrap())
    }

    pub(crate) fn paris(local: DateTime) -> EventTime {
        EventTime::Zoned {
            local,
            zone: TimeZoneId::new("Europe/Paris").unwrap(),
        }
    }

    pub(crate) fn new_york(local: DateTime) -> EventTime {
        EventTime::Zoned {
            local,
            zone: TimeZoneId::new("America/New_York").unwrap(),
        }
    }

    fn meeting() -> EventInput {
        let mut input = EventInput::new("uid-1@norelly", paris(wall(day(2025, 6, 2), 10, 0)));
        input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
        input.title = "Réunion".to_owned();
        input
    }

    fn all_day() -> EventInput {
        let mut input = EventInput::new("uid-2@norelly", EventTime::Date(day(2025, 6, 2)));
        input.end = Some(EventEnd::At(EventTime::Date(day(2025, 6, 3))));
        input
    }

    fn check(input: EventInput) -> Result<Event, EventError> {
        Event::new(input, &ZoneTable)
    }

    #[test]
    fn instant_selon_la_forme() {
        let floating_zone = TimeZoneId::new("Europe/Paris").unwrap();
        let utc = |d, h| Instant::from_utc(wall(d, h, 0));
        let at = |time: EventTime| time.instant(&floating_zone, &ZoneTable).unwrap();
        assert_eq!(
            at(EventTime::Date(day(2025, 6, 2))),
            utc(day(2025, 6, 1), 23)
        );
        assert_eq!(
            at(EventTime::Floating(wall(day(2025, 6, 2), 10, 0))),
            utc(day(2025, 6, 2), 9)
        );
        assert_eq!(
            at(EventTime::Utc(wall(day(2025, 6, 2), 10, 0))),
            utc(day(2025, 6, 2), 10)
        );
        assert_eq!(
            at(new_york(wall(day(2025, 6, 2), 10, 0))),
            utc(day(2025, 6, 2), 15)
        );
        let mars = EventTime::Zoned {
            local: wall(day(2025, 6, 2), 10, 0),
            zone: TimeZoneId::new("Mars/Olympus").unwrap(),
        };
        assert_eq!(
            mars.instant(&floating_zone, &ZoneTable),
            Err(TimeZoneError::UnknownZone)
        );
        assert_eq!(EventTime::Date(day(2025, 6, 2)).kind(), TimeKind::AllDay);
        assert_eq!(
            EventTime::Floating(wall(day(2025, 6, 2), 1, 0)).kind(),
            TimeKind::Floating
        );
        assert_eq!(
            EventTime::Utc(wall(day(2025, 6, 2), 1, 0)).kind(),
            TimeKind::Fixed
        );
        assert_eq!(
            new_york(wall(day(2025, 6, 2), 1, 0)).kind(),
            TimeKind::Fixed
        );
        assert_eq!(
            new_york(wall(day(2025, 6, 2), 1, 0))
                .zone()
                .map(TimeZoneId::as_str),
            Some("America/New_York")
        );
    }

    #[test]
    fn evenements_valides() {
        let event = check(meeting()).unwrap();
        assert_eq!(event.uid(), "uid-1@norelly");
        assert!(!event.is_all_day());
        assert!(!event.is_recurring());
        assert!(check(all_day()).unwrap().is_all_day());
        // Sans fin, ou d'une durée nulle.
        let mut open = meeting();
        open.end = None;
        assert!(check(open).is_ok());
        let mut zero = meeting();
        zero.end = Some(EventEnd::Duration(EventDuration::new(0, 0).unwrap()));
        assert!(check(zero).is_ok());
        // Fin dans un autre fuseau, après le début : 10 h à Paris (9 h
        // UTC), 5 h à New York (10 h UTC).
        let mut across = meeting();
        across.end = Some(EventEnd::At(new_york(wall(day(2025, 6, 2), 5, 0))));
        assert!(check(across).is_ok());
        let mut utc_end = meeting();
        utc_end.end = Some(EventEnd::At(EventTime::Utc(wall(day(2025, 6, 2), 9, 0))));
        assert!(check(utc_end).is_ok());
    }

    #[test]
    fn fin_avant_le_debut() {
        let mut before = meeting();
        before.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 9, 59))));
        assert_eq!(check(before), Err(EventError::EndBeforeStart));
        // 10 h à Paris (9 h UTC) contre 3 h à New York (8 h UTC).
        let mut across = meeting();
        across.end = Some(EventEnd::At(new_york(wall(day(2025, 6, 2), 3, 0))));
        assert_eq!(check(across), Err(EventError::EndBeforeStart));
        let mut same_day = all_day();
        same_day.end = Some(EventEnd::At(EventTime::Date(day(2025, 6, 2))));
        assert_eq!(check(same_day), Err(EventError::EndBeforeStart));
        let mut floating = EventInput::new("f", EventTime::Floating(wall(day(2025, 6, 2), 10, 0)));
        floating.end = Some(EventEnd::At(EventTime::Floating(wall(
            day(2025, 6, 2),
            9,
            0,
        ))));
        assert_eq!(check(floating), Err(EventError::EndBeforeStart));
    }

    #[test]
    fn fin_de_la_meme_forme() {
        let mut dated = meeting();
        dated.end = Some(EventEnd::At(EventTime::Date(day(2025, 6, 3))));
        assert_eq!(check(dated), Err(EventError::EndKindMismatch));
        let mut timed = all_day();
        timed.end = Some(EventEnd::At(paris(wall(day(2025, 6, 3), 0, 0))));
        assert_eq!(check(timed), Err(EventError::EndKindMismatch));
        let mut floating = meeting();
        floating.end = Some(EventEnd::At(EventTime::Floating(wall(
            day(2025, 6, 2),
            11,
            0,
        ))));
        assert_eq!(check(floating), Err(EventError::EndKindMismatch));
    }

    #[test]
    fn duree_d_une_journee_entiere() {
        let mut hours = all_day();
        hours.end = Some(EventEnd::Duration(EventDuration::new(1, 3600).unwrap()));
        assert_eq!(check(hours), Err(EventError::AllDayDuration));
        let mut zero = all_day();
        zero.end = Some(EventEnd::Duration(EventDuration::new(0, 0).unwrap()));
        assert_eq!(check(zero), Err(EventError::AllDayDuration));
        let mut week = all_day();
        week.end = Some(EventEnd::Duration(EventDuration::new(7, 0).unwrap()));
        assert!(check(week).is_ok());
        assert!(EventDuration::new(MAX_EVENT_DURATION_DAYS, 0).is_ok());
        assert_eq!(
            EventDuration::new(MAX_EVENT_DURATION_DAYS, 1),
            Err(EventError::DurationTooLong)
        );
        assert_eq!(
            EventDuration::new(0, MAX_EVENT_DURATION_DAYS * 86_400 + 1),
            Err(EventError::DurationTooLong)
        );
    }

    #[test]
    fn fuseau_inconnu_refuse() {
        let mars = TimeZoneId::new("Mars/Olympus").unwrap();
        let mut start = meeting();
        start.start = EventTime::Zoned {
            local: wall(day(2025, 6, 2), 10, 0),
            zone: mars.clone(),
        };
        start.end = None;
        assert_eq!(check(start), Err(EventError::UnknownTimeZone));
        let mut exdate = meeting();
        exdate.rule =
            Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily)).unwrap());
        exdate.exdates = vec![EventTime::Zoned {
            local: wall(day(2025, 6, 3), 10, 0),
            zone: mars,
        }];
        assert_eq!(check(exdate), Err(EventError::UnknownTimeZone));
    }

    #[test]
    fn textes_controles() {
        let mut empty = meeting();
        empty.uid = "  ".to_owned();
        assert_eq!(check(empty), Err(EventError::NoUid));
        let mut long = meeting();
        long.title = "a".repeat(MAX_EVENT_TITLE_CHARS + 1);
        assert_eq!(check(long), Err(EventError::TooLong(EventField::Title)));
        let mut at_max = meeting();
        at_max.title = "é".repeat(MAX_EVENT_TITLE_CHARS);
        assert!(check(at_max).is_ok());
        let mut uid = meeting();
        uid.uid = "a".repeat(MAX_EVENT_UID_CHARS + 1);
        assert_eq!(check(uid), Err(EventError::TooLong(EventField::Uid)));
        let mut place = meeting();
        place.location = "a".repeat(MAX_EVENT_LOCATION_CHARS + 1);
        assert_eq!(check(place), Err(EventError::TooLong(EventField::Location)));
        let mut text = meeting();
        text.description = "a".repeat(MAX_EVENT_DESCRIPTION_CHARS + 1);
        assert_eq!(
            check(text),
            Err(EventError::TooLong(EventField::Description))
        );
        let mut newline = meeting();
        newline.title = "Réunion\nfausse".to_owned();
        assert_eq!(
            check(newline),
            Err(EventError::InvalidCharacter(EventField::Title))
        );
        let mut place = meeting();
        place.location = "Salle\u{7}".to_owned();
        assert_eq!(
            check(place),
            Err(EventError::InvalidCharacter(EventField::Location))
        );
        let mut uid = meeting();
        uid.uid = "a\u{0}b".to_owned();
        assert_eq!(
            check(uid),
            Err(EventError::InvalidCharacter(EventField::Uid))
        );
        let mut lines = meeting();
        lines.description = "Ordre du jour :\n\t- budget".to_owned();
        assert!(check(lines).is_ok());
        let mut comment = meeting();
        comment.comment = "Plutôt jeudi ?\nMerci".to_owned();
        assert!(check(comment).is_ok());
        let mut comment = meeting();
        comment.comment = "a".repeat(MAX_EVENT_COMMENT_CHARS + 1);
        assert_eq!(
            check(comment),
            Err(EventError::TooLong(EventField::Comment))
        );
        let mut comment = meeting();
        comment.comment = "a\u{202E}b".to_owned();
        assert_eq!(
            check(comment),
            Err(EventError::InvalidCharacter(EventField::Comment))
        );
        let mut escape = meeting();
        escape.description = "a\u{1b}[31m".to_owned();
        assert_eq!(
            check(escape),
            Err(EventError::InvalidCharacter(EventField::Description))
        );
        assert_eq!(
            OpaqueProperties::new("x".repeat(MAX_OPAQUE_PROPERTIES_BYTES + 1)),
            Err(EventError::OpaqueTooLarge)
        );
        assert!(OpaqueProperties::new("X-FOO:bar\r\n".to_owned()).is_ok());
    }

    #[test]
    fn uid_designe() {
        assert_eq!(check_uid("abc@norelly"), Ok(()));
        assert_eq!(check_uid(" "), Err(EventError::NoUid));
        assert_eq!(
            check_uid("a\u{0}"),
            Err(EventError::InvalidCharacter(EventField::Uid))
        );
        assert_eq!(
            check_uid(&"a".repeat(MAX_EVENT_UID_CHARS + 1)),
            Err(EventError::TooLong(EventField::Uid))
        );
    }

    #[test]
    fn liens_controles() {
        let mut visio = meeting();
        visio.conference = "https://visio.example/abc".to_owned();
        visio.url = "https://agenda.example/evenement/1".to_owned();
        visio.transparency = Transparency::Free;
        let event = check(visio).unwrap();
        assert_eq!(event.input().conference, "https://visio.example/abc");
        assert_eq!(event.input().transparency, Transparency::Free);
        assert_eq!(meeting().transparency, Transparency::Busy);
        let mut long = meeting();
        long.conference = "a".repeat(MAX_EVENT_LINK_CHARS + 1);
        assert_eq!(
            check(long),
            Err(EventError::TooLong(EventField::Conference))
        );
        let mut long = meeting();
        long.url = "a".repeat(MAX_EVENT_LINK_CHARS + 1);
        assert_eq!(check(long), Err(EventError::TooLong(EventField::Url)));
        let mut control = meeting();
        control.conference = "https://a.example/\nb".to_owned();
        assert_eq!(
            check(control),
            Err(EventError::InvalidCharacter(EventField::Conference))
        );
        let mut control = meeting();
        control.url = "https://a.example/\u{7}".to_owned();
        assert_eq!(
            check(control),
            Err(EventError::InvalidCharacter(EventField::Url))
        );
    }

    #[test]
    fn regle_d_une_journee_entiere() {
        let daily = || RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily)).unwrap();
        let mut ok = all_day();
        ok.rule = Some(daily());
        assert!(check(ok).unwrap().is_recurring());
        let mut hourly = all_day();
        hourly.rule =
            Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Hourly)).unwrap());
        assert_eq!(check(hourly), Err(EventError::RuleNotAllDay));
        let mut at_nine = all_day();
        let mut input = RecurrenceRuleInput::new(Frequency::Daily);
        input.by_hour = vec![9];
        at_nine.rule = Some(RecurrenceRule::new(input).unwrap());
        assert_eq!(check(at_nine), Err(EventError::RuleNotAllDay));
    }

    #[test]
    fn fin_de_serie_de_la_forme_du_debut() {
        let until = |time: EventTime| {
            let mut input = RecurrenceRuleInput::new(Frequency::Daily);
            input.end = RecurrenceEnd::Until(time);
            Some(RecurrenceRule::new(input).unwrap())
        };
        let utc = EventTime::Utc(wall(day(2025, 7, 1), 0, 0));
        let date = EventTime::Date(day(2025, 7, 1));
        let floating = EventTime::Floating(wall(day(2025, 7, 1), 0, 0));

        let mut zoned = meeting();
        zoned.rule = until(utc.clone());
        assert!(check(zoned).is_ok());
        for bad in [date.clone(), floating.clone()] {
            let mut zoned = meeting();
            zoned.rule = until(bad);
            assert_eq!(check(zoned), Err(EventError::UntilKindMismatch));
        }
        let mut whole = all_day();
        whole.rule = until(date);
        assert!(check(whole).is_ok());
        let mut whole = all_day();
        whole.rule = until(utc.clone());
        assert_eq!(check(whole), Err(EventError::UntilKindMismatch));
        let mut drifting = EventInput::new("f", EventTime::Floating(wall(day(2025, 6, 2), 10, 0)));
        drifting.rule = until(floating);
        assert!(check(drifting.clone()).is_ok());
        drifting.rule = until(utc);
        assert_eq!(check(drifting), Err(EventError::UntilKindMismatch));
    }

    #[test]
    fn exceptions_de_la_forme_du_debut() {
        let daily = || RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily)).unwrap();
        let mut ok = meeting();
        ok.rule = Some(daily());
        ok.exdates = vec![
            paris(wall(day(2025, 6, 3), 10, 0)),
            EventTime::Utc(wall(day(2025, 6, 4), 8, 0)),
        ];
        ok.rdates = vec![paris(wall(day(2025, 6, 10), 15, 0))];
        assert!(check(ok).is_ok());

        let mut dated = meeting();
        dated.rule = Some(daily());
        dated.exdates = vec![EventTime::Date(day(2025, 6, 3))];
        assert_eq!(check(dated), Err(EventError::ExceptionKindMismatch));
        let mut timed = all_day();
        timed.rdates = vec![paris(wall(day(2025, 6, 3), 0, 0))];
        assert_eq!(check(timed), Err(EventError::ExceptionKindMismatch));
        let mut override_kind = all_day();
        override_kind.recurrence_id = Some(EventTime::Floating(wall(day(2025, 6, 3), 0, 0)));
        assert_eq!(check(override_kind), Err(EventError::ExceptionKindMismatch));

        let mut many = meeting();
        many.rule = Some(daily());
        many.exdates = vec![EventTime::Utc(wall(day(2025, 6, 4), 8, 0)); MAX_EVENT_EXCEPTIONS + 1];
        assert_eq!(check(many), Err(EventError::TooManyExceptions));
        let mut many = meeting();
        many.rdates = vec![EventTime::Utc(wall(day(2025, 6, 4), 8, 0)); MAX_EVENT_EXCEPTIONS + 1];
        assert_eq!(check(many), Err(EventError::TooManyExceptions));

        // RDATE seul : une série.
        let mut extra_dates = meeting();
        extra_dates.rdates = vec![paris(wall(day(2025, 6, 10), 15, 0))];
        assert!(check(extra_dates).unwrap().is_recurring());
    }

    #[test]
    fn occurrence_modifiee_sans_recurrence() {
        let mut moved = meeting();
        moved.recurrence_id = Some(paris(wall(day(2025, 6, 9), 10, 0)));
        let event = check(moved.clone()).unwrap();
        assert!(event.recurrence_id().is_some());
        assert!(!event.is_recurring());
        moved.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily)).unwrap());
        assert_eq!(check(moved.clone()), Err(EventError::RecurringOverride));
        moved.rule = None;
        moved.exdates = vec![paris(wall(day(2025, 6, 9), 10, 0))];
        assert_eq!(check(moved), Err(EventError::RecurringOverride));
    }

    #[test]
    fn evenement_relu_sans_consulter_les_fuseaux() {
        // Fuseau absent de la base actuelle : relu tel quel, le
        // développement le signalera.
        let tokyo = |h| EventTime::Zoned {
            local: wall(day(2025, 6, 2), h, 0),
            zone: TimeZoneId::new("Asia/Tokyo").unwrap(),
        };
        let mut stored = meeting();
        stored.start = tokyo(10);
        stored.end = Some(EventEnd::At(tokyo(11)));
        assert_eq!(check(stored.clone()), Err(EventError::UnknownTimeZone));
        let event = Event::from_stored(stored.clone()).unwrap();
        assert_eq!(event.input(), &stored);
        // Fin d'un autre fuseau : l'ordre n'est pas vérifiable sans eux.
        stored.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 9, 0))));
        assert!(Event::from_stored(stored).is_ok());
        // Les autres règles restent.
        let mut utc = meeting();
        utc.start = EventTime::Utc(wall(day(2025, 6, 2), 10, 0));
        utc.end = Some(EventEnd::At(EventTime::Utc(wall(day(2025, 6, 2), 9, 0))));
        assert_eq!(Event::from_stored(utc), Err(EventError::EndBeforeStart));
        let mut empty = meeting();
        empty.uid = " ".to_owned();
        assert_eq!(Event::from_stored(empty), Err(EventError::NoUid));
        let mut mismatch = all_day();
        mismatch.end = Some(EventEnd::At(tokyo(11)));
        assert_eq!(
            Event::from_stored(mismatch),
            Err(EventError::EndKindMismatch)
        );
        let mut moved = meeting();
        moved.recurrence_id = Some(EventTime::Date(day(2025, 6, 9)));
        assert_eq!(
            Event::from_stored(moved),
            Err(EventError::ExceptionKindMismatch)
        );
    }

    #[test]
    fn textes_recus_nettoyes() {
        assert_eq!(
            clean_single_line("  Réunion\r\n\tbudget ", 100),
            "Réunion   budget"
        );
        assert_eq!(clean_single_line("ééé", 2), "éé");
        assert_eq!(
            clean_multi_line("Ligne 1\r\nLigne 2\rLigne 3\u{1b}\t!", 100),
            "Ligne 1\nLigne 2\nLigne 3\t!"
        );
        assert_eq!(clean_multi_line("abc", 2), "ab");
    }

    #[test]
    fn textes_recus_sans_mise_en_forme() {
        // Inversion du sens d'écriture, largeur nulle, marques
        // bidirectionnelles : retirées, sans espace à leur place.
        assert_eq!(
            clean_single_line("\u{202E}Facture \u{200B}gpj.exe\u{2066}", 100),
            "Facture gpj.exe"
        );
        assert_eq!(
            clean_multi_line("Ligne\u{202E} 1\n\u{FEFF}Ligne\u{2069} 2", 100),
            "Ligne 1\nLigne 2"
        );
        for raw in ["a\u{202E}b", "\u{200D}", "x\u{00AD}y\u{061C}"] {
            let single = clean_single_line(raw, 100);
            let multi = clean_multi_line(raw, 100);
            assert!(!single.chars().any(is_format_char), "{single:?}");
            assert!(!multi.chars().any(is_format_char), "{multi:?}");
        }
    }

    /// Textes légitimes qui s'écrivent avec des liants invisibles (U+200D
    /// dans une séquence d'émoji, U+200C en persan, U+200D en devanagari)
    /// ou des indicateurs régionaux (drapeau).
    const JOINED_TEXTS: [&str; 4] = [
        "Anniversaire \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "Match \u{1F1EB}\u{1F1F7}",
        "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}",
        "\u{0915}\u{094D}\u{200D}\u{0937}",
    ];

    #[test]
    fn textes_saisis_avec_liants_acceptes() {
        for text in JOINED_TEXTS {
            let mut input = meeting();
            input.title = text.to_owned();
            input.location = text.to_owned();
            input.description = format!("{text}\n{text}");
            assert!(check(input).is_ok(), "{text:?}");
            assert_eq!(check_uid(text), Ok(()), "{text:?}");
        }
    }

    #[test]
    fn textes_recus_avec_liants_conserves() {
        for text in JOINED_TEXTS {
            assert_eq!(clean_single_line(text, 100), text);
            assert_eq!(clean_multi_line(text, 100), text);
        }
    }

    #[test]
    fn liant_isole_refuse_ou_retire() {
        for raw in [
            "\u{200D}Réunion",
            "Réunion\u{200D}",
            "Réunion \u{200C}budget",
            "a\u{200D}\u{200D}b",
            "a\u{200D}\u{202E}b",
            "a\u{202E}\u{200D}b",
        ] {
            let mut input = meeting();
            input.title = raw.to_owned();
            assert_eq!(
                check(input),
                Err(EventError::InvalidCharacter(EventField::Title)),
                "{raw:?}"
            );
            let cleaned = clean_single_line(raw, 100);
            assert!(!cleaned.chars().any(is_format_char), "{cleaned:?}");
            let mut input = meeting();
            input.title = cleaned;
            assert!(check(input).is_ok(), "{raw:?}");
        }
        assert_eq!(clean_multi_line("a\n\u{200D}b", 100), "a\nb");
        // Coupé juste après un liant : le liant devenu final est retiré.
        assert_eq!(
            clean_single_line("\u{1F468}\u{200D}\u{1F469}", 2),
            "\u{1F468}"
        );
        assert_eq!(
            clean_multi_line("\u{1F468}\u{200D}\u{1F469}", 2),
            "\u{1F468}"
        );
        // Retourner le texte reste refusé même entre deux lettres.
        assert_eq!(
            check_uid("a\u{202E}b"),
            Err(EventError::InvalidCharacter(EventField::Uid))
        );
        assert_eq!(clean_single_line("a\u{202E}b", 100), "ab");
    }

    #[test]
    fn textes_saisis_sans_mise_en_forme() {
        let mut title = meeting();
        title.title = "Réunion \u{202E}tegdub".to_owned();
        assert_eq!(
            check(title),
            Err(EventError::InvalidCharacter(EventField::Title))
        );
        let mut place = meeting();
        place.location = "Salle\u{200B}B".to_owned();
        assert_eq!(
            check(place),
            Err(EventError::InvalidCharacter(EventField::Location))
        );
        let mut text = meeting();
        text.description = "Ordre du jour :\n\u{2067}budget".to_owned();
        assert_eq!(
            check(text),
            Err(EventError::InvalidCharacter(EventField::Description))
        );
        let mut link = meeting();
        link.conference = "https://visio.example/\u{202D}abc".to_owned();
        assert_eq!(
            check(link),
            Err(EventError::InvalidCharacter(EventField::Conference))
        );
        let mut link = meeting();
        link.url = "https://a.example/\u{FEFF}".to_owned();
        assert_eq!(
            check(link),
            Err(EventError::InvalidCharacter(EventField::Url))
        );
        assert_eq!(
            check_uid("abc\u{200E}@norelly"),
            Err(EventError::InvalidCharacter(EventField::Uid))
        );
    }
}
