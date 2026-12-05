//! Cas d'usage des tâches : listes (« Mes tâches » créée d'office, créer,
//! renommer, supprimer), tâches (ajouter, modifier, cocher, une tâche
//! répétée avancée à son échéance suivante, décocher, régler la
//! priorité, marquer en cours, supprimer), sous-tâches (ajouter, cocher
//! une tâche avec ses sous-tâches, supprimer une tâche avec elles) et
//! lectures d'écran (filtres et tris).
//!
//! Les règles (tâche validée, saisie, cochée ou décochée, répétée, nom
//! libre, liste par défaut, pages, plan des sous-tâches) sont dans
//! `norelly_domain::tasks` ; l'`UID` d'une nouvelle tâche (ou de
//! l'occurrence faite d'une tâche répétée) et l'instant courant sont
//! fournis par l'appelant (le domaine ne tire pas d'aléa et ne lit pas
//! l'horloge).
//!
//! [`from_mail`] : préremplir une tâche d'après un mail.

pub mod from_mail;

pub mod export;
pub mod import;

use std::collections::HashMap;

use norelly_domain::calendar::time::{Instant, TimeZoneId};
use norelly_domain::ports::{
    RecurrenceExpander, StoreError, TaskListSummary, TaskQuery, TaskStore, TaskStoreError,
    TimeZones,
};
use norelly_domain::tasks::edit::{TaskDraft, edited_task, new_task};
use norelly_domain::tasks::list::{
    StoredTaskList, TaskList, TaskListError, TaskListId, TaskListName, check_list_name_free,
    default_task_list, needs_default_list,
};
use norelly_domain::tasks::page::{
    StoredTask, TaskCursor, TaskId, TaskPage, TaskPageSize, TaskView,
};
use norelly_domain::tasks::priority::PriorityLevel;
use norelly_domain::tasks::repeat::{complete_task, subtasks_on_completion};
use norelly_domain::tasks::subtasks::{SubtaskGroup, SubtaskProgress, TaskOutline, new_subtask};
use norelly_domain::tasks::task::{Task, TaskError};

/// Échec d'un cas d'usage des tâches, sans effet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TaskFailure {
    /// Saisie refusée par le domaine.
    #[error(transparent)]
    Task(#[from] TaskError),
    /// Liste refusée (nom déjà pris).
    #[error(transparent)]
    List(#[from] TaskListError),
    #[error(transparent)]
    Store(#[from] TaskStoreError),
}

impl From<StoreError> for TaskFailure {
    fn from(error: StoreError) -> Self {
        Self::Store(error.into())
    }
}

/// Listes enregistrées, sans leurs nombres de tâches.
async fn all_lists<Q: TaskQuery>(query: &Q) -> Result<Vec<StoredTaskList>, StoreError> {
    Ok(query
        .task_lists()
        .await?
        .into_iter()
        .map(|summary| summary.stored)
        .collect())
}

/// Tâche `id`, ou `UnknownTask`.
async fn existing<Q: TaskQuery>(query: &Q, id: TaskId) -> Result<StoredTask, TaskFailure> {
    query
        .task(id)
        .await?
        .ok_or(TaskFailure::Store(TaskStoreError::UnknownTask))
}

/// Plan de la liste de la tâche `stored`.
async fn outline_of<Q: TaskQuery>(
    query: &Q,
    stored: &StoredTask,
) -> Result<TaskOutline, StoreError> {
    Ok(TaskOutline::new(query.task_links(stored.list).await?))
}

/// Cas d'usage : crée la liste par défaut (`name`, « Mes tâches » dans la
/// langue de l'utilisateur) si elle manque. Sans effet sinon : à lancer au
/// démarrage. Rend la liste créée.
#[derive(Debug)]
pub struct EnsureDefaultTaskList<'a, S> {
    pub store: &'a S,
}

impl<S: TaskStore + TaskQuery> EnsureDefaultTaskList<'_, S> {
    pub async fn execute(
        &self,
        name: &TaskListName,
    ) -> Result<Option<StoredTaskList>, TaskFailure> {
        if !needs_default_list(&all_lists(self.store).await?) {
            return Ok(None);
        }
        match self
            .store
            .create_task_list(&default_task_list(name.clone()), true)
            .await
        {
            Ok(created) => Ok(Some(created)),
            // Créée entre-temps (deux lancements simultanés).
            Err(TaskStoreError::DuplicateDefault) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

/// Cas d'usage : gérer les listes (créer, renommer, supprimer). Le nom
/// doit être libre ([`check_list_name_free`]) ; la liste par défaut ne se
/// supprime pas.
#[derive(Debug)]
pub struct ManageTaskLists<'a, S> {
    pub store: &'a S,
}

impl<S: TaskStore + TaskQuery> ManageTaskLists<'_, S> {
    pub async fn create(&self, name: TaskListName) -> Result<StoredTaskList, TaskFailure> {
        check_list_name_free(&name, &all_lists(self.store).await?, None)?;
        Ok(self
            .store
            .create_task_list(&TaskList { name }, false)
            .await?)
    }

    pub async fn rename(&self, id: TaskListId, name: TaskListName) -> Result<(), TaskFailure> {
        let lists = all_lists(self.store).await?;
        if !lists.iter().any(|stored| stored.id == id) {
            return Err(TaskStoreError::UnknownList.into());
        }
        check_list_name_free(&name, &lists, Some(id))?;
        Ok(self.store.rename_task_list(id, &name).await?)
    }

    /// Supprime la liste et ses tâches ; rend leur nombre.
    pub async fn delete(&self, id: TaskListId) -> Result<usize, TaskFailure> {
        let lists = all_lists(self.store).await?;
        let stored = lists
            .iter()
            .find(|stored| stored.id == id)
            .ok_or(TaskStoreError::UnknownList)?;
        if !stored.can_be_deleted() {
            return Err(TaskStoreError::DefaultList.into());
        }
        Ok(self.store.delete_task_list(id).await?)
    }
}

/// Cas d'usage : ajouter, modifier, cocher, décocher et supprimer une
/// tâche.
#[derive(Debug)]
pub struct EditTasks<'a, S, Z> {
    pub store: &'a S,
    pub zones: &'a Z,
}

impl<S: TaskStore + TaskQuery, Z: TimeZones> EditTasks<'_, S, Z> {
    /// Nouvelle tâche `uid` de la liste `list`, à faire, en fin de liste.
    pub async fn create(
        &self,
        list: TaskListId,
        uid: &str,
        draft: TaskDraft,
    ) -> Result<StoredTask, TaskFailure> {
        let task = new_task(uid, draft, self.zones)?;
        Ok(self.store.create_task(list, &task).await?)
    }

    /// La tâche `id` modifiée par `draft` (état, fin et propriétés
    /// inconnues gardés).
    pub async fn update(&self, id: TaskId, draft: TaskDraft) -> Result<StoredTask, TaskFailure> {
        let mut stored = existing(self.store, id).await?;
        stored.task = edited_task(&stored.task, draft, self.zones)?;
        self.store.replace_task(id, &stored.task).await?;
        Ok(stored)
    }

    /// Coche (`done`, faite à l'instant `now`) ou décoche la tâche `id`.
    pub async fn set_done(
        &self,
        id: TaskId,
        done: bool,
        now: Instant,
    ) -> Result<StoredTask, TaskFailure> {
        let mut stored = existing(self.store, id).await?;
        stored.task = if done {
            stored.task.completed_at(now)
        } else {
            stored.task.reopened()
        };
        self.store.replace_task(id, &stored.task).await?;
        Ok(stored)
    }

    /// Nouvelle sous-tâche `uid` de la tâche `parent`, à faire, dans sa
    /// liste. Un seul niveau est affiché : ajoutée à une sous-tâche, elle
    /// rejoint la tâche du premier niveau dont celle-ci descend.
    pub async fn create_subtask(
        &self,
        parent: TaskId,
        uid: &str,
        draft: TaskDraft,
    ) -> Result<StoredTask, TaskFailure> {
        let stored = existing(self.store, parent).await?;
        let outline = outline_of(self.store, &stored).await?;
        let root = match outline.root(stored.id) {
            Some(root) if root != stored.id => existing(self.store, root).await?,
            _ => stored,
        };
        let task = new_subtask(uid, draft, &root.task, self.zones)?;
        Ok(self.store.create_task(root.list, &task).await?)
    }

    /// Règle la priorité de la tâche `id` au niveau `level` (aucun : sans
    /// priorité) ; une priorité reçue de ce niveau est gardée.
    pub async fn set_priority(
        &self,
        id: TaskId,
        level: Option<PriorityLevel>,
    ) -> Result<StoredTask, TaskFailure> {
        self.change(id, |task| task.with_priority(level)).await
    }

    /// Marque la tâche `id` en cours (`on`) ou la remet à faire.
    pub async fn set_in_process(&self, id: TaskId, on: bool) -> Result<StoredTask, TaskFailure> {
        self.change(id, |task| task.in_process(on)).await
    }

    /// Remplace la tâche `id` par `change` appliqué à elle.
    async fn change(
        &self,
        id: TaskId,
        change: impl FnOnce(&Task) -> Task,
    ) -> Result<StoredTask, TaskFailure> {
        let mut stored = existing(self.store, id).await?;
        stored.task = change(&stored.task);
        self.store.replace_task(id, &stored.task).await?;
        Ok(stored)
    }

    /// Supprime la tâche `id` et ses sous-tâches, à tous les niveaux ;
    /// `false` si elle n'existait plus.
    pub async fn delete(&self, id: TaskId) -> Result<bool, TaskFailure> {
        let Some(stored) = self.store.task(id).await? else {
            return Ok(false);
        };
        let mut ids = outline_of(self.store, &stored).await?.descendants(id);
        ids.push(id);
        Ok(self.store.delete_tasks(&ids).await? > 0)
    }
}

/// Sous-tâche affichée sous une tâche du premier niveau.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtaskEntry {
    pub stored: StoredTask,
    /// Sous-tâches qu'elle emporte si elle est supprimée (niveaux plus
    /// profonds, affichés à plat).
    pub below: usize,
}

/// Tâche du premier niveau, son avancement (sur toutes ses sous-tâches)
/// et ses sous-tâches, à plat, par ordre d'ajout : les
/// [`MAX_SUBTASKS_SHOWN`](norelly_domain::tasks::subtasks::MAX_SUBTASKS_SHOWN)
/// premières (moins si la page a déjà montré les siennes :
/// [`MAX_PAGE_SUBTASKS_SHOWN`](norelly_domain::tasks::subtasks::MAX_PAGE_SUBTASKS_SHOWN)),
/// et le nombre des autres (`hidden`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskEntry {
    pub stored: StoredTask,
    pub progress: SubtaskProgress,
    pub subtasks: Vec<SubtaskEntry>,
    pub hidden: usize,
}

/// Page des tâches du premier niveau d'une liste, et où reprendre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskOutlinePage {
    pub entries: Vec<TaskEntry>,
    pub next: Option<TaskCursor>,
}

/// Tâche cochée par [`CompleteTask`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedTask {
    /// La tâche cochée telle qu'enregistrée : faite, ou avancée à
    /// l'échéance suivante si elle se répète.
    pub task: StoredTask,
    /// L'occurrence faite d'une tâche répétée, ajoutée à sa liste.
    pub done: Option<StoredTask>,
    /// Sous-tâches réécrites : remises à faire (tâche répétée avancée) ou
    /// cochées avec elle.
    pub subtasks: usize,
}

/// Cas d'usage : cocher une tâche, répétée ou non
/// ([`complete_task`] : une tâche répétée avance à l'échéance suivante,
/// l'occurrence faite devient une tâche faite).
#[derive(Debug)]
pub struct CompleteTask<'a, S, Z, E> {
    pub store: &'a S,
    pub zones: &'a Z,
    pub expander: &'a E,
}

impl<S, Z, E> CompleteTask<'_, S, Z, E>
where
    S: TaskStore + TaskQuery,
    Z: TimeZones,
    E: RecurrenceExpander,
{
    /// Coche la tâche `id` à l'instant `now` ; `done_uid` est l'`UID` de
    /// l'occurrence faite d'une tâche répétée, `floating_zone` le fuseau
    /// de l'utilisateur. Une tâche répétée qui avance remet ses
    /// sous-tâches à faire ([`subtasks_on_completion`]).
    pub async fn execute(
        &self,
        id: TaskId,
        now: Instant,
        done_uid: &str,
        floating_zone: &TimeZoneId,
    ) -> Result<CheckedTask, TaskFailure> {
        self.check(id, now, done_uid, floating_zone, false).await
    }

    /// Comme [`Self::execute`], en cochant aussi les sous-tâches encore à
    /// faire, à tous les niveaux, d'une tâche qui n'avance pas (non
    /// répétée, ou dernière occurrence).
    pub async fn with_subtasks(
        &self,
        id: TaskId,
        now: Instant,
        done_uid: &str,
        floating_zone: &TimeZoneId,
    ) -> Result<CheckedTask, TaskFailure> {
        self.check(id, now, done_uid, floating_zone, true).await
    }

    async fn check(
        &self,
        id: TaskId,
        now: Instant,
        done_uid: &str,
        floating_zone: &TimeZoneId,
        with_subtasks: bool,
    ) -> Result<CheckedTask, TaskFailure> {
        let mut stored = existing(self.store, id).await?;
        let completion = complete_task(
            &stored.task,
            now,
            done_uid,
            self.zones,
            self.expander,
            floating_zone,
        )?;
        let below = if completion.next.is_some() || with_subtasks {
            let outline = outline_of(self.store, &stored).await?;
            self.store.tasks_by_id(&outline.descendants(id)).await?
        } else {
            Vec::new()
        };
        let subtasks = subtasks_on_completion(&completion, below, with_subtasks, now);
        let done = match completion.next {
            Some(next) => {
                // D'un seul tenant : la tâche avancée, ses sous-tâches
                // remises à faire, l'occurrence faite.
                let added = self
                    .store
                    .advance_task(id, &next, &completion.done, &subtasks)
                    .await?;
                stored.task = next;
                Some(added)
            }
            None => {
                // D'un seul tenant : la tâche cochée et ses sous-tâches.
                self.store
                    .complete_tasks(id, &completion.done, &subtasks)
                    .await?;
                stored.task = completion.done;
                None
            }
        };
        Ok(CheckedTask {
            task: stored,
            done,
            subtasks: subtasks.len(),
        })
    }
}

/// Cas d'usage : lectures d'écran des tâches.
#[derive(Debug)]
pub struct ReadTasks<'a, Q> {
    pub query: &'a Q,
}

impl<Q: TaskQuery> ReadTasks<'_, Q> {
    /// Listes, la liste par défaut d'abord, avec leurs nombres de tâches.
    pub async fn lists(&self) -> Result<Vec<TaskListSummary>, StoreError> {
        self.query.task_lists().await
    }

    /// Page de tâches de la liste `list`, filtrée et triée selon `view`.
    pub async fn page(
        &self,
        list: TaskListId,
        view: TaskView,
        after: Option<TaskCursor>,
        size: TaskPageSize,
    ) -> Result<TaskPage, StoreError> {
        self.query.tasks(list, &view, after, size).await
    }

    /// Page des tâches du premier niveau de la liste `list` que lit `view`
    /// (filtre et ordre ; une tâche à faire ou faite, quel que soit l'état
    /// de ses sous-tâches), chacune avec son avancement et ses sous-tâches
    /// à plat ([`TaskOutline`] : boucles rompues, parente absente au
    /// premier niveau), bornées pour toute la page
    /// ([`TaskOutline::page_groups`]). Une tâche illisible est écartée.
    pub async fn outline(
        &self,
        list: TaskListId,
        view: TaskView,
        after: Option<TaskCursor>,
        size: TaskPageSize,
    ) -> Result<TaskOutlinePage, StoreError> {
        let outline = TaskOutline::new(self.query.task_links(list).await?);
        let top = outline.top_level_page(&view, after, size);
        let groups: Vec<SubtaskGroup> = outline.page_groups(&top.ids);
        let mut wanted = top.ids.clone();
        for group in &groups {
            wanted.extend(group.shown.iter().map(|sub| sub.id));
        }
        let found: HashMap<TaskId, StoredTask> = self
            .query
            .tasks_by_id(&wanted)
            .await?
            .into_iter()
            .map(|stored| (stored.id, stored))
            .collect();
        let entries = top
            .ids
            .iter()
            .zip(groups)
            .filter_map(|(id, group)| {
                let stored = found.get(id)?.clone();
                let subtasks = group
                    .shown
                    .iter()
                    .filter_map(|sub| {
                        Some(SubtaskEntry {
                            stored: found.get(&sub.id)?.clone(),
                            below: sub.below,
                        })
                    })
                    .collect();
                Some(TaskEntry {
                    stored,
                    progress: group.progress,
                    subtasks,
                    hidden: group.hidden,
                })
            })
            .collect();
        Ok(TaskOutlinePage {
            entries,
            next: top.next,
        })
    }

    /// Tâche `id`, ou `UnknownTask`.
    pub async fn task(&self, id: TaskId) -> Result<StoredTask, TaskFailure> {
        existing(self.query, id).await
    }
}

pub mod agenda;

#[cfg(test)]
mod tests;
