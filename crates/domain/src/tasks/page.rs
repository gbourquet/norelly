//! Tâches d'une liste lues par pages : les tâches à faire, ou les tâches
//! faites (consultables à part), dans l'ordre où elles ont été ajoutées.
//! Une page reprend après la dernière tâche de la précédente (curseur) :
//! une tâche ajoutée, cochée ou supprimée entre deux pages ne décale pas
//! les suivantes.

use super::list::TaskListId;
use super::task::Task;

/// Tâches au plus dans une page.
pub const MAX_TASK_PAGE: usize = 200;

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

/// Tâches lues : à faire, ou faites ([`Task::is_done`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskFilter {
    Open,
    Done,
}

impl TaskFilter {
    /// La tâche `task` est de celles-ci.
    #[must_use]
    pub fn matches(self, task: &Task) -> bool {
        match self {
            Self::Open => !task.is_done(),
            Self::Done => task.is_done(),
        }
    }
}

/// Où reprendre : après la tâche de cet identifiant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TaskCursor(TaskId);

impl TaskCursor {
    #[must_use]
    pub const fn after(id: TaskId) -> Self {
        Self(id)
    }

    #[must_use]
    pub const fn last(self) -> TaskId {
        self.0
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
    /// Page tirée de `fetched` : les tâches qui suivent le curseur, par
    /// identifiant croissant, au plus `size` plus une (de quoi savoir s'il
    /// en reste). Rend les `size` premières et, s'il en restait, le curseur
    /// après la dernière rendue.
    #[must_use]
    pub fn from_fetched(mut fetched: Vec<StoredTask>, size: TaskPageSize) -> Self {
        let more = fetched.len() > size.get();
        fetched.truncate(size.get());
        let next = more
            .then(|| fetched.last().map(|last| TaskCursor::after(last.id)))
            .flatten();
        Self {
            tasks: fetched,
            next,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::tasks::task::TaskInput;

    fn stored(id: i64) -> StoredTask {
        StoredTask {
            id: TaskId::new(id).unwrap(),
            list: TaskListId::new(1).unwrap(),
            task: Task::from_stored(TaskInput::new(format!("u{id}"))).unwrap(),
        }
    }

    #[test]
    fn identifiant_positif() {
        assert_eq!(TaskId::new(0), None);
        assert_eq!(TaskId::new(-1), None);
        assert_eq!(TaskId::new(9).unwrap().get(), 9);
    }

    #[test]
    fn taille_de_page_bornee() {
        assert_eq!(TaskPageSize::new(0).get(), 1);
        assert_eq!(TaskPageSize::new(50).get(), 50);
        assert_eq!(TaskPageSize::new(usize::MAX).get(), MAX_TASK_PAGE);
    }

    #[test]
    fn page_et_curseur() {
        let size = TaskPageSize::new(2);
        let page = TaskPage::from_fetched(vec![stored(3), stored(5), stored(8)], size);
        assert_eq!(page.tasks, vec![stored(3), stored(5)]);
        assert_eq!(page.next, Some(TaskCursor::after(TaskId::new(5).unwrap())));
        assert_eq!(page.next.unwrap().last().get(), 5);

        let last = TaskPage::from_fetched(vec![stored(8)], size);
        assert_eq!(last.tasks, vec![stored(8)]);
        assert_eq!(last.next, None);
        assert_eq!(
            TaskPage::from_fetched(vec![stored(1), stored(2)], size).next,
            None
        );
        assert_eq!(TaskPage::from_fetched(vec![], size), TaskPage::default());
    }

    #[test]
    fn filtre_a_faire_ou_faites() {
        let open = stored(1).task;
        let done = open.completed_at(crate::calendar::time::Instant::from_unix_seconds(1).unwrap());
        assert!(TaskFilter::Open.matches(&open));
        assert!(!TaskFilter::Done.matches(&open));
        assert!(TaskFilter::Done.matches(&done));
        assert!(!TaskFilter::Open.matches(&done));
    }
}
