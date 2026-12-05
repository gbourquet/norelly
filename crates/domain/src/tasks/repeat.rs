//! Tâches répétées (`RRULE` d'un VTODO, RFC 5545 § 3.8.5.3).
//!
//! La règle s'applique à l'échéance (`DUE`). Modèle retenu, celui des
//! clients CalDAV usuels qui « avancent » une tâche répétée : cocher une
//! tâche répétée ne coche pas la série.
//! - La tâche répétée garde son `UID` et sa règle, et avance à
//!   l'échéance suivante, à faire, sans avancement : pour un serveur ou
//!   un autre client,
//!   c'est la même ressource dont l'échéance a changé, de quoi rester
//!   cohérent avec une règle qui part de l'échéance.
//! - L'occurrence faite devient une nouvelle tâche, faite, sans règle,
//!   d'un nouvel `UID` (reçu en paramètre : le domaine ne tire pas
//!   d'aléa), à l'échéance de l'occurrence cochée : l'historique reste
//!   lisible partout.
//! - Une règle comptée (`COUNT`) perd une occurrence à chaque avance, pour
//!   garder le même nombre de fois en tout.
//! - Dernière occurrence atteinte (fin `UNTIL` ou `COUNT` épuisé, aucune
//!   occurrence suivante dans [`MAX_NEXT_DUE_SEARCH_WINDOWS`] périodes de
//!   [`MAX_EXPANSION_DAYS`] jours) : la tâche elle-même est cochée, sans
//!   suivante.
//! - Ses sous-tâches (`RELATED-TO` vers son `UID`, qui ne change pas)
//!   restent les siennes et sont remises à faire quand elle avance, comme
//!   une liste de contrôle réutilisée ([`subtasks_on_completion`]).
//!
//! L'échéance suivante est calculée par le port
//! [`RecurrenceExpander`] (ADR-018), sur des périodes bornées.

use super::import::next_sequence;
use super::page::StoredTask;
use super::task::{Task, TaskError, TaskStatus};
use crate::calendar::event::{Event, EventInput, EventTime};
use crate::calendar::expansion::{
    ExpansionError, ExpansionRange, MAX_EXPANSION_DAYS, OccurrenceLimit,
};
use crate::calendar::object::CalendarObject;
use crate::calendar::recurrence::{RecurrenceEnd, RecurrenceRule};
use crate::calendar::repeat::{RepeatView, rule_repeat_view};
use crate::calendar::time::{Instant, SECONDS_PER_DAY, TimeZoneId};
use crate::ports::{RecurrenceExpander, TimeZones};

/// Périodes de [`MAX_EXPANSION_DAYS`] jours parcourues au plus pour
/// trouver l'échéance suivante (une dizaine d'années) : au-delà, la série
/// est tenue pour finie.
pub const MAX_NEXT_DUE_SEARCH_WINDOWS: i64 = 10;

/// Répétition de la tâche telle que l'interface la présente (même choix
/// que pour un événement) ; `Never` sans règle.
#[must_use]
pub fn task_repeat_view(task: &Task, zones: &impl TimeZones) -> RepeatView {
    let input = task.input();
    match &input.due {
        Some(due) => rule_repeat_view(input.rule.as_ref(), false, due, zones),
        None => RepeatView::Never,
    }
}

/// Tâche cochée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// La tâche faite : la tâche elle-même (ne se répète pas, ou dernière
    /// occurrence), ou la nouvelle tâche de l'occurrence faite.
    pub done: Task,
    /// La tâche répétée avancée à l'échéance suivante, à faire, à la place
    /// de la tâche cochée ; `None` si elle ne se répète plus.
    pub next: Option<Task>,
}

/// La tâche `task` cochée à l'instant `at` (voir le module) ; `done_uid`
/// est l'`UID` de la tâche faite d'une tâche répétée. Une tâche déjà faite
/// reste faite, sans suivante. Une date seule et une heure flottante sont
/// lues dans `floating_zone`. Fuseau inconnu : `UnknownTimeZone` ; règle
/// que le port ne sait pas développer : `InvalidRepeat`.
pub fn complete_task(
    task: &Task,
    at: Instant,
    done_uid: &str,
    zones: &impl TimeZones,
    expander: &impl RecurrenceExpander,
    floating_zone: &TimeZoneId,
) -> Result<Completion, TaskError> {
    let finished = || Completion {
        done: task.completed_at(at),
        next: None,
    };
    let input = task.input();
    let (Some(rule), Some(due)) = (&input.rule, &input.due) else {
        return Ok(finished());
    };
    if task.is_done() {
        return Ok(finished());
    }
    let Some(next_rule) = advanced_rule(rule) else {
        return Ok(finished());
    };
    let Some(next_due) = next_due(task, rule, due, zones, expander, floating_zone)? else {
        return Ok(finished());
    };

    let mut done = input.clone();
    done.uid = done_uid.to_owned();
    done.rule = None;
    let done = Task::new(done, zones)?.completed_at(at);

    let mut next = input.clone();
    next.due = Some(next_due);
    next.rule = Some(next_rule);
    next.status = Some(TaskStatus::NeedsAction);
    next.completed = None;
    next.percent = None;
    next.extra = next_sequence(&input.extra);
    Ok(Completion {
        done,
        next: Some(Task::new(next, zones)?),
    })
}

/// Sous-tâches à réécrire quand leur tâche est cochée (`completion`, à
/// l'instant `at`), parmi `subtasks`, ses sous-tâches à tous les niveaux :
/// - tâche répétée avancée : ses sous-tâches servent de liste de contrôle
///   pour la fois suivante, celles faites ou en cours sont remises à faire
///   (sans avancement), que `with_subtasks` soit demandé ou non. Elles
///   restent rattachées à la tâche répétée, qui garde son `UID` ;
///   l'occurrence faite, d'un nouvel `UID`, n'en a donc aucune ;
/// - sinon (tâche non répétée, ou dernière occurrence), avec
///   `with_subtasks` : celles encore à faire, cochées ;
/// - sinon, aucune.
#[must_use]
pub fn subtasks_on_completion(
    completion: &Completion,
    subtasks: Vec<StoredTask>,
    with_subtasks: bool,
    at: Instant,
) -> Vec<StoredTask> {
    let change: fn(&Task, Instant) -> Option<Task> = if completion.next.is_some() {
        |task, _| (task.is_done() || task.is_in_process()).then(|| task.restarted())
    } else if with_subtasks {
        |task, at| (!task.is_done()).then(|| task.completed_at(at))
    } else {
        return Vec::new();
    };
    subtasks
        .into_iter()
        .filter_map(|mut stored| {
            stored.task = change(&stored.task, at)?;
            Some(stored)
        })
        .collect()
}

/// Règle de la tâche avancée d'une occurrence : une règle comptée en perd
/// une ; `None` s'il n'en reste plus.
fn advanced_rule(rule: &RecurrenceRule) -> Option<RecurrenceRule> {
    match rule.end() {
        RecurrenceEnd::Count(count) if *count <= 1 => None,
        RecurrenceEnd::Count(count) => {
            let mut parts = rule.parts().clone();
            parts.end = RecurrenceEnd::Count(count - 1);
            RecurrenceRule::new(parts).ok()
        }
        _ => Some(rule.clone()),
    }
}

/// Première échéance de la série après `due` (de la forme de `due`),
/// cherchée période après période ; `None` au-delà de la dernière.
fn next_due(
    task: &Task,
    rule: &RecurrenceRule,
    due: &EventTime,
    zones: &impl TimeZones,
    expander: &impl RecurrenceExpander,
    floating_zone: &TimeZoneId,
) -> Result<Option<EventTime>, TaskError> {
    let mut series = EventInput::new(task.uid(), due.clone());
    series.rule = Some(rule.clone());
    let event = Event::new(series, zones).map_err(|_| TaskError::InvalidRepeat)?;
    let object =
        CalendarObject::new(Some(event), Vec::new()).map_err(|_| TaskError::InvalidRepeat)?;
    let current = due.instant(floating_zone, zones)?;
    let window = MAX_EXPANSION_DAYS * SECONDS_PER_DAY;
    // Deux occurrences au plus recoupent le début d'une période : celle
    // de l'échéance (une journée entière dure un jour) et la suivante.
    let limit = OccurrenceLimit::new(2).ok_or(TaskError::InvalidRepeat)?;
    for index in 0..MAX_NEXT_DUE_SEARCH_WINDOWS {
        let start = current
            .checked_add(1 + index * window)
            .ok_or(TaskError::OutOfRange)?;
        let Some(end) = start.checked_add(window) else {
            return Ok(None);
        };
        let range = ExpansionRange::new(start, end).map_err(|_| TaskError::InvalidRepeat)?;
        let expansion = expander
            .expand(&object, range, limit, floating_zone)
            .map_err(|error| match error {
                ExpansionError::UnknownTimeZone => TaskError::UnknownTimeZone,
                ExpansionError::InvalidSeries => TaskError::InvalidRepeat,
            })?;
        if let Some(found) = expansion
            .occurrences
            .into_iter()
            .find(|occurrence| occurrence.start > current)
        {
            return Ok(found.recurrence_id);
        }
    }
    Ok(None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
