//! Tâches d'une liste lues par pages, filtrées (à faire, aujourd'hui, en
//! retard, faites, toutes) et triées (ordre d'ajout, échéance, priorité).
//! Une page reprend après la dernière tâche de la précédente (curseur :
//! sa clé de tri et son identifiant) : une tâche ajoutée, cochée ou
//! supprimée entre deux pages ne décale pas les suivantes.
//!
//! « Aujourd'hui » et « en retard » dépendent de l'instant courant et du
//! fuseau de l'utilisateur, reçus en paramètre ([`TaskNow`]) : une
//! échéance en date seule ou à une heure flottante se lit dans ce fuseau,
//! une échéance à une heure UTC ou d'un fuseau est un instant
//! ([`TaskDueKey`]).

use super::list::TaskListId;
use super::priority::priority_rank;
use super::task::Task;
use crate::calendar::event::EventTime;
use crate::calendar::time::{DateTime, Instant, Time, TimeZoneId};
use crate::calendar::zone::TimeZoneError;
use crate::ports::TimeZones;

/// Tâches au plus dans une page.
pub const MAX_TASK_PAGE: usize = 200;

/// Secondes d'un jour civil.
const DAY_SECONDS: i64 = 86_400;

/// Clé de tri de l'échéance d'une tâche qui n'en a pas : après toutes
/// les autres.
pub const NO_DUE_SORT: i64 = i64::MAX;

/// Identifiant d'une tâche enregistrée (strictement positif), croissant
/// dans l'ordre d'ajout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskId(i64);

impl TaskId {
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Tâche enregistrée, avec sa liste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTask {
    pub id: TaskId,
    pub list: TaskListId,
    pub task: Task,
}

/// Échéance d'une tâche en nombres comparables, de quoi la filtrer et la
/// trier sans relire la tâche (le stockage la garde en colonnes) :
/// - `local` : heure murale de l'utilisateur, en secondes comme si elle
///   était en UTC ; une échéance en date seule vaut la dernière seconde
///   de son jour (en retard le lendemain seulement), une heure flottante
///   elle-même ;
/// - `at` : instant d'une échéance à une heure UTC ou d'un fuseau.
///
/// Une heure d'un fuseau inconnu (retiré de la base) est lue comme une
/// heure flottante.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TaskDueKey {
    pub local: Option<i64>,
    pub at: Option<Instant>,
}

impl TaskDueKey {
    /// Clé de l'échéance de `task`, les fuseaux résolus par `zones`.
    #[must_use]
    pub fn of(task: &Task, zones: &impl TimeZones) -> Self {
        let local = |wall: DateTime| Self {
            local: Some(wall.seconds_since_epoch()),
            at: None,
        };
        match &task.input().due {
            None => Self::default(),
            Some(EventTime::Date(day)) => Self {
                local: Some(day.days_since_epoch() * DAY_SECONDS + DAY_SECONDS - 1),
                at: None,
            },
            Some(EventTime::Floating(wall)) => local(*wall),
            Some(EventTime::Utc(utc)) => Self {
                local: None,
                at: Some(Instant::from_utc(*utc)),
            },
            Some(EventTime::Zoned { local: wall, zone }) => zones
                .resolve(zone, *wall)
                .ok()
                .and_then(|resolution| resolution.instant(*wall).ok())
                .map_or_else(
                    || local(*wall),
                    |at| Self {
                        local: None,
                        at: Some(at),
                    },
                ),
        }
    }
}

/// L'instant courant vu par l'utilisateur, dans son fuseau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TaskNow {
    now: Instant,
    /// Heure murale courante, en secondes comme si elle était en UTC.
    wall: i64,
    /// Début du jour courant, heure murale (secondes).
    today_wall: i64,
    /// Début du jour courant et du lendemain, instants.
    today_start: Instant,
    tomorrow_start: Instant,
    /// Décalage du fuseau à l'instant courant (secondes).
    offset: i64,
}

impl TaskNow {
    /// L'instant `now` dans le fuseau `zone` de l'utilisateur
    /// (`UnknownZone` ; `OutOfRange` aux bornes du calendrier). Le jour
    /// courant commence à minuit, ou à la première heure qui existe s'il
    /// tombe dans un trou (RFC 5545 § 3.3.5).
    pub fn new(
        now: Instant,
        zone: &TimeZoneId,
        zones: &impl TimeZones,
    ) -> Result<Self, TimeZoneError> {
        let local = zones.to_local(zone, now)?;
        let today = local.local.date();
        let tomorrow = today.add_days(1).ok_or(TimeZoneError::OutOfRange)?;
        let start = |day| -> Result<Instant, TimeZoneError> {
            let midnight = DateTime::new(day, Time::MIDNIGHT);
            zones
                .resolve(zone, midnight)?
                .instant(midnight)
                .map_err(|_| TimeZoneError::OutOfRange)
        };
        Ok(Self {
            now,
            wall: local.local.seconds_since_epoch(),
            today_wall: today.days_since_epoch() * DAY_SECONDS,
            today_start: start(today)?,
            tomorrow_start: start(tomorrow)?,
            offset: i64::from(local.offset.seconds()),
        })
    }

    /// L'instant `now` vu en UTC, sans port des fuseaux (le même que
    /// [`Self::new`] dans le fuseau UTC) : pour une lecture où le fuseau
    /// de l'utilisateur ne compte pas (export d'une liste).
    #[must_use]
    pub fn utc(now: Instant) -> Self {
        let wall = now.unix_seconds();
        let today_wall = wall.div_euclid(DAY_SECONDS) * DAY_SECONDS;
        Self {
            now,
            wall,
            today_wall,
            today_start: Instant::saturating_from_unix_seconds(today_wall),
            tomorrow_start: Instant::saturating_from_unix_seconds(today_wall + DAY_SECONDS),
            offset: 0,
        }
    }

    #[must_use]
    pub const fn now(&self) -> Instant {
        self.now
    }

    /// Heure murale courante, en secondes comme si elle était en UTC.
    #[must_use]
    pub const fn wall(&self) -> i64 {
        self.wall
    }

    /// Jour courant en heure murale : de son début (inclus) au début du
    /// lendemain (exclu), en secondes comme si elles étaient en UTC.
    #[must_use]
    pub const fn today_wall(&self) -> (i64, i64) {
        (self.today_wall, self.today_wall + DAY_SECONDS)
    }

    /// Jour courant en instants : de son début (inclus) au début du
    /// lendemain (exclu).
    #[must_use]
    pub const fn today(&self) -> (Instant, Instant) {
        (self.today_start, self.tomorrow_start)
    }

    /// Décalage du fuseau à l'instant courant, en secondes.
    #[must_use]
    pub const fn offset(&self) -> i64 {
        self.offset
    }

    /// Échéance `due` dans le jour courant.
    #[must_use]
    pub fn is_today(&self, due: TaskDueKey) -> bool {
        let (start, end) = self.today_wall();
        due.local.is_some_and(|local| start <= local && local < end)
            || due
                .at
                .is_some_and(|at| self.today_start <= at && at < self.tomorrow_start)
    }

    /// Échéance `due` passée.
    #[must_use]
    pub fn is_overdue(&self, due: TaskDueKey) -> bool {
        due.local.is_some_and(|local| local < self.wall) || due.at.is_some_and(|at| at < self.now)
    }

    /// Clé de tri de l'échéance `due` : son instant, celui d'une heure
    /// murale pris au décalage courant ; [`NO_DUE_SORT`] sans échéance.
    #[must_use]
    pub fn due_sort(&self, due: TaskDueKey) -> i64 {
        due.at.map_or_else(
            || {
                due.local
                    .map_or(NO_DUE_SORT, |local| local.saturating_sub(self.offset))
            },
            Instant::unix_seconds,
        )
    }
}

/// Tâches lues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskFilter {
    /// À faire ([`Task::is_done`] faux).
    Open,
    /// À faire, échéance dans le jour courant.
    Today,
    /// À faire, échéance passée.
    Overdue,
    /// Faites.
    Done,
    /// Toutes.
    All,
}

impl TaskFilter {
    /// La tâche `task`, d'échéance `due`, est de celles-ci à l'instant
    /// `now`.
    #[must_use]
    pub fn matches(self, task: &Task, due: TaskDueKey, now: &TaskNow) -> bool {
        self.keeps(task.is_done(), due, now)
    }

    /// Une tâche faite (`done`) ou non, d'échéance `due`, est de celles-ci
    /// à l'instant `now`.
    #[must_use]
    pub fn keeps(self, done: bool, due: TaskDueKey, now: &TaskNow) -> bool {
        match self {
            Self::Open => !done,
            Self::Today => !done && now.is_today(due),
            Self::Overdue => !done && now.is_overdue(due),
            Self::Done => done,
            Self::All => true,
        }
    }
}

/// Ordre des tâches d'une page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskOrder {
    /// Ordre d'ajout.
    Added,
    /// Échéance la plus proche d'abord, les tâches sans échéance à la fin.
    Due,
    /// Priorité la plus haute d'abord (valeur reçue, de 1 à 9), les tâches
    /// sans priorité à la fin ; à priorité égale, par échéance.
    Priority,
}

/// Clé de tri d'une tâche (puis son identifiant) : deux nombres comparés
/// dans l'ordre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TaskSortKey {
    pub first: i64,
    pub second: i64,
}

impl TaskOrder {
    /// Clé de tri de la tâche `task`, d'échéance `due`, à l'instant `now`.
    #[must_use]
    pub fn key(self, task: &Task, due: TaskDueKey, now: &TaskNow) -> TaskSortKey {
        self.key_of(priority_rank(task.input().priority), due, now)
    }

    /// Clé de tri d'une tâche de rang de priorité `rank`
    /// ([`priority_rank`]) et d'échéance `due`, à l'instant `now`.
    #[must_use]
    pub fn key_of(self, rank: i64, due: TaskDueKey, now: &TaskNow) -> TaskSortKey {
        match self {
            Self::Added => TaskSortKey::default(),
            Self::Due => TaskSortKey {
                first: now.due_sort(due),
                second: 0,
            },
            Self::Priority => TaskSortKey {
                first: rank,
                second: now.due_sort(due),
            },
        }
    }
}

/// Ce qu'une page lit : filtre et ordre, à l'instant courant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TaskView {
    pub filter: TaskFilter,
    pub order: TaskOrder,
    pub now: TaskNow,
}

impl TaskView {
    /// Page de référence tirée de `tasks` (avec la clé de leur
    /// échéance) : celles du filtre, dans l'ordre (clé de tri puis
    /// identifiant), après `after`, au plus `size`, et le curseur après la
    /// dernière s'il en reste.
    #[must_use]
    pub fn page_of(
        &self,
        tasks: impl IntoIterator<Item = (StoredTask, TaskDueKey)>,
        after: Option<TaskCursor>,
        size: TaskPageSize,
    ) -> TaskPage {
        let mut sorted: Vec<(TaskSortKey, StoredTask)> = tasks
            .into_iter()
            .filter(|(stored, due)| self.filter.matches(&stored.task, *due, &self.now))
            .map(|(stored, due)| (self.order.key(&stored.task, due, &self.now), stored))
            .filter(|(key, stored)| {
                after.is_none_or(|cursor| (*key, stored.id) > (cursor.key(), cursor.last()))
            })
            .collect();
        sorted.sort_by_key(|(key, stored)| (*key, stored.id));
        TaskPage::from_fetched(sorted, size)
    }
}

/// Où reprendre : après la tâche de cette clé de tri et de cet
/// identifiant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TaskCursor {
    key: TaskSortKey,
    id: TaskId,
}

impl TaskCursor {
    #[must_use]
    pub const fn after(key: TaskSortKey, id: TaskId) -> Self {
        Self { key, id }
    }

    #[must_use]
    pub const fn key(self) -> TaskSortKey {
        self.key
    }

    #[must_use]
    pub const fn last(self) -> TaskId {
        self.id
    }
}

/// Caractères au plus de l'extrait des notes d'une tâche dans une page :
/// la liste n'en montre que le début, les notes complètes ne se lisent
/// que sur la tâche seule.
pub const MAX_NOTES_EXCERPT_CHARS: usize = 200;

/// Octets au plus de tous les extraits de notes d'une page : une page
/// porte jusqu'à des dizaines de milliers de tâches (sous-tâches
/// comprises) ; au-delà, les extraits suivants sont vides.
pub const MAX_PAGE_NOTES_BYTES: usize = 256 * 1024;

/// Extrait des notes d'une tâche dans une page ; `truncated` : les notes
/// sont plus longues que `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotesExcerpt {
    pub text: String,
    pub truncated: bool,
}

/// Budget d'octets des extraits de notes d'une page
/// ([`MAX_PAGE_NOTES_BYTES`]), consommé dans l'ordre où les tâches sont
/// présentées.
#[derive(Debug, Clone)]
pub struct NotesBudget {
    left: usize,
}

impl NotesBudget {
    /// Budget d'une page.
    #[must_use]
    pub const fn page() -> Self {
        Self {
            left: MAX_PAGE_NOTES_BYTES,
        }
    }

    /// Extrait de `notes` : leurs [`MAX_NOTES_EXCERPT_CHARS`] premiers
    /// caractères, coupé plus court (sur une frontière de caractère) si le
    /// budget restant ne les contient pas.
    pub fn excerpt(&mut self, notes: &str) -> NotesExcerpt {
        let mut end = notes
            .char_indices()
            .nth(MAX_NOTES_EXCERPT_CHARS)
            .map_or(notes.len(), |(at, _)| at);
        if end > self.left {
            end = self.left;
            while !notes.is_char_boundary(end) {
                end -= 1;
            }
        }
        self.left -= end;
        NotesExcerpt {
            text: notes[..end].to_owned(),
            truncated: end < notes.len(),
        }
    }
}

/// Taille d'une page : de 1 à [`MAX_TASK_PAGE`] tâches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskPageSize(usize);

impl TaskPageSize {
    /// `requested` ramené entre 1 et [`MAX_TASK_PAGE`].
    #[must_use]
    pub fn new(requested: usize) -> Self {
        Self(requested.clamp(1, MAX_TASK_PAGE))
    }

    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// Une page de tâches et où reprendre (`None` : plus rien après).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskPage {
    pub tasks: Vec<StoredTask>,
    pub next: Option<TaskCursor>,
}

impl TaskPage {
    /// Page tirée de `fetched` : les tâches qui suivent le curseur, dans
    /// l'ordre, avec leur clé de tri, au plus `size` plus une (de quoi
    /// savoir s'il en reste). Rend les `size` premières et, s'il en
    /// restait, le curseur après la dernière rendue.
    #[must_use]
    pub fn from_fetched(mut fetched: Vec<(TaskSortKey, StoredTask)>, size: TaskPageSize) -> Self {
        let more = fetched.len() > size.get();
        fetched.truncate(size.get());
        let next = more
            .then(|| {
                fetched
                    .last()
                    .map(|(key, last)| TaskCursor::after(*key, last.id))
            })
            .flatten();
        Self {
            tasks: fetched.into_iter().map(|(_, stored)| stored).collect(),
            next,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
