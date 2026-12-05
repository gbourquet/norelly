//! Tâches dans l'agenda et leurs rappels, sans E/S.
//!
//! Une tâche qui a une échéance paraît dans l'agenda au jour de son
//! échéance, à l'heure si l'échéance en a une ; elle n'est jamais copiée
//! en événement. Ses rappels sonnent comme ceux d'un événement
//! ([`crate::calendar::reminder`]) : un décalage de l'échéance ou un
//! instant fixé, tant qu'elle reste à faire.
//!
//! Le stockage range les tâches par jour d'échéance tel qu'écrit
//! ([`due_day`]) ; une lecture prend les jours de la période élargis de
//! [`DUE_DAY_MARGIN`] (une heure d'un autre fuseau, ou une heure UTC, peut
//! tomber un autre jour dans le fuseau de l'utilisateur), puis garde les
//! tâches dont l'échéance tombe vraiment dans la période ([`in_period`]).

use super::page::{StoredTask, TaskId};
use super::task::{Task, TaskStatus};
use crate::calendar::event::EventTime;
use crate::calendar::expansion::ExpansionRange;
use crate::calendar::reminder::{DueReminder, ReminderKey, ReminderSource};
use crate::calendar::time::{Date, Instant, TimeZoneId};
use crate::ports::TimeZones;

/// Jours ajoutés de chaque côté d'une lecture par jour d'échéance : l'écart
/// entre deux fuseaux (de UTC−12 à UTC+14) décale un jour d'au plus deux.
pub const DUE_DAY_MARGIN: i64 = 2;
/// Tâches au plus lues en une fois pour une période de l'agenda ou une
/// page du planificateur des rappels.
pub const MAX_AGENDA_TASKS: usize = 2000;

/// Tâches à échéance lues : toutes, faites ou non (l'agenda), ou
/// seulement celles qui sonnent encore et ont au moins un rappel (les
/// rappels) : des tâches sans rappel, aussi nombreuses soient-elles, ne
/// prennent pas la place de celles qui en ont.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueScope {
    All,
    Ringing,
}

impl DueScope {
    /// La tâche `task` fait partie de la lecture.
    #[must_use]
    pub fn keeps(self, task: &Task) -> bool {
        match self {
            Self::All => true,
            Self::Ringing => rings(task) && !task.input().reminders.is_empty(),
        }
    }
}

/// Où reprendre une lecture des tâches à échéance : après la tâche de ce
/// jour d'échéance (tel qu'écrit) et de cet identifiant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DueCursor {
    day: Date,
    id: TaskId,
}

impl DueCursor {
    #[must_use]
    pub const fn after(day: Date, id: TaskId) -> Self {
        Self { day, id }
    }

    #[must_use]
    pub const fn day(self) -> Date {
        self.day
    }

    #[must_use]
    pub const fn last(self) -> TaskId {
        self.id
    }
}

/// Tâches à échéance lues, par jour d'échéance tel qu'écrit puis ordre
/// d'ajout ; au plus [`MAX_AGENDA_TASKS`], les plus proches du début de
/// la période (ou du curseur). `next` : il y en avait davantage, à lire
/// à partir de là.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DueTasks {
    pub tasks: Vec<StoredTask>,
    pub next: Option<DueCursor>,
}

impl DueTasks {
    /// Il y avait davantage de tâches que celles lues.
    #[must_use]
    pub const fn truncated(&self) -> bool {
        self.next.is_some()
    }
}

/// Jour de l'échéance `due` tel qu'il est écrit : la date, ou le jour de
/// l'heure murale (de son fuseau, flottante, ou UTC).
#[must_use]
pub const fn due_day(due: &EventTime) -> Date {
    match due {
        EventTime::Date(date) => *date,
        EventTime::Floating(local) | EventTime::Utc(local) | EventTime::Zoned { local, .. } => {
            local.date()
        }
    }
}

/// Jours d'échéance lus, bornes comprises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DueDays {
    first: Date,
    last: Date,
}

impl DueDays {
    /// Du jour `first` au jour `last` compris ; `None` si `last` précède
    /// `first`.
    #[must_use]
    pub fn new(first: Date, last: Date) -> Option<Self> {
        (first <= last).then_some(Self { first, last })
    }

    /// Jours d'échéance à lire pour la période `range` : ses jours (UTC),
    /// élargis de [`DUE_DAY_MARGIN`] de chaque côté, bornés aux années 1 à
    /// 9999.
    #[must_use]
    pub fn around(range: ExpansionRange) -> Self {
        let widen = |at: Instant, days: i64| {
            let day = at.to_utc().date();
            day.add_days(days).unwrap_or(day)
        };
        Self {
            first: widen(range.start(), -DUE_DAY_MARGIN),
            last: widen(range.end(), DUE_DAY_MARGIN),
        }
    }

    #[must_use]
    pub const fn first(self) -> Date {
        self.first
    }

    #[must_use]
    pub const fn last(self) -> Date {
        self.last
    }

    /// Le jour `day` en fait partie.
    #[must_use]
    pub fn contains(self, day: Date) -> bool {
        self.first <= day && day <= self.last
    }
}

/// Tâche placée dans l'agenda : son échéance, et si elle n'a qu'un jour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgendaTask {
    pub stored: StoredTask,
    /// Instant de l'échéance ; minuit du jour pour une date seule.
    pub due: Instant,
    /// Échéance en date seule : la tâche paraît sur la journée.
    pub all_day: bool,
}

/// Instant de l'échéance de `task`, s'il y en a une : une date seule à
/// minuit et une heure flottante telle quelle dans `zone` (le fuseau de
/// l'utilisateur) ; `None` si le fuseau de l'échéance est inconnu.
pub fn due_instant(task: &Task, zone: &TimeZoneId, zones: &impl TimeZones) -> Option<Instant> {
    task.input().due.as_ref()?.instant(zone, zones).ok()
}

/// La tâche `stored` placée dans la période `range` (de minuit à minuit
/// dans `zone`), si son échéance y tombe.
pub fn in_period(
    stored: StoredTask,
    range: ExpansionRange,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Option<AgendaTask> {
    let due = due_instant(&stored.task, zone, zones)?;
    if due < range.start() || due >= range.end() {
        return None;
    }
    let all_day = matches!(stored.task.input().due, Some(EventTime::Date(_)));
    Some(AgendaTask {
        stored,
        due,
        all_day,
    })
}

/// Tâches de la période dans l'ordre de l'agenda : par échéance, celles
/// d'un jour entier d'abord, puis par ordre d'ajout.
pub fn sort_agenda(tasks: &mut [AgendaTask]) {
    tasks.sort_by_key(|item| (item.due, !item.all_day, item.stored.id));
}

/// La tâche sonne encore : ni faite ni annulée.
#[must_use]
pub fn rings(task: &Task) -> bool {
    !task.is_done() && task.input().status != Some(TaskStatus::Cancelled)
}

/// Échéances des rappels de `task` d'échéance `due` ; aucune si elle ne
/// sonne plus ([`rings`]). Un instant fixé à plus de quatre semaines de
/// l'échéance est ignoré, comme pour un événement.
fn fire_times(task: &Task, due: Instant) -> impl Iterator<Item = Instant> + '_ {
    let reminders = if rings(task) {
        task.input().reminders.as_slice()
    } else {
        &[]
    };
    reminders
        .iter()
        .filter_map(move |reminder| reminder.fire_at(due, due, false))
}

/// Rappel de la tâche `id` d'échéance `due` dû dans `]after, until]` : le
/// plus tardif de ses rappels.
#[must_use]
pub fn task_due_reminder(
    id: TaskId,
    task: &Task,
    due: Instant,
    after: Instant,
    until: Instant,
) -> Option<DueReminder> {
    let fire_at = fire_times(task, due)
        .filter(|at| *at > after && *at <= until)
        .max()?;
    Some(DueReminder {
        key: ReminderKey {
            source: ReminderSource::Task(id),
            uid: task.uid().to_owned(),
            occurrence_start: due,
        },
        fire_at,
    })
}

/// Prochaine échéance d'un rappel de `task` (échéance `due`) après `after`.
#[must_use]
pub fn task_next_reminder(task: &Task, due: Instant, after: Instant) -> Option<Instant> {
    fire_times(task, due).filter(|at| *at > after).min()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
