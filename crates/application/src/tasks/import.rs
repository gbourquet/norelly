//! Cas d'usage de l'import des tâches d'un fichier iCalendar, lues avec
//! ses événements ([`DecodedTasks`]) : aperçu pour chaque liste de
//! destination possible ([`PreviewTaskImport`]), puis import en une
//! transaction dans une liste ([`ApplyTaskImport`]).
//!
//! Le plan (ajoutées, mises à jour, ignorées) est celui du domaine
//! ([`norelly_domain::tasks::import::plan_task_import`]), calculé contre les
//! tâches de même `UID` de la liste de destination. L'import recalcule le
//! plan contre la liste du moment ; une liste qui change entre cette
//! relecture et l'écriture
//! ([`norelly_domain::tasks::import::task_plan_outdated`]) est relue et le
//! plan recalculé, au plus [`MAX_CALENDAR_IMPORT_ATTEMPTS`] fois. Le plan
//! reçoit aussi les parentes citées par les tâches de la liste (liens
//! relus à chaque tentative) : une pièce jointe n'y prend pas une
//! sous-tâche de l'utilisateur.

use std::collections::HashMap;

use norelly_domain::calendar::codec::DecodedTasks;
use norelly_domain::calendar::import::{
    CalendarImportCounts, ImportSource, MAX_CALENDAR_IMPORT_ATTEMPTS,
};
use norelly_domain::ports::{StoreError, TaskQuery, TaskStore, TaskStoreError};
use norelly_domain::tasks::import::{
    count_task_import, plan_task_import, task_import_uids, task_plan_outdated,
};
use norelly_domain::tasks::list::{TaskListId, TaskListName};
use norelly_domain::tasks::subtasks::TaskLink;
use norelly_domain::tasks::task::Task;

use super::TaskFailure;
use crate::calendar::import::CalendarImportOrigin;

/// `UID` cités comme parente par les tâches `links` d'une liste.
fn cited(links: &[TaskLink]) -> Vec<&str> {
    links
        .iter()
        .filter_map(|link| link.parent.as_deref())
        .collect()
}

/// Ce qu'un import ferait dans une liste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskImportTarget {
    pub list: TaskListId,
    /// Nom de la liste, pour le choix de la destination.
    pub name: TaskListName,
    /// Liste par défaut (« Mes tâches »), proposée d'office.
    pub default: bool,
    pub counts: CalendarImportCounts,
}

/// Aperçu de l'import des tâches d'un fichier.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskImportPreview {
    /// Tâches lues.
    pub tasks: usize,
    /// Tâches du fichier écartées à la lecture.
    pub invalid: usize,
    /// Dans chaque liste, dans l'ordre des listes (la liste par défaut
    /// d'abord).
    pub lists: Vec<TaskImportTarget>,
}

/// Cas d'usage : aperçu de l'import des tâches lues, pour chaque liste.
#[derive(Debug)]
pub struct PreviewTaskImport<'a, Q> {
    pub query: &'a Q,
}

impl<Q: TaskQuery> PreviewTaskImport<'_, Q> {
    pub async fn execute(
        &self,
        origin: CalendarImportOrigin,
        decoded: &DecodedTasks,
    ) -> Result<TaskImportPreview, StoreError> {
        let source = ImportSource::from(origin);
        let found = self
            .query
            .tasks_with_uids(&task_import_uids(&decoded.tasks))
            .await?;
        let mut by_list: HashMap<TaskListId, Vec<&Task>> = HashMap::new();
        for stored in &found {
            by_list.entry(stored.list).or_default().push(&stored.task);
        }
        let mut lists = Vec::new();
        for summary in self.query.task_lists().await? {
            let list = summary.stored.id;
            let existing = by_list.get(&list).map_or(&[][..], Vec::as_slice);
            let links = self.query.task_links(list).await?;
            lists.push(TaskImportTarget {
                list,
                name: summary.stored.list.name,
                default: summary.stored.default,
                counts: count_task_import(&decoded.tasks, existing, &cited(&links), source),
            });
        }
        Ok(TaskImportPreview {
            tasks: decoded.tasks.len(),
            invalid: decoded.skipped,
            lists,
        })
    }
}

/// Cas d'usage : importe les tâches lues dans la liste `list`, en une
/// transaction.
#[derive(Debug)]
pub struct ApplyTaskImport<'a, S> {
    pub store: &'a S,
}

impl<S: TaskStore + TaskQuery> ApplyTaskImport<'_, S> {
    pub async fn execute(
        &self,
        origin: CalendarImportOrigin,
        decoded: &DecodedTasks,
        list: TaskListId,
    ) -> Result<CalendarImportCounts, TaskFailure> {
        let source = ImportSource::from(origin);
        let known = self.store.task_lists().await?;
        if !known.iter().any(|summary| summary.stored.id == list) {
            return Err(TaskStoreError::UnknownList.into());
        }
        let uids = task_import_uids(&decoded.tasks);
        let mut attempt = 1;
        loop {
            let existing: Vec<Task> = self
                .store
                .tasks_with_uids(&uids)
                .await?
                .into_iter()
                .filter(|stored| stored.list == list)
                .map(|stored| stored.task)
                .collect();
            let links = self.store.task_links(list).await?;
            let plan = plan_task_import(&decoded.tasks, &existing, &cited(&links), source);
            if plan.is_noop() {
                return Ok(plan.counts());
            }
            match self
                .store
                .import_tasks(list, &plan.create, &plan.replace)
                .await
            {
                Ok(()) => return Ok(plan.counts()),
                Err(e) if task_plan_outdated(&e) && attempt < MAX_CALENDAR_IMPORT_ATTEMPTS => {
                    attempt += 1;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests;
