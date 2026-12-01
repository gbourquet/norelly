//! Proposition d'un autre horaire reçue par l'organisateur d'une réunion
//! (iTIP `COUNTER`, RFC 5546 § 3.2.7), et sa suite : acceptée, la réunion
//! est déplacée et tous les participants reçoivent la mise à jour
//! (`REQUEST`, `SEQUENCE` incrémentée) ; refusée, le participant reçoit
//! le refus (`DECLINECOUNTER`, § 3.2.8). Sans E/S.
//!
//! Règles :
//! - seul un participant connu de la réunion peut proposer : l'expéditeur
//!   du message (un seul, non falsifié) figure parmi les participants de
//!   l'événement de l'agenda ([`check_attendee_sender`]) ;
//! - seul l'organisateur traite une proposition : l'événement de l'agenda
//!   est organisé par l'une des adresses du compte ;
//! - une proposition se traite une fois, sur la version de la réunion
//!   qu'elle vise : déjà acceptée ou refusée, ou visant une version
//!   antérieure (`SEQUENCE`), elle n'est plus qu'affichée ; une
//!   proposition sur une série ou une occurrence n'est qu'affichée
//!   ([`review_counter`]) ;
//! - acceptée, la réunion prend l'horaire proposé ; chaque participant
//!   (hors l'organisateur) doit répondre de nouveau ([`accepted_counter`]).

use super::event::{Event, EventEnd, EventError, EventInput, EventTime};
use super::itip::{Attendee, ItipMessage, Method, PartStat, main_event, same_address};
use super::object::CalendarObject;
use crate::address::EmailAddress;
use crate::mailbox::Correspondent;
use crate::ports::TimeZones;
use crate::sender_auth::SenderAuth;

/// Suite donnée par l'organisateur à une proposition, gardée avec le
/// message qui la porte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CounterDecision {
    Accepted,
    Declined,
}

impl CounterDecision {
    pub const ALL: [Self; 2] = [Self::Accepted, Self::Declined];

    /// Code stable du stockage.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Declined => "declined",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.as_str() == raw)
    }
}

/// Proposition écartée : pas de carte de proposition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CounterRefusal {
    #[error("message qui n'est pas une proposition d'horaire")]
    NotCounter,
    /// La réunion visée n'est pas dans l'agenda du compte.
    #[error("réunion absente de l'agenda")]
    NotInCalendar,
    /// La réunion est organisée par quelqu'un d'autre.
    #[error("réunion organisée par quelqu'un d'autre")]
    NotOrganizer,
    /// L'expéditeur n'est pas un participant de la réunion (ou il y en a
    /// plusieurs, ou aucun).
    #[error("expéditeur hors des participants")]
    UnknownSender,
    /// Le serveur du compte a constaté que l'expéditeur est falsifié.
    #[error("expéditeur falsifié")]
    ForgedSender,
}

/// Où en est une proposition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterState {
    /// À accepter ou à refuser.
    Pending,
    Accepted,
    Declined,
    /// La réunion a changé depuis : la proposition visait une version
    /// antérieure.
    Outdated,
    /// Proposition sur une série ou une occurrence : affichée seulement.
    Unsupported,
}

/// Proposition reçue, vérifiée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedCounter {
    /// Le participant qui propose, tel que la réunion le connaît.
    pub proposer: Attendee,
    /// L'expéditeur est attesté par le serveur du compte.
    pub authenticated: bool,
    /// Horaire proposé.
    pub start: EventTime,
    pub end: Option<EventEnd>,
    /// Mot du participant ; vide s'il n'y en a pas.
    pub comment: String,
    pub state: CounterState,
}

/// Le participant de `event` qui a envoyé le message (expéditeurs `from`,
/// authentification `auth`), et s'il est attesté : un seul expéditeur,
/// non falsifié, dont l'adresse est celle d'un participant.
pub fn check_attendee_sender<'a>(
    event: &'a Event,
    from: &[Correspondent],
    auth: SenderAuth,
) -> Result<(&'a Attendee, bool), CounterRefusal> {
    if auth == SenderAuth::Fail {
        return Err(CounterRefusal::ForgedSender);
    }
    let [from] = from else {
        return Err(CounterRefusal::UnknownSender);
    };
    let sender = EmailAddress::parse(&from.address).map_err(|_| CounterRefusal::UnknownSender)?;
    let attendee = event
        .input()
        .attendees
        .iter()
        .find(|a| same_address(&a.address, &sender))
        .ok_or(CounterRefusal::UnknownSender)?;
    Ok((attendee, auth == SenderAuth::Pass))
}

/// Vérifie la proposition `message` reçue par le compte d'adresses `own`
/// de `from` (authentification `auth`), sur la réunion `existing` de son
/// agenda, déjà traitée ou non (`decision`).
pub fn review_counter(
    message: &ItipMessage,
    existing: Option<&CalendarObject>,
    own: &[EmailAddress],
    from: &[Correspondent],
    auth: SenderAuth,
    decision: Option<CounterDecision>,
) -> Result<ReceivedCounter, CounterRefusal> {
    if message.method() != Method::Counter {
        return Err(CounterRefusal::NotCounter);
    }
    let existing = existing.ok_or(CounterRefusal::NotInCalendar)?;
    let current = main_event(existing).ok_or(CounterRefusal::NotInCalendar)?;
    let organizes = current
        .input()
        .organizer
        .as_ref()
        .is_some_and(|o| own.iter().any(|a| same_address(a, &o.address)));
    if !organizes {
        return Err(CounterRefusal::NotOrganizer);
    }
    let (proposer, authenticated) = check_attendee_sender(current, from, auth)?;
    let proposed = message
        .main_event()
        .ok_or(CounterRefusal::NotCounter)?
        .input();
    let single = existing.overrides().is_empty()
        && current.input().rule.is_none()
        && proposed.recurrence_id.is_none();
    let state = match decision {
        Some(CounterDecision::Accepted) => CounterState::Accepted,
        Some(CounterDecision::Declined) => CounterState::Declined,
        None if !single => CounterState::Unsupported,
        None if current.input().sequence > proposed.sequence => CounterState::Outdated,
        None => CounterState::Pending,
    };
    Ok(ReceivedCounter {
        proposer: proposer.clone(),
        authenticated,
        start: proposed.start.clone(),
        end: proposed.end.clone(),
        comment: proposed.comment.clone(),
        state,
    })
}

/// Suite refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CounterError {
    /// Proposition déjà traitée, dépassée ou sur une série.
    #[error("proposition qui n'est plus à traiter")]
    NotPending,
    /// L'horaire proposé ne fait pas un événement valide.
    #[error(transparent)]
    Event(#[from] EventError),
}

/// La proposition est à traiter.
pub fn ensure_pending(counter: &ReceivedCounter) -> Result<(), CounterError> {
    if counter.state == CounterState::Pending {
        Ok(())
    } else {
        Err(CounterError::NotPending)
    }
}

/// La réunion `existing` à l'horaire de la proposition `counter` acceptée.
pub fn accepted_counter(
    existing: &CalendarObject,
    counter: &ReceivedCounter,
    zones: &impl TimeZones,
) -> Result<CalendarObject, CounterError> {
    ensure_pending(counter)?;
    // Une proposition à traiter vise toujours un événement seul.
    let current = existing.master().ok_or(CounterError::NotPending)?;
    let mut input: EventInput = current.input().clone();
    let organizer = input.organizer.as_ref().map(|o| o.address.clone());
    input.end = match (&counter.end, &input.end) {
        (None, Some(EventEnd::Duration(duration))) => Some(EventEnd::Duration(*duration)),
        (end, _) => end.clone(),
    };
    input.start = counter.start.clone();
    input.sequence = input.sequence.saturating_add(1);
    for attendee in &mut input.attendees {
        if organizer
            .as_ref()
            .is_some_and(|o| same_address(o, &attendee.address))
        {
            continue;
        }
        attendee.partstat = PartStat::NeedsAction;
        attendee.rsvp = true;
    }
    let event = Event::new(input, zones)?;
    CalendarObject::single(event).map_err(|_| CounterError::NotPending)
}

#[cfg(test)]
mod tests;
