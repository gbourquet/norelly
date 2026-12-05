//! Import des tâches d'un fichier iCalendar (VTODO), lues avec ses
//! événements ([`crate::calendar::codec::DecodedTasks`]) : mêmes règles
//! que l'import d'un agenda ([`crate::calendar::import`]), tâche par
//! tâche, dans une liste de destination.
//!
//! Chaque tâche du fichier est comparée à la tâche de même `UID` de la
//! liste :
//! - une tâche absente de la liste est ajoutée ;
//! - une tâche de même contenu ([`same_task_content`] : les horodatages
//!   `DTSTAMP`, `LAST-MODIFIED` et `CREATED` n'en font pas partie) est
//!   ignorée ;
//! - une tâche de version plus ancienne que celle de la liste
//!   ([`task_revision`] : `SEQUENCE`, puis `DTSTAMP`, comme un événement)
//!   est ignorée : un vieux fichier n'efface jamais une version plus
//!   récente ;
//! - sinon, la tâche du fichier remplace celle de la liste, qui garde son
//!   lien vers un mail (propre au poste ; un fichier n'en pose jamais) ;
//! - un `UID` répété dans le fichier est ignoré.
//!
//! D'une pièce jointe de mail (écrite par son expéditeur, qui peut
//! connaître l'`UID` d'une tâche de l'utilisateur), une tâche de la liste
//! n'est jamais remplacée (comptée ignorée) : seules les nouvelles tâches
//! sont ajoutées, sans les rappels (`VALARM`) de l'expéditeur. Un fichier
//! choisi par l'utilisateur garde les siens (sauvegarde réimportée).
//!
//! De même, une pièce jointe ne touche pas à l'arborescence des tâches de
//! l'utilisateur : une nouvelle tâche ne reste sous sa parente que si
//! celle-ci est ajoutée par le même import (sinon, premier niveau), et une
//! nouvelle tâche dont l'`UID` est déjà cité comme parente par une tâche
//! de la liste est ignorée plutôt que de la prendre sous elle (et de
//! l'emporter à sa suppression). Ignorer garde le réimport sans effet ;
//! un `UID` neuf le ferait au contraire ajouter à chaque fois.

use std::collections::{HashMap, HashSet};

use crate::calendar::event::OpaqueProperties;
use crate::calendar::freebusy::parse_utc;
use crate::calendar::import::{CalendarImportCounts, ImportSource, without_revision_stamps};
use crate::calendar::itip::updates::Revision;
use crate::ports::TaskStoreError;

use super::task::Task;

/// Version d'une tâche : `SEQUENCE` et `DTSTAMP` de ses propriétés gardées
/// telles quelles (au premier niveau, hors rappels), comme pour un
/// événement ([`Revision`]). Une valeur absente ou illisible compte pour
/// une version zéro, sans horodatage.
#[must_use]
pub fn task_revision(task: &Task) -> Revision {
    revision_of(task.input().extra.as_str())
}

/// Version lue dans les propriétés gardées `extra` ([`task_revision`]).
fn revision_of(extra: &str) -> Revision {
    let mut revision = Revision {
        sequence: 0,
        stamp: None,
    };
    let mut sequence_seen = false;
    let mut stamp_seen = false;
    for line in top_level_lines(extra) {
        let Some((head, value)) = line.split_once(':') else {
            continue;
        };
        let name = head.split(';').next().unwrap_or_default();
        if name.eq_ignore_ascii_case("SEQUENCE") && !sequence_seen {
            sequence_seen = true;
            revision.sequence = value.trim().parse().unwrap_or(0);
        } else if name.eq_ignore_ascii_case("DTSTAMP") && !stamp_seen {
            stamp_seen = true;
            revision.stamp = parse_utc(value.trim());
        }
    }
    revision
}

/// Lignes de premier niveau du texte opaque `extra` (hors
/// sous-composants), lignes repliées recollées.
fn top_level_lines(extra: &str) -> Vec<String> {
    let starts = |line: &str, prefix: &str| {
        line.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    let mut lines: Vec<String> = Vec::new();
    let mut depth = 0_usize;
    let mut continuing = false;
    for physical in extra.split_inclusive('\n') {
        let content = physical.trim_end_matches(['\r', '\n']);
        if let Some(rest) = content.strip_prefix([' ', '\t']) {
            if continuing && let Some(last) = lines.last_mut() {
                last.push_str(rest);
            }
            continue;
        }
        continuing = false;
        if starts(content, "BEGIN:") {
            depth += 1;
        } else if starts(content, "END:") {
            depth = depth.saturating_sub(1);
        } else if depth == 0 {
            lines.push(content.to_owned());
            continuing = true;
        }
    }
    lines
}

/// Propriétés gardées `extra` d'une tâche modifiée ici : sa `SEQUENCE` de
/// premier niveau (repliée ou non) remplacée par la suivante, écrite en
/// dernier ; le reste, rappels compris, tel quel. Une modification locale
/// est ainsi plus récente que toute sauvegarde déjà faite (réimport). Au
/// delà de la taille permise, `extra` est rendu tel quel.
#[must_use]
pub(crate) fn next_sequence(extra: &OpaqueProperties) -> OpaqueProperties {
    let raw = extra.as_str();
    let next = revision_of(raw).sequence.saturating_add(1);
    let starts = |line: &str, prefix: &str| {
        line.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    // Lignes logiques : une ligne et ses suites repliées.
    let mut groups: Vec<Vec<&str>> = Vec::new();
    for physical in raw.split_inclusive('\n') {
        if physical.starts_with([' ', '\t'])
            && let Some(group) = groups.last_mut()
        {
            group.push(physical);
        } else {
            groups.push(vec![physical]);
        }
    }
    let mut kept = String::with_capacity(raw.len() + 24);
    let mut depth = 0_usize;
    for group in groups {
        let logical: String = group
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let line = line.trim_end_matches(['\r', '\n']);
                if i == 0 { line } else { &line[1..] }
            })
            .collect();
        let mut drop = false;
        if starts(&logical, "BEGIN:") {
            depth += 1;
        } else if starts(&logical, "END:") {
            depth = depth.saturating_sub(1);
        } else if depth == 0 {
            let name = logical.split([':', ';']).next().unwrap_or_default();
            drop = name.eq_ignore_ascii_case("SEQUENCE");
        }
        if !drop {
            group.iter().for_each(|line| kept.push_str(line));
        }
    }
    if !kept.is_empty() && !kept.ends_with('\n') {
        kept.push_str("\r\n");
    }
    kept.push_str(&format!("SEQUENCE:{next}\r\n"));
    OpaqueProperties::new(kept).unwrap_or_else(|_| extra.clone())
}

/// Deux tâches de même contenu : tout ce qu'elles portent, hormis leurs
/// horodatages (`DTSTAMP`, `LAST-MODIFIED`, `CREATED`).
#[must_use]
pub fn same_task_content(a: &Task, b: &Task) -> bool {
    comparable(a) == comparable(b)
}

fn comparable(task: &Task) -> super::task::TaskInput {
    let mut input = task.input().clone();
    input.extra = without_revision_stamps(&input.extra);
    input
}

/// Plan d'import des tâches dans une liste.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskImportPlan {
    /// Nouvelles tâches, dans l'ordre du fichier.
    pub create: Vec<Task>,
    /// Tâches de la liste remplacées (contenu complet après import, même
    /// `UID`), dans l'ordre du fichier.
    pub replace: Vec<Task>,
    /// Tâches du fichier ignorées : déjà dans la liste, plus anciennes
    /// qu'elle, protégées, ou `UID` répété dans le fichier.
    pub ignored: usize,
}

impl TaskImportPlan {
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

/// La tâche du fichier `task` telle que la liste la garde, à la place de
/// `known` s'il y en a une : jamais de lien vers un mail venu du fichier
/// (celui de `known` repris) ; d'une pièce jointe, sans les rappels de
/// l'expéditeur.
fn adopt(task: &Task, known: Option<&Task>, source: ImportSource) -> Task {
    let link = known.and_then(|known| known.input().mail_link.clone());
    let task = task.with_mail_link(link);
    match source {
        ImportSource::File => task,
        ImportSource::MailAttachment => task.without_reminders(),
    }
}

/// Ce que l'import fait d'une tâche du fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Add,
    Update,
    Ignore,
}

/// Parcourt les tâches du fichier dans l'ordre et décide de chacune.
/// `parents` : `UID` cités comme parente par une tâche de la liste ; d'une
/// pièce jointe, une nouvelle tâche qui en porte un est ignorée (elle
/// prendrait sous elle une tâche de l'utilisateur).
fn walk<'a>(
    incoming: &'a [Task],
    existing: &[&Task],
    parents: &[&str],
    source: ImportSource,
    mut visit: impl FnMut(&'a Task, Option<&Task>, Fate),
) {
    let known: HashMap<&str, &Task> = existing.iter().map(|t| (t.uid(), *t)).collect();
    let cited: HashSet<&str> = parents.iter().copied().collect();
    let mut seen = HashSet::new();
    for task in incoming {
        let fate = if !seen.insert(task.uid()) {
            Fate::Ignore
        } else {
            match known.get(task.uid()) {
                None if source == ImportSource::MailAttachment && cited.contains(task.uid()) => {
                    Fate::Ignore
                }
                None => Fate::Add,
                Some(_) if source == ImportSource::MailAttachment => Fate::Ignore,
                Some(known) if task_revision(task) < task_revision(known) => Fate::Ignore,
                Some(known) if same_task_content(&adopt(task, Some(known), source), known) => {
                    Fate::Ignore
                }
                Some(_) => Fate::Update,
            }
        };
        visit(task, known.get(task.uid()).copied(), fate);
    }
}

/// Plan d'import des tâches `incoming`, venues de `source`, dans une liste
/// dont `existing` sont les tâches de même `UID` qu'une tâche du fichier
/// (les autres sont sans effet) et `parents` les `UID` cités comme parente
/// par ses tâches (seuls comptent ceux du fichier).
///
/// D'une pièce jointe, une nouvelle tâche ne garde sa parente que si
/// celle-ci est ajoutée par le même import ; sinon (parente hors du
/// fichier, ou déjà dans la liste) elle va au premier niveau : le fichier
/// ne place rien sous une tâche de l'utilisateur.
#[must_use]
pub fn plan_task_import(
    incoming: &[Task],
    existing: &[Task],
    parents: &[&str],
    source: ImportSource,
) -> TaskImportPlan {
    let existing: Vec<&Task> = existing.iter().collect();
    let mut plan = TaskImportPlan::default();
    walk(
        incoming,
        &existing,
        parents,
        source,
        |task, known, fate| match fate {
            Fate::Add => plan.create.push(adopt(task, None, source)),
            Fate::Update => plan.replace.push(adopt(task, known, source)),
            Fate::Ignore => plan.ignored += 1,
        },
    );
    if source == ImportSource::MailAttachment {
        let added: HashSet<String> = plan.create.iter().map(|t| t.uid().to_owned()).collect();
        for task in &mut plan.create {
            if task.parent().is_some_and(|parent| !added.contains(parent)) {
                *task = task.without_parent();
            }
        }
    }
    plan
}

/// Chiffres de [`plan_task_import`], sans construire les tâches à écrire,
/// pour l'aperçu de chaque liste de destination.
#[must_use]
pub fn count_task_import(
    incoming: &[Task],
    existing: &[&Task],
    parents: &[&str],
    source: ImportSource,
) -> CalendarImportCounts {
    let mut counts = CalendarImportCounts::default();
    walk(
        incoming,
        existing,
        parents,
        source,
        |_, _, fate| match fate {
            Fate::Add => counts.added += 1,
            Fate::Update => counts.updated += 1,
            Fate::Ignore => counts.ignored += 1,
        },
    );
    counts
}

/// `UID` des tâches du fichier, une fois chacun, dans l'ordre du fichier :
/// les tâches de la liste à lire avant [`plan_task_import`].
#[must_use]
pub fn task_import_uids(incoming: &[Task]) -> Vec<String> {
    let mut seen = HashSet::new();
    incoming
        .iter()
        .map(Task::uid)
        .filter(|uid| seen.insert(*uid))
        .map(str::to_owned)
        .collect()
}

/// `true` si le refus d'un import vient d'une liste qui a changé depuis la
/// lecture qui a servi au plan : tâche ajoutée entre-temps
/// (`DuplicateUid`) ou supprimée (`UnknownTask`).
#[must_use]
pub fn task_plan_outdated(error: &TaskStoreError) -> bool {
    matches!(
        error,
        TaskStoreError::DuplicateUid | TaskStoreError::UnknownTask
    )
}

#[cfg(test)]
mod tests;
