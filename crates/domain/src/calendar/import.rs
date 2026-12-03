//! Import d'un agenda (ADR-018) : plan d'import des objets lus dans un
//! fichier ([`DecodedCalendar`]), quelle que soit leur source (fichier
//! choisi, pièce jointe d'un mail) et le décodeur qui les a lus.
//!
//! Chaque objet du fichier est comparé à l'objet de même `UID` de l'agenda
//! de destination, événement par événement (l'événement principal à
//! l'événement principal, une occurrence modifiée à celle de même
//! `RECURRENCE-ID`) :
//! - un événement absent de l'agenda est ajouté ;
//! - un événement de même contenu ([`same_content`] : les horodatages
//!   `DTSTAMP`, `LAST-MODIFIED` et `CREATED` et les marques propres au
//!   poste n'en font pas partie) est ignoré ;
//! - un événement de version plus ancienne que celle de l'agenda
//!   ([`Revision`] : `SEQUENCE`, puis `DTSTAMP`, qui date la dernière
//!   révision d'un fichier sans méthode, RFC 5545 § 3.8.7.2) est ignoré :
//!   un vieux fichier n'efface jamais une modification plus récente (une
//!   modification dans Norelly incrémente la `SEQUENCE`) ;
//! - sinon, l'événement du fichier remplace celui de l'agenda, qui garde
//!   ses marques propres au poste (lien vers un mail, invitation reçue).
//!
//! Un objet dont au moins un événement est pris est mis à jour ; les
//! événements de l'agenda que le fichier ne porte pas sont gardés. Un
//! objet sans `UID` connu de l'agenda est ajouté ; un objet dont rien
//! n'est pris est ignoré, comme un `UID` répété dans le fichier. Un
//! fichier importé ne pose jamais de marque propre au poste.
//!
//! Un message d'invitation (méthode autre que `PUBLISH`, `REQUEST` ou
//! `ADD`) n'est pas un agenda : il est refusé.

use std::collections::{HashMap, HashSet};

use super::codec::{DecodedCalendar, MAX_ICALENDAR_EVENTS};
use super::event::{Event, OpaqueProperties};
use super::itip::Method;
use super::itip::updates::Revision;
use super::object::CalendarObject;
use crate::ports::CalendarStoreError;

/// Nombre maximal de tentatives d'un import : un agenda qui a changé entre
/// la lecture et l'écriture ([`plan_outdated`]) fait relire l'agenda et
/// recalculer le plan ; au-delà, l'import est abandonné sans rien écrire.
pub const MAX_CALENDAR_IMPORT_ATTEMPTS: usize = 3;

/// Import refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CalendarImportError {
    /// Aucun événement lisible dans le fichier.
    #[error("aucun événement à importer")]
    NoEvents,
    #[error("plus de {MAX_ICALENDAR_EVENTS} événements")]
    TooManyEvents,
    /// Réponse, annulation ou autre message d'invitation : il se traite
    /// depuis le mail qui le porte, pas par un import.
    #[error("message d'invitation, pas un agenda")]
    NotAnAgenda,
}

/// Ce qu'un import fera : objets ajoutés, mis à jour, ignorés.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CalendarImportCounts {
    pub added: usize,
    pub updated: usize,
    pub ignored: usize,
}

/// Plan d'import dans un agenda.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CalendarImportPlan {
    /// Nouveaux objets, dans l'ordre du fichier.
    pub create: Vec<CalendarObject>,
    /// Objets de l'agenda mis à jour (contenu complet après import), dans
    /// l'ordre du fichier.
    pub replace: Vec<CalendarObject>,
    /// Objets du fichier ignorés : déjà dans l'agenda, plus anciens que
    /// lui, ou `UID` répété dans le fichier.
    pub ignored: usize,
}

impl CalendarImportPlan {
    #[must_use]
    pub fn counts(&self) -> CalendarImportCounts {
        CalendarImportCounts {
            added: self.create.len(),
            updated: self.replace.len(),
            ignored: self.ignored,
        }
    }

    /// `true` si l'import n'écrirait rien.
    #[must_use]
    pub fn is_noop(&self) -> bool {
        self.create.is_empty() && self.replace.is_empty()
    }
}

/// Le fichier `decoded` peut-il s'importer : au moins un objet, au plus
/// [`MAX_ICALENDAR_EVENTS`] événements, pas un message d'invitation.
pub fn check_importable(decoded: &DecodedCalendar) -> Result<(), CalendarImportError> {
    if !matches!(
        decoded.method,
        None | Some(Method::Publish | Method::Request | Method::Add)
    ) {
        return Err(CalendarImportError::NotAnAgenda);
    }
    if decoded.objects.is_empty() {
        return Err(CalendarImportError::NoEvents);
    }
    let events: usize = decoded.objects.iter().map(event_count).sum();
    if events > MAX_ICALENDAR_EVENTS {
        return Err(CalendarImportError::TooManyEvents);
    }
    Ok(())
}

/// Événements d'un objet : le principal et les occurrences modifiées.
fn event_count(object: &CalendarObject) -> usize {
    usize::from(object.master().is_some()) + object.overrides().len()
}

/// `UID` des objets du fichier, une fois chacun, dans l'ordre du fichier :
/// les objets de l'agenda à lire avant [`plan_calendar_import`].
#[must_use]
pub fn import_uids(decoded: &DecodedCalendar) -> Vec<String> {
    let mut seen = HashSet::new();
    decoded
        .objects
        .iter()
        .map(CalendarObject::uid)
        .filter(|uid| seen.insert(*uid))
        .map(str::to_owned)
        .collect()
}

/// Plan d'import de `decoded` dans un agenda dont `existing` sont les
/// objets de même `UID` qu'un objet du fichier (les autres sont sans
/// effet). Refusé si [`check_importable`] le refuse.
pub fn plan_calendar_import(
    decoded: &DecodedCalendar,
    existing: &[CalendarObject],
) -> Result<CalendarImportPlan, CalendarImportError> {
    check_importable(decoded)?;
    let known: HashMap<&str, &CalendarObject> = existing.iter().map(|o| (o.uid(), o)).collect();
    let mut seen = HashSet::new();
    let mut plan = CalendarImportPlan::default();
    for incoming in &decoded.objects {
        if !seen.insert(incoming.uid()) {
            plan.ignored += 1;
            continue;
        }
        match known.get(incoming.uid()) {
            None => plan
                .create
                .push(map_events(incoming, Event::without_local_marks)),
            Some(known) => match merged(incoming, known) {
                Some(object) => plan.replace.push(object),
                None => plan.ignored += 1,
            },
        }
    }
    Ok(plan)
}

/// L'objet dont chaque événement est transformé par `f`.
fn map_events(object: &CalendarObject, f: impl Fn(&Event) -> Event) -> CalendarObject {
    let master = object.master().map(&f);
    let overrides = object.overrides().iter().map(&f).collect();
    // Mêmes UID et mêmes RECURRENCE-ID : l'objet reste valide.
    CalendarObject::new(master, overrides).unwrap_or_else(|_| object.clone())
}

/// Le pendant exact de `event` dans `known` : l'événement principal pour
/// l'événement principal, l'occurrence de même `RECURRENCE-ID` pour une
/// occurrence modifiée.
fn exact_counterpart<'a>(known: &'a CalendarObject, event: &Event) -> Option<&'a Event> {
    match event.recurrence_id() {
        None => known.master(),
        Some(key) => known
            .overrides()
            .iter()
            .find(|o| o.recurrence_id() == Some(key)),
    }
}

/// L'événement du fichier `incoming` à prendre à la place de `known` :
/// contenu différent, version au moins aussi récente.
fn supersedes(incoming: &Event, known: &Event) -> bool {
    !same_content(incoming, known) && Revision::of(incoming) >= Revision::of(known)
}

/// L'événement du fichier, avec les marques du poste de son pendant dans
/// `known` (aucune s'il n'en a pas).
fn adopted(event: &Event, known: &CalendarObject) -> Event {
    exact_counterpart(known, event).map_or_else(
        || event.without_local_marks(),
        |counterpart| event.with_local_marks_of(counterpart),
    )
}

/// L'objet de l'agenda `known` mis à jour par l'objet du fichier
/// `incoming`, ou `None` si aucun événement du fichier n'est pris. Si les
/// événements gardés et pris ne forment pas un objet valide (série
/// changée de forme, trop d'occurrences modifiées), l'objet du fichier
/// l'emporte en entier.
fn merged(incoming: &CalendarObject, known: &CalendarObject) -> Option<CalendarObject> {
    let mut taken = false;
    let mut master = known.master().cloned();
    let mut overrides = known.overrides().to_vec();
    for event in incoming.master().into_iter().chain(incoming.overrides()) {
        let slot = match event.recurrence_id() {
            None => master.as_mut(),
            Some(key) => overrides
                .iter_mut()
                .find(|o| o.recurrence_id() == Some(key)),
        };
        match slot {
            Some(slot) => {
                if supersedes(event, slot) {
                    *slot = event.with_local_marks_of(slot);
                    taken = true;
                }
            }
            None => {
                let bare = event.without_local_marks();
                if event.recurrence_id().is_some() {
                    overrides.push(bare);
                } else {
                    master = Some(bare);
                }
                taken = true;
            }
        }
    }
    if !taken {
        return None;
    }
    Some(
        CalendarObject::new(master, overrides)
            .unwrap_or_else(|_| map_events(incoming, |event| adopted(event, known))),
    )
}

/// `true` si le refus d'un import vient d'un agenda qui a changé depuis la
/// lecture qui a servi au plan : objet ajouté entre-temps
/// (`DuplicateUid`) ou supprimé (`UnknownObject`).
#[must_use]
pub fn plan_outdated(error: &CalendarStoreError) -> bool {
    matches!(
        error,
        CalendarStoreError::DuplicateUid | CalendarStoreError::UnknownObject
    )
}

/// Deux événements de même contenu : tout ce qu'ils portent, hormis leurs
/// horodatages (`DTSTAMP`, `LAST-MODIFIED`, `CREATED`) et leurs marques
/// propres au poste.
#[must_use]
pub fn same_content(a: &Event, b: &Event) -> bool {
    comparable(a) == comparable(b)
}

/// Propriétés qui datent une version, sans rien dire de l'événement.
const REVISION_STAMPS: [&str; 3] = ["DTSTAMP", "LAST-MODIFIED", "CREATED"];

/// Ce qui fait le contenu d'un événement ([`same_content`]).
fn comparable(event: &Event) -> super::event::EventInput {
    let mut input = event.without_local_marks().into_input();
    input.stamp = None;
    input.extra = without_revision_stamps(&input.extra);
    input
}

/// Les propriétés inconnues sans leurs horodatages ([`REVISION_STAMPS`],
/// nom suivi de `:` ou `;`, casse indifférente), lignes repliées
/// comprises ; les sous-composants (rappels) sont gardés tels quels.
fn without_revision_stamps(extra: &OpaqueProperties) -> OpaqueProperties {
    let is_stamp = |line: &str| {
        REVISION_STAMPS.iter().any(|name| {
            line.get(..name.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(name))
                && matches!(line.as_bytes().get(name.len()), Some(b':' | b';'))
        })
    };
    let mut kept = String::with_capacity(extra.as_str().len());
    let mut depth = 0_usize;
    let mut skipping = false;
    for line in extra.as_str().split_inclusive('\n') {
        if line.starts_with([' ', '\t']) {
            // Suite repliée de la ligne précédente.
            if !skipping {
                kept.push_str(line);
            }
            continue;
        }
        let content = line.trim_end_matches(['\r', '\n']);
        let starts = |prefix: &str| {
            content
                .get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        };
        if starts("BEGIN:") {
            depth += 1;
        } else if starts("END:") {
            depth = depth.saturating_sub(1);
        }
        skipping = depth == 0 && is_stamp(content);
        if !skipping {
            kept.push_str(line);
        }
    }
    // Plus court que l'original : toujours dans la borne.
    OpaqueProperties::new(kept).unwrap_or_else(|_| extra.clone())
}

#[cfg(test)]
mod tests;
