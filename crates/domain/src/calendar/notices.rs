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

use super::event::{Event, EventEnd, EventInput, EventTime};
use super::imip::itip_recipients;
use super::itip::{EventStatus, Method, main_event, same_address};
use super::object::CalendarObject;
use super::recurrence::RecurrenceEnd;
use super::series::{SeriesChange, occurrence_event};
use super::time::{Instant, SECONDS_PER_DAY, TimeZoneId};
use crate::address::EmailAddress;
use crate::compose::draft::Recipient;
use crate::ports::TimeZones;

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

/// Début et fin de l'événement : journée entière ou non, et leurs
/// instants (une durée ajoutée au début, une heure flottante lue en UTC
/// des deux côtés) ; `None` si un instant ne se calcule pas.
fn bounds(input: &EventInput, zones: &impl TimeZones) -> Option<(bool, Instant, Instant)> {
    let utc = TimeZoneId::utc();
    let start = input.start.instant(&utc, zones).ok()?;
    let all_day = matches!(input.start, EventTime::Date(_));
    let end = match &input.end {
        Some(EventEnd::At(end)) => end.instant(&utc, zones).ok()?,
        Some(EventEnd::Duration(duration)) => start.checked_add(
            i64::from(duration.days()) * SECONDS_PER_DAY + i64::from(duration.seconds()),
        )?,
        None if all_day => start.checked_add(SECONDS_PER_DAY)?,
        None => start,
    };
    Some((all_day, start, end))
}

/// Début, journée entière et fin de `before` et `after` diffèrent :
/// comparés en instants, l'horaire ne change pas quand il est seulement
/// écrit autrement (heure UTC devenue heure d'un fuseau, durée devenue
/// fin) ; sans instant calculable, comparés tels quels.
fn times_changed(before: &EventInput, after: &EventInput, zones: &impl TimeZones) -> bool {
    match (bounds(before, zones), bounds(after, zones)) {
        (Some(was), Some(now)) => was != now,
        _ => before.start != after.start || before.end != after.end,
    }
}

/// L'horaire change de `before` à `after` : début (et avec lui la
/// journée entière), fin ou durée ([`times_changed`]), répétition
/// (règle, dates ajoutées ou retirées).
fn schedule_changed(before: &EventInput, after: &EventInput, zones: &impl TimeZones) -> bool {
    times_changed(before, after, zones)
        || before.rule != after.rule
        || before.rdates != after.rdates
        || before.exdates != after.exdates
}

/// L'horaire de `event` (de l'objet modifié) change par rapport à
/// `before` : comparé à son événement d'avant (même `RECURRENCE-ID`), ou,
/// pour une occurrence nouvellement modifiée, à l'occurrence que la série
/// donnait à cette date (déplacée : son horaire change). Sans
/// correspondant, l'horaire est tenu pour changé.
fn event_rescheduled(before: &CalendarObject, event: &Event, zones: &impl TimeZones) -> bool {
    let previous = match event.recurrence_id() {
        None => before.master().cloned(),
        Some(key) => before
            .overrides()
            .iter()
            .find(|e| e.recurrence_id() == Some(key))
            .cloned()
            .or_else(|| occurrence_event(before, key, zones).ok()),
    };
    previous.is_none_or(|p| schedule_changed(p.input(), event.input(), zones))
}

/// La réunion `after`, modification de `before` dont les participants
/// sont prévenus : chaque événement (la réunion, la série ou une
/// occurrence) dont l'horaire change ([`schedule_changed`] : début,
/// journée entière, fin, répétition, date d'une occurrence) redemande une
/// réponse à ses participants hors l'organisateur
/// ([`Event::awaiting_responses`]) ; une modification mineure (titre,
/// lieu, description, lien) garde les réponses.
#[must_use]
pub fn rescheduled(
    before: &CalendarObject,
    after: &CalendarObject,
    zones: &impl TimeZones,
) -> CalendarObject {
    after.awaiting_responses(|event| event_rescheduled(before, event, zones))
}

/// Comme [`rescheduled`], pour la modification `change` de l'occurrence
/// `key` d'une série. Découpée (« celle-ci et les suivantes »), la série
/// d'origine n'est qu'écourtée : ses réponses restent ; la nouvelle série
/// redemande une réponse si son horaire diffère de celui de l'occurrence
/// `key` (début, fin) ou de la répétition d'origine (hors sa fin, recalculée
/// par le découpage).
#[must_use]
pub fn rescheduled_change(
    before: &CalendarObject,
    key: &EventTime,
    change: SeriesChange,
    zones: &impl TimeZones,
) -> SeriesChange {
    let Some(split) = change.split else {
        return SeriesChange {
            object: rescheduled(before, &change.object, zones),
            split: None,
        };
    };
    let shown = occurrence_event(before, key, zones).ok();
    let repeat = |input: &EventInput| {
        input.rule.as_ref().map(|rule| {
            let mut parts = rule.parts().clone();
            parts.end = RecurrenceEnd::Forever;
            parts
        })
    };
    let original = before.master().map(|m| repeat(m.input()));
    let split = split.awaiting_responses(|event| {
        event.recurrence_id().is_none()
            && (shown
                .as_ref()
                .is_none_or(|s| times_changed(s.input(), event.input(), zones))
                || original.as_ref() != Some(&repeat(event.input())))
    });
    SeriesChange {
        object: change.object,
        split: Some(split),
    }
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
    let event = occurrence
        .with_status(EventStatus::Cancelled)
        .with_sequence(sequence.max(occurrence.input().sequence.saturating_add(1)));
    CalendarObject::new(None, vec![event]).ok()
}

/// L'objet annulé : chaque événement au statut annulé (`CANCELLED`),
/// `SEQUENCE` incrémentée.
#[must_use]
pub fn cancelled(object: &CalendarObject) -> CalendarObject {
    let cancel = |event: &Event| {
        event
            .with_status(EventStatus::Cancelled)
            .with_sequence(event.input().sequence.saturating_add(1))
    };
    CalendarObject::new(
        object.master().map(cancel),
        object.overrides().iter().map(cancel).collect(),
    )
    .unwrap_or_else(|_| object.clone())
}

#[cfg(test)]
mod tests;
