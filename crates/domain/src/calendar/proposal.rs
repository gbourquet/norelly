//! Proposer un autre horaire pour une invitation reçue (iTIP `COUNTER`,
//! RFC 5546 § 3.2.7), et le refus de la proposition par l'organisateur
//! (`DECLINECOUNTER`, § 3.2.8), côté participant, sans E/S.
//!
//! Règles :
//! - seul un participant d'une invitation reçue propose, à l'organisateur
//!   d'une réunion qui n'est pas annulée, un horaire différent
//!   ([`propose_new_time`]) ;
//! - le message ne porte que l'événement de l'invitation (la série, ou
//!   l'occurrence reçue seule) au nouvel horaire, avec l'utilisateur
//!   pour seul participant : les autres participants ne sont pas
//!   redivulgués ; la `SEQUENCE` reste celle de l'invitation ;
//! - l'événement de l'agenda garde l'horaire de l'organisateur et retient
//!   la dernière proposition envoyée ([`SentCounter`]), qui remplace la
//!   précédente ;
//! - un refus reçu ([`counter_declined`], effet d'un `DECLINECOUNTER` dans
//!   [`super::itip::effect_of`]) ne compte que s'il vient de
//!   l'organisateur connu de l'agenda (même contrôle de l'expéditeur qu'une
//!   mise à jour : [`from_known_organizer`]), porte sur la version de l'invitation
//!   que l'agenda connaît (ou une plus récente) et répond à une
//!   proposition envoyée, pas encore refusée.

use super::edit::{DraftTimes, draft_bounds, draft_times};
use super::event::{Event, EventEnd, EventError, EventInput, EventTime};
use super::itip::updates::from_known_organizer;
use super::itip::{
    EventStatus, ItipMessage, Method, OrganizerCheck, ReceivedInvitation, main_event, same_address,
};
use super::object::CalendarObject;
use super::repeat::retimed_rule;
use super::reply::ReplyComment;
use super::time::TimeZoneId;
use crate::address::EmailAddress;
use crate::ports::TimeZones;

/// Autre horaire proposé par l'utilisateur à l'organisateur, propre au
/// poste (jamais écrit en iCalendar).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SentCounter {
    pub start: EventTime,
    pub end: EventTime,
    /// L'organisateur a refusé la proposition.
    pub declined: bool,
}

/// Proposition refusée par le domaine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProposalError {
    /// L'événement n'est pas une invitation reçue.
    #[error("événement qui n'est pas une invitation reçue")]
    NotInvited,
    /// L'utilisateur ne figure pas parmi les participants.
    #[error("utilisateur absent des participants")]
    NotAttendee,
    #[error("invitation sans organisateur")]
    NoOrganizer,
    /// L'utilisateur organise lui-même la réunion.
    #[error("réunion organisée par l'utilisateur")]
    OwnMeeting,
    #[error("réunion annulée")]
    Cancelled,
    /// L'horaire proposé est celui de l'invitation.
    #[error("horaire inchangé")]
    SameTime,
    /// Commentaire trop long ou avec un caractère de contrôle
    /// ([`super::reply::ReplyComment`]).
    #[error("commentaire invalide")]
    InvalidComment,
    /// La règle de la série ne peut suivre le nouveau début.
    #[error("répétition impossible à décaler")]
    Repeat,
    /// Horaire refusé (fin avant le début, hors bornes…).
    #[error(transparent)]
    Event(#[from] EventError),
}

/// Proposition prête à partir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterProposal {
    /// Objet du message `COUNTER`, envoyé par l'adresse `from`.
    pub counter: CalendarObject,
    /// Adresse sous laquelle l'utilisateur est invité.
    pub from: EmailAddress,
    /// L'objet de l'agenda, qui retient la proposition envoyée.
    pub marked: CalendarObject,
}

/// Proposition de l'horaire `times`, avec le commentaire validé `comment`
/// (vide, sans commentaire), pour l'invitation reçue `current` (voir les
/// règles du module).
pub fn propose_new_time(
    current: &CalendarObject,
    times: &DraftTimes,
    comment: &ReplyComment,
    zones: &impl TimeZones,
) -> Result<CounterProposal, ProposalError> {
    let main = main_event(current).ok_or(ProposalError::NotInvited)?;
    let input = main.input();
    let invitation = input.invitation.as_ref().ok_or(ProposalError::NotInvited)?;
    let own = invitation
        .invited_as
        .as_ref()
        .and_then(|own| {
            input
                .attendees
                .iter()
                .find(|a| same_address(&a.address, own))
        })
        .ok_or(ProposalError::NotAttendee)?;
    let organizer = input.organizer.as_ref().ok_or(ProposalError::NoOrganizer)?;
    if same_address(&organizer.address, &own.address) {
        return Err(ProposalError::OwnMeeting);
    }
    if input.status == Some(EventStatus::Cancelled) {
        return Err(ProposalError::Cancelled);
    }
    let (start, end) = draft_bounds(times)?;
    if start == input.start && input.end == Some(EventEnd::At(end.clone())) {
        return Err(ProposalError::SameTime);
    }

    let mut proposed = input.clone();
    let old_start = std::mem::replace(&mut proposed.start, start.clone());
    if old_start.kind() != proposed.start.kind() {
        proposed.rdates.clear();
        proposed.exdates.clear();
    }
    if let Some(rule) = proposed.rule.take() {
        proposed.rule = Some(
            retimed_rule(rule, &old_start, &proposed.start, zones)
                .map_err(|_| ProposalError::Repeat)?,
        );
    }
    proposed.end = Some(EventEnd::At(end.clone()));
    proposed.attendees = vec![own.clone()];
    comment.as_str().clone_into(&mut proposed.comment);
    let event = Event::new(proposed, zones)?;
    // Une occurrence reçue seule garde son RECURRENCE-ID.
    let counter = if event.input().recurrence_id.is_some() {
        CalendarObject::new(None, vec![event])
    } else {
        CalendarObject::single(event)
    }
    .map_err(|_| ProposalError::NotInvited)?;

    let sent = SentCounter {
        start,
        end,
        declined: false,
    };
    let from = own.address.clone();
    let marked = with_counter(current, Some(sent)).ok_or(ProposalError::NotInvited)?;
    Ok(CounterProposal {
        counter,
        from,
        marked,
    })
}

/// L'horaire proposé `counter` tel que le dialogue le présente
/// ([`super::edit::draft_times`]) : jours compris d'une journée entière,
/// sinon heures murales, une heure UTC ou flottante ramenée au fuseau
/// `user_zone` de l'utilisateur.
pub fn counter_times(
    counter: &SentCounter,
    user_zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<DraftTimes, EventError> {
    let mut input = EventInput::new("contre-proposition", counter.start.clone());
    input.end = Some(EventEnd::At(counter.end.clone()));
    draft_times(&Event::from_stored(input)?, user_zone, zones)
}

/// L'objet dont l'événement principal retient la proposition `counter`.
fn with_counter(object: &CalendarObject, counter: Option<SentCounter>) -> Option<CalendarObject> {
    let mark = |event: &Event| {
        let mut input = event.input().clone();
        let invitation = input.invitation.take()?;
        input.invitation = Some(ReceivedInvitation {
            counter: counter.clone(),
            ..invitation
        });
        Event::from_stored(input).ok()
    };
    match object.master() {
        Some(master) => CalendarObject::new(Some(mark(master)?), object.overrides().to_vec()).ok(),
        None => {
            let mut overrides = object.overrides().to_vec();
            let first = overrides.first_mut()?;
            *first = mark(first)?;
            CalendarObject::new(None, overrides).ok()
        }
    }
}

/// L'invitation `current` de l'agenda, sa proposition marquée refusée par
/// le message `message`, d'organisateur vérifié `check` d'après son
/// expéditeur ([`super::itip::check_organizer`]) ; `None` si le message
/// ne la refuse pas (voir les règles du module).
#[must_use]
pub fn counter_declined(
    current: &CalendarObject,
    message: &ItipMessage,
    check: OrganizerCheck,
) -> Option<CalendarObject> {
    if message.method() != Method::DeclineCounter || !from_known_organizer(message, current, check)
    {
        return None;
    }
    let known = main_event(current)?.input();
    let sent = known.invitation.as_ref()?.counter.as_ref()?;
    if sent.declined {
        return None;
    }
    if message.main_event()?.input().sequence < known.sequence {
        return None;
    }
    with_counter(
        current,
        Some(SentCounter {
            declined: true,
            ..sent.clone()
        }),
    )
}

#[cfg(test)]
mod tests;
