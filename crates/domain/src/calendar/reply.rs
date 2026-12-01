//! Réponse de l'utilisateur à une invitation reçue (iTIP `REPLY`,
//! RFC 5546 § 3.2.3), sans E/S.
//!
//! Règles :
//! - répondre ([`answer`]) : la réponse (`PARTSTAT`) de l'utilisateur,
//!   participant sous l'adresse où il est invité, change dans l'objet de
//!   l'agenda (série et occurrences modifiées) ; elle peut être changée
//!   ensuite. La `SEQUENCE` ne change pas : seul l'organisateur la fait
//!   avancer ;
//! - une invitation refusée reste dans l'agenda, pour garder la réponse,
//!   mais n'y est plus affichée ([`hidden_from_agenda`]) ;
//! - le message de réponse ([`reply_mail`]) part à l'organisateur, depuis
//!   l'adresse où l'utilisateur est invité, et ne porte que lui parmi les
//!   participants ([`reply_object`]), avec son commentaire facultatif
//!   ([`ReplyComment`]) en `COMMENT`.

use super::event::{Event, MAX_EVENT_COMMENT_CHARS, has_hidden_format};
use super::imip::{ItipMail, ItipMailError, itip_recipients};
use super::itip::{Method, PartStat, main_event, own_attendee, same_address};
use super::object::CalendarObject;
use crate::address::EmailAddress;
use crate::compose::draft::Recipient;

/// Longueur maximale du commentaire d'une réponse, en caractères : celle
/// du commentaire d'un événement.
pub const MAX_REPLY_COMMENT_CHARS: usize = MAX_EVENT_COMMENT_CHARS;

/// Réponse à une invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Response {
    Accept,
    /// Peut-être.
    Tentative,
    Decline,
}

impl Response {
    pub const ALL: [Self; 3] = [Self::Accept, Self::Tentative, Self::Decline];

    /// Réponse iCalendar (`PARTSTAT`).
    #[must_use]
    pub const fn partstat(self) -> PartStat {
        match self {
            Self::Accept => PartStat::Accepted,
            Self::Tentative => PartStat::Tentative,
            Self::Decline => PartStat::Declined,
        }
    }
}

/// Réponse refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReplyError {
    /// L'objet n'est pas une invitation reçue où l'utilisateur figure
    /// parmi les participants.
    #[error("invitation sans l'utilisateur parmi les participants")]
    NotInvited,
    #[error("commentaire invalide (caractère de contrôle ou trop long)")]
    InvalidComment,
    #[error(transparent)]
    Mail(#[from] ItipMailError),
}

/// Commentaire facultatif d'une réponse : au plus
/// [`MAX_REPLY_COMMENT_CHARS`] caractères, sans caractère de contrôle hors
/// saut de ligne et tabulation, blancs autour retirés.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplyComment(String);

impl ReplyComment {
    pub fn new(raw: &str) -> Result<Self, ReplyError> {
        let text = raw.trim();
        let allowed = |c: char| !c.is_control() || matches!(c, '\n' | '\t');
        if text.chars().count() > MAX_REPLY_COMMENT_CHARS
            || !text.chars().all(allowed)
            || has_hidden_format(text)
        {
            return Err(ReplyError::InvalidComment);
        }
        Ok(Self(text.to_owned()))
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

/// Adresse sous laquelle l'utilisateur est invité à l'objet, s'il figure
/// parmi les participants de sa série (ou de son premier événement).
#[must_use]
pub fn invited_as(object: &CalendarObject) -> Option<&EmailAddress> {
    let event = main_event(object)?;
    let own = event.input().invitation.as_ref()?.invited_as.as_ref()?;
    event
        .input()
        .attendees
        .iter()
        .find(|a| same_address(&a.address, own))
        .map(|a| &a.address)
}

/// L'utilisateur, d'adresses `own`, peut répondre à l'invitation de
/// méthode `method` portant `object` : une demande (`REQUEST`) d'un
/// organisateur qui n'est pas lui, où il figure parmi les participants.
#[must_use]
pub fn can_respond(method: Method, object: &CalendarObject, own: &[EmailAddress]) -> bool {
    let Some(event) = main_event(object) else {
        return false;
    };
    let input = event.input();
    method == Method::Request
        && input
            .organizer
            .as_ref()
            .is_some_and(|o| !own.iter().any(|a| same_address(a, &o.address)))
        && own_attendee(&input.attendees, own).is_some()
}

/// L'objet dont chaque événement est passé par `change` ; l'objet reste
/// valide (mêmes `UID` et `RECURRENCE-ID`).
fn map_events(
    object: &CalendarObject,
    change: impl Fn(&Event) -> Option<Event>,
) -> Result<CalendarObject, ReplyError> {
    CalendarObject::new(
        object.master().and_then(&change),
        object.overrides().iter().filter_map(&change).collect(),
    )
    .map_err(|_| ReplyError::NotInvited)
}

/// L'objet reçu par invitation avec la réponse `response` de
/// l'utilisateur, dans chaque événement où il figure.
pub fn answer(object: &CalendarObject, response: Response) -> Result<CalendarObject, ReplyError> {
    let own = invited_as(object).ok_or(ReplyError::NotInvited)?.clone();
    map_events(object, |event| {
        let mut input = event.input().clone();
        for attendee in &mut input.attendees {
            if same_address(&attendee.address, &own) {
                attendee.partstat = response.partstat();
            }
        }
        Some(Event::from_stored(input).unwrap_or_else(|_| event.clone()))
    })
}

/// Invitation refusée par l'utilisateur : gardée dans l'agenda, elle n'y
/// est plus affichée (ni vues, ni planning, ni recherche, ni rappels).
#[must_use]
pub fn hidden_from_agenda(object: &CalendarObject) -> bool {
    main_event(object).is_some_and(|e| e.invitation_state() == Some(PartStat::Declined))
}

/// Objet d'une réponse : chaque événement où l'utilisateur figure, avec
/// lui seul parmi les participants et le commentaire `comment` (`COMMENT`,
/// à la place de celui de l'organisateur ; RFC 5546 § 3.2.3).
pub fn reply_object(
    answered: &CalendarObject,
    comment: &ReplyComment,
) -> Result<CalendarObject, ReplyError> {
    let own = invited_as(answered).ok_or(ReplyError::NotInvited)?.clone();
    map_events(answered, |event| {
        let mut input = event.input().clone();
        input.attendees.retain(|a| same_address(&a.address, &own));
        if input.attendees.is_empty() {
            return None;
        }
        input.comment = comment.as_str().to_owned();
        Some(Event::from_stored(input).unwrap_or_else(|_| event.clone()))
    })
}

/// Message de réponse (`REPLY`) à l'organisateur de `answered` (l'objet
/// après [`answer`]), envoyé sous le nom `name` depuis l'adresse où
/// l'utilisateur est invité ; sujet `subject` et texte lisible `text`
/// écrits par l'interface ; le commentaire `comment` part dans l'objet
/// ([`reply_object`]).
pub fn reply_mail(
    answered: &CalendarObject,
    name: &str,
    subject: &str,
    text: &str,
    comment: &ReplyComment,
) -> Result<ItipMail, ReplyError> {
    let own = invited_as(answered).ok_or(ReplyError::NotInvited)?;
    let object = reply_object(answered, comment)?;
    let to = itip_recipients(Method::Reply, &object, own);
    Ok(ItipMail::new(
        Method::Reply,
        &object,
        Recipient::new(name, own.clone()),
        to,
        subject,
        text,
    )?)
}

#[cfg(test)]
mod tests;
