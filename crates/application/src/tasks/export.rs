//! Cas d'usage de l'export d'une liste de tâches dans un fichier iCalendar
//! ([`ExportTaskList`]).
//!
//! Les règles (bornes, nom du fichier proposé) sont dans
//! `norelly_domain::tasks::export` ; la mise en forme passe par le port
//! [`CalendarCodec`], hors du runtime async. Toutes les tâches de la liste
//! sont écrites, faites comprises, dans l'ordre où elles ont été ajoutées,
//! avec leurs propriétés inconnues ; le lien vers un mail d'origine est
//! retiré avant la mise en forme.

use norelly_domain::calendar::codec::CalendarCodecError;
use norelly_domain::calendar::export::{CalendarExportError, check_export_size};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{CalendarCodec, StoreError, TaskQuery};
use norelly_domain::tasks::export::{
    MAX_TASK_EXPORT_TASKS, check_task_list_export, task_list_file_name,
};
use norelly_domain::tasks::list::TaskListId;
use norelly_domain::tasks::page::{
    MAX_TASK_PAGE, StoredTask, TaskFilter, TaskNow, TaskOrder, TaskPageSize, TaskView,
};

/// Export refusé.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TaskExportFailure {
    #[error("liste de tâches inconnue")]
    UnknownList,
    #[error(transparent)]
    Refused(#[from] CalendarExportError),
    #[error(transparent)]
    Codec(CalendarCodecError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<CalendarCodecError> for TaskExportFailure {
    fn from(e: CalendarCodecError) -> Self {
        match e {
            CalendarCodecError::TooLarge | CalendarCodecError::TooManyEvents => {
                Self::Refused(CalendarExportError::TooLarge)
            }
            CalendarCodecError::NotICalendar => Self::Codec(e),
        }
    }
}

/// Fichier iCalendar d'une liste exportée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskListFile {
    /// Nom proposé dans le sélecteur d'enregistrement.
    pub file_name: String,
    pub bytes: Vec<u8>,
    /// Nombre de tâches écrites.
    pub tasks: usize,
}

/// Cas d'usage : le fichier iCalendar de la liste `list` entière,
/// horodaté `stamp` pour les tâches qui n'en ont pas.
#[derive(Debug)]
pub struct ExportTaskList<'a, Q, C> {
    pub query: &'a Q,
    pub codec: &'a C,
}

impl<Q, C> ExportTaskList<'_, Q, C>
where
    Q: TaskQuery,
    C: CalendarCodec + Clone + 'static,
{
    pub async fn execute(
        &self,
        list: TaskListId,
        stamp: Instant,
    ) -> Result<TaskListFile, TaskExportFailure> {
        let name = self
            .query
            .task_lists()
            .await?
            .into_iter()
            .find(|summary| summary.stored.id == list)
            .ok_or(TaskExportFailure::UnknownList)?
            .stored
            .list
            .name;
        let stored = self.all(list, stamp).await?;
        // Le lien vers un mail d'origine ne sort jamais du poste.
        let tasks: Vec<_> = stored
            .into_iter()
            .map(|stored| stored.task.without_mail_link())
            .collect();
        let count = check_task_list_export(&tasks)?;
        let codec = self.codec.clone();
        let file_name = task_list_file_name(&name);
        let bytes =
            tokio::task::spawn_blocking(move || codec.encode_task_list(&name, &tasks, stamp))
                .await
                .map_err(|e| StoreError(format!("export interrompu : {e}")))??;
        check_export_size(bytes.len())?;
        Ok(TaskListFile {
            file_name,
            bytes,
            tasks: count,
        })
    }

    /// Toutes les tâches de `list`, dans l'ordre d'ajout, page après page ;
    /// au plus une de plus que la borne de l'export (savoir qu'elle est
    /// dépassée).
    async fn all(&self, list: TaskListId, now: Instant) -> Result<Vec<StoredTask>, StoreError> {
        let view = TaskView {
            filter: TaskFilter::All,
            order: TaskOrder::Added,
            now: TaskNow::utc(now),
        };
        let mut found = Vec::new();
        let mut after = None;
        loop {
            let page = self
                .query
                .tasks(list, &view, after, TaskPageSize::new(MAX_TASK_PAGE))
                .await?;
            found.extend(page.tasks);
            match page.next {
                Some(next) if found.len() <= MAX_TASK_EXPORT_TASKS => after = Some(next),
                _ => return Ok(found),
            }
        }
    }
}

#[cfg(test)]
mod tests;
