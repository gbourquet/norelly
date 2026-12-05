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
//!   ses marques propres au poste (lien vers un mail).
//!
//! Un objet dont au moins un événement est pris est mis à jour ; les
//! événements de l'agenda que le fichier ne porte pas sont gardés. Un
//! objet sans `UID` connu de l'agenda est ajouté ; un objet dont rien
//! n'est pris est ignoré, comme un `UID` répété dans le fichier. Un
//! fichier importé ne pose jamais de marque propre au poste.
//!
//! Certains objets de l'agenda ne sont jamais remplacés par un import
//! (comptés ignorés), selon sa source ([`ImportSource`]) :
//! - quelle que soit la source, un objet reçu par invitation : seuls les
//!   messages de son organisateur le mettent à jour (contrôles iTIP) ;
//! - d'une pièce jointe de mail (écrite par son expéditeur, qui peut
//!   connaître l'`UID` d'un objet de l'agenda), tout objet qui a un
//!   organisateur ou des participants, dans l'agenda ou dans le fichier,
//!   sur l'un quelconque de ses événements (principal ou occurrence
//!   modifiée) : une pièce jointe ne met à jour qu'un rendez-vous
//!   personnel (billet, réservation).
//!
//! Une pièce jointe n'apporte jamais les rappels de son expéditeur : un
//! objet ajouté n'en a aucun, un objet remplacé garde ceux de
//! l'utilisateur. Un fichier choisi par l'utilisateur garde les siens
//! (sauvegarde réimportée).
//!
//! [`count_calendar_import`] donne les chiffres du plan sans construire
//! les objets à écrire, pour l'aperçu de chaque agenda de destination.
//!
//! Un message d'invitation (méthode autre que `PUBLISH`, `REQUEST` ou
//! `ADD`) n'est pas un agenda : il est refusé.

use std::collections::{HashMap, HashSet};

use super::codec::{DecodedCalendar, MAX_ICALENDAR_EVENTS};
use super::event::{Event, OpaqueProperties};
use super::itip::updates::Revision;
use super::itip::{Method, main_event};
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

/// D'où viennent les objets importés.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportSource {
    /// Fichier choisi par l'utilisateur dans le sélecteur du système.
    File,
    /// Pièce jointe d'un mail reçu, écrite par son expéditeur.
    MailAttachment,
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
    check_method(decoded)?;
    if decoded.objects.is_empty() {
        return Err(CalendarImportError::NoEvents);
    }
    let events: usize = decoded.objects.iter().map(event_count).sum();
    if events > MAX_ICALENDAR_EVENTS {
        return Err(CalendarImportError::TooManyEvents);
    }
    Ok(())
}

/// Un message d'invitation (méthode autre que `PUBLISH`, `REQUEST` ou
/// `ADD`) n'est pas un agenda.
fn check_method(decoded: &DecodedCalendar) -> Result<(), CalendarImportError> {
    if matches!(
        decoded.method,
        None | Some(Method::Publish | Method::Request | Method::Add)
    ) {
        Ok(())
    } else {
        Err(CalendarImportError::NotAnAgenda)
    }
}

/// Le fichier `decoded` peut-il s'importer, ses tâches comprises : comme
/// [`check_importable`], mais un fichier qui ne porte que des tâches
/// s'importe aussi.
pub fn check_file_importable(decoded: &DecodedCalendar) -> Result<(), CalendarImportError> {
    if decoded.objects.is_empty() && !decoded.tasks.tasks.is_empty() {
        return check_method(decoded);
    }
    check_importable(decoded)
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

impl ImportSource {
    /// L'objet de l'agenda `known` ne se remplace jamais par l'objet
    /// `incoming` de cette source :
    /// - un objet reçu par invitation (un de ses événements en porte la
    ///   marque) ne change que par les messages de son organisateur,
    ///   jamais par un import : sa marque garderait la réponse destinée à
    ///   l'organisateur annoncé par le fichier ;
    /// - une pièce jointe ne touche qu'aux objets sans organisateur ni
    ///   participants ([`is_meeting`]), dans l'agenda comme dans le
    ///   fichier : son expéditeur ne modifie ni une réunion de
    ///   l'utilisateur ni un rendez-vous organisé par un tiers.
    fn protects(self, incoming: &CalendarObject, known: &CalendarObject) -> bool {
        let received = events(known).any(|event| event.input().invitation.is_some());
        received
            || match self {
                Self::File => false,
                Self::MailAttachment => is_meeting(known) || is_meeting(incoming),
            }
    }

    /// L'événement du fichier `event` tel que l'agenda le garde, à la
    /// place de `known` s'il y en a un : sans marque propre au poste
    /// (celles de `known` reprises) ; d'une pièce jointe, sans les rappels
    /// de l'expéditeur (ceux que l'utilisateur a mis à `known` repris).
    fn adopt(self, event: &Event, known: Option<&Event>) -> Event {
        match (self, known) {
            (Self::File, None) => event.without_local_marks(),
            (Self::File, Some(known)) => event.with_local_marks_of(known),
            (Self::MailAttachment, None) => event.without_local_marks().without_reminders(),
            (Self::MailAttachment, Some(known)) => event
                .without_reminders()
                .with_reminders_of(known)
                .with_local_marks_of(known),
        }
    }

    /// L'événement du fichier `event` tel que l'agenda le garderait à la
    /// place de `known`, s'il le remplace : version au moins aussi
    /// récente ([`Revision`]), contenu différent une fois adopté.
    fn supersedes(self, event: &Event, known: &Event) -> Option<Event> {
        if Revision::of(event) < Revision::of(known) {
            return None;
        }
        let adopted = self.adopt(event, Some(known));
        (!same_content(&adopted, known)).then_some(adopted)
    }
}

/// Événements d'un objet : le principal puis les occurrences modifiées.
fn events(object: &CalendarObject) -> impl Iterator<Item = &Event> {
    object.master().into_iter().chain(object.overrides())
}

/// Un des événements de `object` (principal ou occurrence modifiée) a un
/// organisateur ou des participants.
fn is_meeting(object: &CalendarObject) -> bool {
    events(object).any(|event| {
        let input = event.input();
        input.organizer.is_some() || !input.attendees.is_empty()
    })
}

/// Ce que l'import fait d'un objet du fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Add,
    Update,
    Ignore,
}

/// Plan d'import de `decoded`, venu de `source`, dans un agenda dont
/// `existing` sont les objets de même `UID` qu'un objet du fichier (les
/// autres sont sans effet). Refusé si [`check_importable`] le refuse.
pub fn plan_calendar_import(
    decoded: &DecodedCalendar,
    existing: &[CalendarObject],
    source: ImportSource,
) -> Result<CalendarImportPlan, CalendarImportError> {
    let mut plan = CalendarImportPlan::default();
    let known: Vec<&CalendarObject> = existing.iter().collect();
    walk(decoded, &known, source, |incoming, known, fate| {
        match (fate, known) {
            (Fate::Add, _) => plan
                .create
                .push(map_events(incoming, |event| source.adopt(event, None))),
            (Fate::Update, Some(known)) => plan.replace.push(merged(incoming, known, source)),
            (Fate::Update, None) | (Fate::Ignore, _) => plan.ignored += 1,
        }
    })?;
    Ok(plan)
}

/// Nombre maximal de titres d'objets de l'agenda mis à jour donnés par
/// [`count_calendar_import`].
pub const MAX_UPDATED_TITLES: usize = 5;

/// Bilan d'un import, sans les objets à écrire.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CalendarImportSummary {
    pub counts: CalendarImportCounts,
    /// Titres des objets de l'agenda que l'import modifierait (titre de
    /// leur événement principal, tel que l'agenda le montre), dans l'ordre
    /// du fichier, au plus [`MAX_UPDATED_TITLES`].
    pub updated_titles: Vec<String>,
}

/// Bilan de l'import de `decoded`, venu de `source`, dans un agenda dont
/// `existing` sont les objets de même `UID` qu'un objet du fichier : les
/// mêmes chiffres que [`plan_calendar_import`], sans construire les objets
/// à écrire ni copier ceux de l'agenda.
pub fn count_calendar_import(
    decoded: &DecodedCalendar,
    existing: &[&CalendarObject],
    source: ImportSource,
) -> Result<CalendarImportSummary, CalendarImportError> {
    let mut summary = CalendarImportSummary::default();
    walk(decoded, existing, source, |_, known, fate| match fate {
        Fate::Add => summary.counts.added += 1,
        Fate::Update => {
            summary.counts.updated += 1;
            if summary.updated_titles.len() < MAX_UPDATED_TITLES
                && let Some(event) = known.and_then(main_event)
            {
                summary.updated_titles.push(event.input().title.clone());
            }
        }
        Fate::Ignore => summary.counts.ignored += 1,
    })?;
    Ok(summary)
}

/// Parcourt les objets du fichier dans l'ordre et décide de chacun, passé
/// à `visit` avec son pendant dans l'agenda : un `UID` répété est ignoré,
/// un objet absent de l'agenda ajouté, un objet de l'agenda protégé
/// ([`ImportSource::protects`]) ignoré, sinon mis à jour si au moins un
/// événement du fichier est pris ([`takes`]).
fn walk<'a>(
    decoded: &'a DecodedCalendar,
    existing: &[&'a CalendarObject],
    source: ImportSource,
    mut visit: impl FnMut(&'a CalendarObject, Option<&'a CalendarObject>, Fate),
) -> Result<(), CalendarImportError> {
    check_importable(decoded)?;
    let known: HashMap<&str, &CalendarObject> = existing.iter().map(|o| (o.uid(), *o)).collect();
    let mut seen = HashSet::new();
    for incoming in &decoded.objects {
        let counterpart = known.get(incoming.uid()).copied();
        let fate = if !seen.insert(incoming.uid()) {
            Fate::Ignore
        } else {
            match counterpart {
                None => Fate::Add,
                Some(known) if source.protects(incoming, known) => Fate::Ignore,
                Some(known) if takes(incoming, known, source) => Fate::Update,
                Some(_) => Fate::Ignore,
            }
        };
        visit(incoming, counterpart, fate);
    }
    Ok(())
}

/// Au moins un événement du fichier `incoming` est pris à la place de son
/// pendant dans `known`, ou ajouté s'il n'en a pas.
fn takes(incoming: &CalendarObject, known: &CalendarObject, source: ImportSource) -> bool {
    events(incoming).any(|event| match exact_counterpart(known, event) {
        Some(slot) => source.supersedes(event, slot).is_some(),
        None => true,
    })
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

/// L'objet de l'agenda `known` mis à jour par l'objet du fichier
/// `incoming` (au moins un de ses événements est pris, [`takes`]). Si les
/// événements gardés et pris ne forment pas un objet valide (série
/// changée de forme, trop d'occurrences modifiées), l'objet du fichier
/// l'emporte en entier.
fn merged(
    incoming: &CalendarObject,
    known: &CalendarObject,
    source: ImportSource,
) -> CalendarObject {
    let mut master = known.master().cloned();
    let mut overrides = known.overrides().to_vec();
    for event in events(incoming) {
        let slot = match event.recurrence_id() {
            None => master.as_mut(),
            Some(key) => overrides
                .iter_mut()
                .find(|o| o.recurrence_id() == Some(key)),
        };
        match slot {
            Some(slot) => {
                if let Some(adopted) = source.supersedes(event, slot) {
                    *slot = adopted;
                }
            }
            None => {
                let bare = source.adopt(event, None);
                if event.recurrence_id().is_some() {
                    overrides.push(bare);
                } else {
                    master = Some(bare);
                }
            }
        }
    }
    CalendarObject::new(master, overrides).unwrap_or_else(|_| {
        map_events(incoming, |event| {
            source.adopt(event, exact_counterpart(known, event))
        })
    })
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
pub(crate) fn without_revision_stamps(extra: &OpaqueProperties) -> OpaqueProperties {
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
