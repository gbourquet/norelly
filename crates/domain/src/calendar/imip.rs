//! Invitations envoyées par mail : message iTIP (RFC 5546) sortant, porté
//! par iMIP (RFC 6047), sans E/S.
//!
//! Toute méthode passe par le même message ([`ItipMail`]) : une méthode,
//! l'objet d'agenda tel qu'il se partage ([`shared_object`] : sans les
//! marques propres au poste ni les rappels de l'utilisateur), le compte
//! qui l'envoie, ses destinataires, un sujet et un texte lisible par les
//! clients qui ne comprennent pas les invitations (écrits par l'interface
//! dans la langue de l'utilisateur, ADR-011).
//!
//! Règles :
//! - qui envoie ([`sender_role`]) : l'organisateur pour `PUBLISH`,
//!   `REQUEST`, `ADD`, `CANCEL`, `DECLINECOUNTER` ; un participant pour
//!   `REPLY`, `COUNTER`, `REFRESH` (RFC 5546 § 1.4) ;
//! - à qui ([`itip_recipients`]) : les participants, ou l'organisateur ;
//!   un destinataire hors de l'événement est refusé ;
//! - organiser une réunion ([`organize`]) : l'adresse du compte devient
//!   l'organisateur (`ORGANIZER`), chaque invité un participant requis
//!   qui doit répondre (`RSVP=TRUE`) ; les réponses déjà reçues restent ;
//! - inviter à l'enregistrement ([`invited_attendees`]) : les participants
//!   ajoutés reçoivent l'invitation.
//!
//! La `SEQUENCE` est celle de l'événement (0 à la création, incrémentée à
//! chaque modification par [`super::edit`]) ; le `DTSTAMP` est l'heure de
//! l'envoi, écrite par le traducteur iCalendar.

use super::event::Event;
use super::itip::{
    Attendee, MAX_ATTENDEES, Method, Organizer, main_event, participant_name, same_address,
};
use super::object::CalendarObject;
use crate::address::EmailAddress;
use crate::compose::draft::{MAX_BODY_BYTES, MAX_RECIPIENTS, MAX_SUBJECT_CHARS, Recipient};

/// Qui envoie un message iTIP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItipRole {
    Organizer,
    Attendee,
}

/// Qui envoie un message de méthode `method` (RFC 5546 § 1.4).
#[must_use]
pub const fn sender_role(method: Method) -> ItipRole {
    match method {
        Method::Reply | Method::Counter | Method::Refresh => ItipRole::Attendee,
        Method::Publish
        | Method::Request
        | Method::Add
        | Method::Cancel
        | Method::DeclineCounter => ItipRole::Organizer,
    }
}

/// Message iTIP sortant refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ItipMailError {
    /// L'événement n'a pas d'organisateur.
    #[error("événement sans organisateur")]
    NoOrganizer,
    /// Méthode de l'organisateur envoyée par quelqu'un d'autre.
    #[error("l'expéditeur n'est pas l'organisateur")]
    NotOrganizer,
    /// Méthode d'un participant envoyée par quelqu'un qui n'en est pas un.
    #[error("l'expéditeur n'est pas un participant")]
    NotAttendee,
    #[error("aucun destinataire")]
    NoRecipient,
    #[error("trop de destinataires")]
    TooManyRecipients,
    /// Destinataire qui n'est ni un participant (message de
    /// l'organisateur) ni l'organisateur (message d'un participant).
    #[error("destinataire hors de l'événement")]
    UnknownRecipient,
    /// Sujet sur plusieurs lignes ou avec un caractère de contrôle.
    #[error("sujet invalide (caractère de contrôle)")]
    InvalidSubject,
    #[error("texte trop volumineux")]
    BodyTooLarge,
}

/// Message iTIP sortant validé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItipMail {
    method: Method,
    object: CalendarObject,
    from: Recipient,
    to: Vec<Recipient>,
    subject: String,
    text: String,
}

impl ItipMail {
    /// Message de méthode `method` portant `object` (partagé par
    /// [`shared_object`]), envoyé par `from` à `to`, de sujet `subject` et
    /// de texte lisible `text` :
    /// - l'événement a un organisateur ; `from` est l'organisateur ou un
    ///   participant selon la méthode ([`sender_role`]) ;
    /// - destinataires sans doublon (casse indifférente) ni l'expéditeur,
    ///   au moins un, au plus [`MAX_RECIPIENTS`], tous des participants
    ///   (message de l'organisateur) ou l'organisateur (d'un participant) ;
    /// - sujet d'une ligne, sans caractère de contrôle (pas d'injection
    ///   d'en-tête), blancs autour retirés, tronqué à
    ///   [`MAX_SUBJECT_CHARS`] caractères ([`bounded_subject`] : le titre
    ///   d'un événement qu'il reprend peut être plus long) ; texte d'au
    ///   plus [`MAX_BODY_BYTES`] octets.
    pub fn new(
        method: Method,
        object: &CalendarObject,
        from: Recipient,
        to: Vec<Recipient>,
        subject: &str,
        text: &str,
    ) -> Result<Self, ItipMailError> {
        let object = shared_object(object);
        let organizer = main_event(&object)
            .and_then(|e| e.input().organizer.as_ref())
            .ok_or(ItipMailError::NoOrganizer)?;
        let is_organizer = |a: &EmailAddress| same_address(a, &organizer.address);
        let is_attendee = |a: &EmailAddress| {
            events(&object).any(|e| {
                e.input()
                    .attendees
                    .iter()
                    .any(|p| same_address(&p.address, a))
            })
        };
        let (sender_ok, sender_error, recipient_ok): (bool, _, &dyn Fn(&EmailAddress) -> bool) =
            match sender_role(method) {
                ItipRole::Organizer => (
                    is_organizer(from.address()),
                    ItipMailError::NotOrganizer,
                    &is_attendee,
                ),
                ItipRole::Attendee => (
                    is_attendee(from.address()),
                    ItipMailError::NotAttendee,
                    &is_organizer,
                ),
            };
        if !sender_ok {
            return Err(sender_error);
        }
        let to = distinct(to, from.address());
        if to.is_empty() {
            return Err(ItipMailError::NoRecipient);
        }
        if to.len() > MAX_RECIPIENTS {
            return Err(ItipMailError::TooManyRecipients);
        }
        if !to.iter().all(|r| recipient_ok(r.address())) {
            return Err(ItipMailError::UnknownRecipient);
        }
        let subject = subject.trim();
        if subject.chars().any(char::is_control) {
            return Err(ItipMailError::InvalidSubject);
        }
        let subject = bounded_subject(subject);
        if text.len() > MAX_BODY_BYTES {
            return Err(ItipMailError::BodyTooLarge);
        }
        Ok(Self {
            method,
            object,
            from,
            to,
            subject,
            text: text.to_owned(),
        })
    }

    #[must_use]
    pub const fn method(&self) -> Method {
        self.method
    }

    /// L'objet tel qu'il se partage.
    #[must_use]
    pub const fn object(&self) -> &CalendarObject {
        &self.object
    }

    #[must_use]
    pub const fn from(&self) -> &Recipient {
        &self.from
    }

    #[must_use]
    pub fn to(&self) -> &[Recipient] {
        &self.to
    }

    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Le sujet `subject`, tronqué à [`MAX_SUBJECT_CHARS`] caractères (fin
/// remplacée par « … ») s'il est plus long.
#[must_use]
pub fn bounded_subject(subject: &str) -> String {
    if subject.chars().count() <= MAX_SUBJECT_CHARS {
        return subject.to_owned();
    }
    let mut bounded: String = subject.chars().take(MAX_SUBJECT_CHARS - 1).collect();
    bounded.push('…');
    bounded
}

/// L'objet tel qu'il se partage par un message iTIP : sans les marques
/// propres au poste (lien vers un mail, invitation reçue) ni les rappels
/// affichés, propres à l'utilisateur.
#[must_use]
pub fn shared_object(object: &CalendarObject) -> CalendarObject {
    let share = |event: &Event| event.without_local_marks().without_reminders();
    CalendarObject::new(
        object.master().map(share),
        object.overrides().iter().map(share).collect(),
    )
    .unwrap_or_else(|_| object.clone())
}

/// `list` sans doublon (casse indifférente) ni l'adresse `except`, dans
/// l'ordre.
fn distinct(list: Vec<Recipient>, except: &EmailAddress) -> Vec<Recipient> {
    let mut out: Vec<Recipient> = Vec::with_capacity(list.len());
    for recipient in list {
        if !same_address(recipient.address(), except)
            && !out
                .iter()
                .any(|r| same_address(r.address(), recipient.address()))
        {
            out.push(recipient);
        }
    }
    out
}

/// Participants de l'objet (série puis occurrences modifiées), en
/// destinataires.
fn attendees_of(object: &CalendarObject) -> Vec<Recipient> {
    events(object)
        .flat_map(|e| e.input().attendees.iter())
        .map(|a| Recipient::new(&a.name, a.address.clone()))
        .collect()
}

/// Événements de l'objet : la série puis ses occurrences modifiées.
fn events(object: &CalendarObject) -> impl Iterator<Item = &Event> {
    object.master().into_iter().chain(object.overrides())
}

/// Destinataires d'un message de méthode `method` sur `object`, envoyé par
/// `from` : les participants (sans doublon, hors l'expéditeur) pour un
/// message de l'organisateur ; l'organisateur pour celui d'un participant.
#[must_use]
pub fn itip_recipients(
    method: Method,
    object: &CalendarObject,
    from: &EmailAddress,
) -> Vec<Recipient> {
    match sender_role(method) {
        ItipRole::Organizer => distinct(attendees_of(object), from),
        ItipRole::Attendee => main_event(object)
            .and_then(|e| e.input().organizer.as_ref())
            .map(|o| Recipient::new(&o.name, o.address.clone()))
            .into_iter()
            .filter(|o| !same_address(o.address(), from))
            .collect(),
    }
}

/// Participants invités par l'enregistrement de `after` (l'événement
/// `before` modifié, ou nouveau) : ceux de `after` absents de `before`,
/// hors l'organisateur.
#[must_use]
pub fn invited_attendees(
    before: Option<&CalendarObject>,
    after: &CalendarObject,
) -> Vec<Recipient> {
    let Some(organizer) = main_event(after).and_then(|e| e.input().organizer.as_ref()) else {
        return Vec::new();
    };
    let known = before.map(attendees_of).unwrap_or_default();
    distinct(attendees_of(after), &organizer.address)
        .into_iter()
        .filter(|r| !known.iter().any(|k| same_address(k.address(), r.address())))
        .collect()
}

/// Participants saisis pour organiser une réunion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftParticipants {
    /// Le compte qui organise (et envoie les invitations).
    pub organizer: Recipient,
    /// Les invités ; vide : l'événement n'est plus une réunion.
    pub attendees: Vec<Recipient>,
}

/// Organisation refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OrganizeError {
    /// L'événement est organisé par quelqu'un d'autre (invitation reçue),
    /// ou par un autre compte.
    #[error("événement organisé par quelqu'un d'autre")]
    NotOrganizer,
    #[error("trop de participants")]
    TooManyAttendees,
}

/// Organise la réunion `organizer`, `attendees` (participants actuels
/// `current_organizer`, `current`) : l'organisateur est le compte, les
/// invités (sans doublon, hors l'organisateur) des participants requis
/// qui doivent répondre (`RSVP=TRUE`), ceux déjà présents gardant leur
/// réponse ; sans invité, ni organisateur ni participant. Un événement
/// organisé par une autre adresse est refusé.
pub fn organize(
    current_organizer: Option<&Organizer>,
    current: &[Attendee],
    participants: DraftParticipants,
) -> Result<(Option<Organizer>, Vec<Attendee>), OrganizeError> {
    let DraftParticipants {
        organizer,
        attendees,
    } = participants;
    if current_organizer.is_some_and(|o| !same_address(&o.address, organizer.address())) {
        return Err(OrganizeError::NotOrganizer);
    }
    let invited = distinct(attendees, organizer.address());
    if invited.is_empty() {
        return Ok((None, Vec::new()));
    }
    if invited.len() > MAX_ATTENDEES {
        return Err(OrganizeError::TooManyAttendees);
    }
    let attendees = invited
        .into_iter()
        .map(|guest| {
            current
                .iter()
                .find(|a| same_address(&a.address, guest.address()))
                .cloned()
                .unwrap_or_else(|| {
                    let mut attendee = Attendee::new(guest.address().clone());
                    attendee.name = participant_name(guest.name());
                    attendee.rsvp = true;
                    attendee
                })
        })
        .collect();
    let mut chosen = current_organizer
        .cloned()
        .unwrap_or_else(|| Organizer::new(organizer.address().clone()));
    chosen.name = participant_name(organizer.name());
    Ok((Some(chosen), attendees))
}

#[cfg(test)]
mod tests;
