//! Réponses reçues par l'organisateur d'une réunion (`REPLY`, RFC 5546
//! § 3.2.3).
//!
//! Un participant répond (accepte, peut-être, refuse, délègue) : sa
//! réponse (`PARTSTAT`) est reportée dans l'événement de l'agenda de
//! l'organisateur ([`replied`]), à ces conditions :
//! - l'utilisateur organise l'événement (son organisateur est l'une des
//!   adresses du compte) ;
//! - l'expéditeur du message est le participant qui répond, comme pour
//!   l'organisateur d'une invitation ([`super::check_organizer`]) : un
//!   seul expéditeur, non falsifié d'après le serveur du compte ;
//! - ce participant figure déjà parmi ceux de l'événement : une réponse
//!   n'ajoute jamais de participant.
//!
//! Une réponse à toute la série vaut pour la série et pour ses
//! occurrences modifiées où il figure ; une réponse à une occurrence
//! (`RECURRENCE-ID`) ne vaut que pour l'occurrence modifiée de même clé.

use super::{ItipMessage, Method, PartStat, main_event, same_address};
use crate::address::EmailAddress;
use crate::calendar::event::Event;
use crate::calendar::object::CalendarObject;
use crate::mailbox::Correspondent;
use crate::sender_auth::SenderAuth;

/// L'objet `existing` de l'agenda du compte d'adresses `own`, mis à jour
/// par la réponse `message` reçue de `from` (authentification `auth`) ;
/// `None` si la réponse est écartée ou ne change rien.
#[must_use]
pub fn replied(
    existing: &CalendarObject,
    message: &ItipMessage,
    own: &[EmailAddress],
    from: &[Correspondent],
    auth: SenderAuth,
) -> Option<CalendarObject> {
    if message.method() != Method::Reply || !organized_by(existing, own) {
        return None;
    }
    let sender = sender(from, auth)?;
    let mut master = existing.master().cloned();
    let mut overrides = existing.overrides().to_vec();
    let mut changed = false;
    let answers = message
        .object()
        .master()
        .into_iter()
        .chain(message.object().overrides());
    for answer in answers {
        let Some(partstat) = answer_of(answer, &sender) else {
            continue;
        };
        match answer.recurrence_id() {
            None => {
                for event in master.iter_mut().chain(overrides.iter_mut()) {
                    changed |= set_partstat(event, &sender, partstat);
                }
            }
            Some(key) => {
                for event in overrides
                    .iter_mut()
                    .filter(|e| e.recurrence_id() == Some(key))
                {
                    changed |= set_partstat(event, &sender, partstat);
                }
            }
        }
    }
    if !changed {
        return None;
    }
    CalendarObject::new(master, overrides).ok()
}

/// L'utilisateur organise l'objet : son organisateur est l'une des
/// adresses `own` du compte.
#[must_use]
pub fn organized_by(object: &CalendarObject, own: &[EmailAddress]) -> bool {
    main_event(object)
        .and_then(|e| e.input().organizer.as_ref())
        .is_some_and(|o| own.iter().any(|a| same_address(a, &o.address)))
}

/// Adresse de l'expéditeur d'une réponse : un seul expéditeur, d'adresse
/// valide, que le serveur du compte n'a pas constaté falsifié.
fn sender(from: &[Correspondent], auth: SenderAuth) -> Option<EmailAddress> {
    if auth == SenderAuth::Fail {
        return None;
    }
    let [from] = from else {
        return None;
    };
    EmailAddress::parse(&from.address).ok()
}

/// Réponse de `sender` dans l'événement `answer` d'une réponse reçue.
fn answer_of(answer: &Event, sender: &EmailAddress) -> Option<PartStat> {
    answer
        .input()
        .attendees
        .iter()
        .find(|a| same_address(&a.address, sender))
        .map(|a| a.partstat)
}

/// Reporte la réponse `partstat` du participant `who` dans `event`, s'il
/// y figure ; `true` si l'événement change.
fn set_partstat(event: &mut Event, who: &EmailAddress, partstat: PartStat) -> bool {
    let mut input = event.input().clone();
    let Some(attendee) = input
        .attendees
        .iter_mut()
        .find(|a| same_address(&a.address, who))
    else {
        return false;
    };
    if attendee.partstat == partstat {
        return false;
    }
    attendee.partstat = partstat;
    match Event::from_stored(input) {
        Ok(updated) => {
            *event = updated;
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests;
