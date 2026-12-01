//! Prévenir les participants d'une réunion que l'utilisateur organise,
//! quand il la modifie ou la supprime (RFC 5546 § 3.2.2, § 3.2.5).
//!
//! L'interface demande à l'utilisateur s'il veut prévenir les
//! participants ([`notifiable`] : il organise la réunion, et elle a des
//! participants) ; s'il accepte, les messages à envoyer sont :
//! - modification ([`update_notices`]) : la réunion modifiée (`REQUEST`,
//!   `SEQUENCE` déjà incrémentée par [`super::edit`] ou
//!   [`super::series`]) à tous ses participants ; la nouvelle série née
//!   d'un découpage (« celui-ci et les suivants ») à ses participants ;
//!   l'annulation (`CANCEL`) aux participants retirés ;
//! - suppression ([`deletion_notices`]) : l'annulation de toute la
//!   réunion ; d'une occurrence seule, l'annulation de cette occurrence
//!   (`RECURRENCE-ID`) ; d'une occurrence et des suivantes, la série
//!   écourtée (`REQUEST`).
//!
//! Les messages sont ensuite validés par [`super::imip::ItipMail`].

use super::event::Event;
use super::imip::itip_recipients;
use super::itip::{EventStatus, Method, main_event, same_address};
use super::object::CalendarObject;
use crate::address::EmailAddress;
use crate::compose::draft::Recipient;

/// Message à envoyer aux participants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub method: Method,
    pub object: CalendarObject,
    pub to: Vec<Recipient>,
}

/// L'utilisateur, d'adresses `own`, peut prévenir les participants de
/// `object` : il en est l'organisateur, et elle a au moins un autre
/// participant.
#[must_use]
pub fn notifiable(object: &CalendarObject, own: &[EmailAddress]) -> bool {
    organizer(object).is_some_and(|o| {
        own.iter().any(|a| same_address(a, o)) && !recipients(object, o).is_empty()
    })
}

/// Adresse de l'organisateur de l'objet.
fn organizer(object: &CalendarObject) -> Option<&EmailAddress> {
    main_event(object)
        .and_then(|e| e.input().organizer.as_ref())
        .map(|o| &o.address)
}

/// Participants de l'objet, hors l'organisateur `from`.
fn recipients(object: &CalendarObject, from: &EmailAddress) -> Vec<Recipient> {
    itip_recipients(Method::Request, object, from)
}

/// Message `method` portant `object` à ses participants, s'il en a.
fn notice(method: Method, object: CalendarObject, from: &EmailAddress) -> Option<Notice> {
    let to = recipients(&object, from);
    (!to.is_empty()).then_some(Notice { method, object, to })
}

/// La réunion `object` mise à jour (`REQUEST`) pour tous ses participants
/// hors l'organisateur ; `None` sans organisateur ni participant. Seul
/// message d'une réunion modifiée envoyé à tous (modification prévenue,
/// proposition d'horaire acceptée).
#[must_use]
pub fn update_request(object: &CalendarObject) -> Option<Notice> {
    notice(Method::Request, object.clone(), organizer(object)?)
}

/// Messages qui préviennent de la modification de `before` en `after`
/// (et de la nouvelle série `split` d'un découpage).
#[must_use]
pub fn update_notices(
    before: &CalendarObject,
    after: &CalendarObject,
    split: Option<&CalendarObject>,
) -> Vec<Notice> {
    let Some(from) = organizer(after).or_else(|| organizer(before)) else {
        return Vec::new();
    };
    let mut notices: Vec<Notice> = update_request(after)
        .into_iter()
        .chain(split.and_then(|s| notice(Method::Request, s.clone(), from)))
        .collect();
    let kept: Vec<Recipient> = recipients(after, from)
        .into_iter()
        .chain(split.map(|s| recipients(s, from)).unwrap_or_default())
        .collect();
    let removed: Vec<Recipient> = recipients(before, from)
        .into_iter()
        .filter(|r| !kept.iter().any(|k| same_address(k.address(), r.address())))
        .collect();
    if !removed.is_empty() {
        notices.push(Notice {
            method: Method::Cancel,
            object: cancelled(before),
            to: removed,
        });
    }
    notices
}

/// Suppression choisie par l'utilisateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deletion<'a> {
    /// Toute la réunion (ou toute la série).
    Whole,
    /// L'occurrence `occurrence` seule ; `rest` : la série qui reste.
    Occurrence {
        rest: &'a CalendarObject,
        occurrence: &'a Event,
    },
    /// Une occurrence et les suivantes ; `rest` : la série écourtée.
    Following { rest: &'a CalendarObject },
}

/// Messages qui préviennent de la suppression `deletion` dans `before`.
#[must_use]
pub fn deletion_notices(before: &CalendarObject, deletion: Deletion<'_>) -> Vec<Notice> {
    let Some(from) = organizer(before) else {
        return Vec::new();
    };
    let sent = match deletion {
        Deletion::Whole => notice(Method::Cancel, cancelled(before), from),
        Deletion::Following { rest } => notice(Method::Request, rest.clone(), from),
        Deletion::Occurrence { rest, occurrence } => {
            let sequence = main_event(rest).map_or(0, |e| e.input().sequence);
            cancelled_occurrence(occurrence, sequence)
                .and_then(|object| notice(Method::Cancel, object, from))
        }
    };
    sent.into_iter().collect()
}

/// L'occurrence `occurrence` annulée seule (`RECURRENCE-ID`), de
/// `SEQUENCE` au moins `sequence` (celle de la série qui reste).
fn cancelled_occurrence(occurrence: &Event, sequence: u32) -> Option<CalendarObject> {
    occurrence.recurrence_id()?;
    let mut input = occurrence.input().clone();
    input.status = Some(EventStatus::Cancelled);
    input.sequence = sequence.max(input.sequence.saturating_add(1));
    let event = Event::from_stored(input).ok()?;
    CalendarObject::new(None, vec![event]).ok()
}

/// L'objet annulé : chaque événement au statut annulé (`CANCELLED`),
/// `SEQUENCE` incrémentée.
#[must_use]
pub fn cancelled(object: &CalendarObject) -> CalendarObject {
    let cancel = |event: &Event| {
        let mut input = event.input().clone();
        input.status = Some(EventStatus::Cancelled);
        input.sequence = input.sequence.saturating_add(1);
        Event::from_stored(input).unwrap_or_else(|_| event.clone())
    };
    CalendarObject::new(
        object.master().map(cancel),
        object.overrides().iter().map(cancel).collect(),
    )
    .unwrap_or_else(|_| object.clone())
}

#[cfg(test)]
mod tests;
