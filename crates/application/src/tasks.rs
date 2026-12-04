//! Cas d'usage des tâches : listes (« Mes tâches » créée d'office, créer,
//! renommer, supprimer), tâches (ajouter, modifier, cocher, décocher,
//! supprimer) et lectures d'écran.
//!
//! Les règles (tâche validée, saisie, cochée ou décochée, nom libre, liste
//! par défaut, pages) sont dans `norelly_domain::tasks` ; l'`UID` d'une
//! nouvelle tâche et l'instant courant sont fournis par l'appelant (le
//! domaine ne tire pas d'aléa et ne lit pas l'horloge).

pub mod export;
pub mod import;

use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{
    StoreError, TaskListSummary, TaskQuery, TaskStore, TaskStoreError, TimeZones,
};
use norelly_domain::tasks::edit::{TaskDraft, edited_task, new_task};
use norelly_domain::tasks::list::{
    StoredTaskList, TaskList, TaskListError, TaskListId, TaskListName, check_list_name_free,
    default_task_list, needs_default_list,
};
use norelly_domain::tasks::page::{
    StoredTask, TaskCursor, TaskFilter, TaskId, TaskPage, TaskPageSize,
};
use norelly_domain::tasks::task::TaskError;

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

    /// Supprime la tâche `id` ; `false` si elle n'existait plus.
    pub async fn delete(&self, id: TaskId) -> Result<bool, TaskFailure> {
        Ok(self.store.delete_task(id).await?)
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

    /// Page de tâches de la liste `list` (à faire ou faites).
    pub async fn page(
        &self,
        list: TaskListId,
        filter: TaskFilter,
        after: Option<TaskCursor>,
        size: TaskPageSize,
    ) -> Result<TaskPage, StoreError> {
        self.query.tasks(list, filter, after, size).await
    }

    /// Tâche `id`, ou `UnknownTask`.
    pub async fn task(&self, id: TaskId) -> Result<StoredTask, TaskFailure> {
        existing(self.query, id).await
    }
}

#[cfg(test)]
mod tests;
