//! Tâches (VTODO) : `TaskStore` et `TaskQuery`.
//!
//! Une liste est une ligne de `task_lists`, une tâche une ligne de `tasks`
//! ([`record`] : JSON relu et revalidé par le domaine, parente et
//! propriétés inconnues dans leur propre colonne). Une ligne illisible (base modifiée
//! à la main) est écartée de la lecture et signalée une fois dans le
//! journal, sans son contenu ; elle se remplace et se supprime normalement.

mod record;

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use norelly_domain::ports::{StoreError, TaskListSummary, TaskQuery, TaskStore, TaskStoreError};
use norelly_domain::tasks::list::{StoredTaskList, TaskList, TaskListId, TaskListName};
use norelly_domain::tasks::page::{
    StoredTask, TaskCursor, TaskFilter, TaskId, TaskPage, TaskPageSize,
};
use norelly_domain::tasks::subtasks::TaskLink;
use norelly_domain::tasks::task::Task;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::contact_lists::tolerant;
use crate::{Database, store_error};

/// Lignes déjà signalées comme illisibles : chacune n'est journalisée
/// qu'une fois par lancement.
static REPORTED: Mutex<BTreeSet<(&'static str, i64)>> = Mutex::new(BTreeSet::new());

/// Ligne `id` de `table` écartée de la lecture. Seuls son identifiant et
/// la nature du défaut sont journalisés, jamais son contenu.
fn skip_corrupted(table: &'static str, id: i64, defect: &dyn std::fmt::Display) {
    let first = REPORTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert((table, id));
    if first {
        tracing::warn!(table, id, %defect, "ligne de tâches illisible écartée");
    }
}

/// Stockage SQLite des tâches.
#[derive(Debug, Clone)]
pub struct SqliteTaskStore {
    db: Database,
}

impl SqliteTaskStore {
    #[must_use]
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

fn list_exists(c: &Connection, id: TaskListId) -> Result<bool, StoreError> {
    c.query_row("SELECT 1 FROM task_lists WHERE id = ?1", [id.get()], |_| {
        Ok(())
    })
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
}

/// Une autre tâche que `except` porte l'`UID` `uid` dans la liste `list`.
fn uid_taken(
    c: &Connection,
    list: i64,
    uid: &str,
    except: Option<TaskId>,
) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT 1 FROM tasks WHERE list_id = ?1 AND uid = ?2 AND id IS NOT ?3",
        params![list, uid, except.map(TaskId::get)],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
}

fn new_task_id(raw: i64) -> Result<TaskId, StoreError> {
    TaskId::new(raw).ok_or_else(|| StoreError(format!("identifiant de tâche {raw}")))
}

impl TaskStore for SqliteTaskStore {
    async fn create_task_list(
        &self,
        list: &TaskList,
        default: bool,
    ) -> Result<StoredTaskList, TaskStoreError> {
        let list = list.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if default {
                    let taken = tx
                        .query_row("SELECT 1 FROM task_lists WHERE is_default = 1", [], |_| {
                            Ok(())
                        })
                        .optional()
                        .map_err(store_error)?;
                    if taken.is_some() {
                        return Ok(Err(TaskStoreError::DuplicateDefault));
                    }
                }
                tx.execute(
                    "INSERT INTO task_lists (name, is_default) VALUES (?1, ?2)",
                    params![list.name.as_str(), default],
                )
                .map_err(store_error)?;
                let raw = tx.last_insert_rowid();
                tx.commit().map_err(store_error)?;
                let id = TaskListId::new(raw)
                    .ok_or_else(|| StoreError(format!("identifiant de liste {raw}")))?;
                Ok(Ok(StoredTaskList { id, list, default }))
            })
            .await?
    }

    async fn rename_task_list(
        &self,
        id: TaskListId,
        name: &TaskListName,
    ) -> Result<(), TaskStoreError> {
        let name = name.as_str().to_owned();
        let changed = self
            .db
            .run(move |c| {
                c.execute(
                    "UPDATE task_lists SET name = ?2 WHERE id = ?1",
                    params![id.get(), name],
                )
                .map_err(store_error)
            })
            .await?;
        if changed == 0 {
            return Err(TaskStoreError::UnknownList);
        }
        Ok(())
    }

    async fn delete_task_list(&self, id: TaskListId) -> Result<usize, TaskStoreError> {
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                let default: Option<bool> = tx
                    .query_row(
                        "SELECT is_default FROM task_lists WHERE id = ?1",
                        [id.get()],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(store_error)?;
                match default {
                    None => return Ok(Err(TaskStoreError::UnknownList)),
                    Some(true) => return Ok(Err(TaskStoreError::DefaultList)),
                    Some(false) => {}
                }
                let tasks = tx
                    .execute("DELETE FROM tasks WHERE list_id = ?1", [id.get()])
                    .map_err(store_error)?;
                tx.execute("DELETE FROM task_lists WHERE id = ?1", [id.get()])
                    .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(tasks))
            })
            .await?
    }

    async fn create_task(
        &self,
        list: TaskListId,
        task: &Task,
    ) -> Result<StoredTask, TaskStoreError> {
        let data = record::encode(task)?;
        let task = task.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !list_exists(&tx, list)? {
                    return Ok(Err(TaskStoreError::UnknownList));
                }
                if uid_taken(&tx, list.get(), task.uid(), None)? {
                    return Ok(Err(TaskStoreError::DuplicateUid));
                }
                tx.execute(
                    "INSERT INTO tasks (list_id, uid, done, data, extra, parent_uid) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        list.get(),
                        task.uid(),
                        task.is_done(),
                        data,
                        task.input().extra.as_str(),
                        task.parent()
                    ],
                )
                .map_err(store_error)?;
                let id = new_task_id(tx.last_insert_rowid())?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(StoredTask { id, list, task }))
            })
            .await?
    }

    async fn replace_task(&self, id: TaskId, task: &Task) -> Result<(), TaskStoreError> {
        let data = record::encode(task)?;
        let task = task.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                let list: Option<i64> = tx
                    .query_row("SELECT list_id FROM tasks WHERE id = ?1", [id.get()], |r| {
                        r.get(0)
                    })
                    .optional()
                    .map_err(store_error)?;
                let Some(list) = list else {
                    return Ok(Err(TaskStoreError::UnknownTask));
                };
                if uid_taken(&tx, list, task.uid(), Some(id))? {
                    return Ok(Err(TaskStoreError::DuplicateUid));
                }
                tx.execute(
                    "UPDATE tasks SET uid = ?2, done = ?3, data = ?4, extra = ?5, \
                     parent_uid = ?6 WHERE id = ?1",
                    params![
                        id.get(),
                        task.uid(),
                        task.is_done(),
                        data,
                        task.input().extra.as_str(),
                        task.parent()
                    ],
                )
                .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }

    async fn delete_tasks(&self, ids: &[TaskId]) -> Result<usize, TaskStoreError> {
        let ids = id_array(ids)?;
        Ok(self
            .db
            .run(move |c| {
                c.execute(
                    "DELETE FROM tasks WHERE id IN (SELECT value FROM json_each(?1))",
                    [ids],
                )
                .map_err(store_error)
            })
            .await?)
    }

    async fn delete_task(&self, id: TaskId) -> Result<bool, TaskStoreError> {
        let deleted = self
            .db
            .run(move |c| {
                c.execute("DELETE FROM tasks WHERE id = ?1", [id.get()])
                    .map_err(store_error)
            })
            .await?;
        Ok(deleted > 0)
    }

    async fn import_tasks(
        &self,
        list: TaskListId,
        create: &[Task],
        replace: &[Task],
    ) -> Result<(), TaskStoreError> {
        let rows = |tasks: &[Task]| {
            tasks
                .iter()
                .map(|task| Ok((record::encode(task)?, task.clone())))
                .collect::<Result<Vec<_>, StoreError>>()
        };
        let create = rows(create)?;
        let replace = rows(replace)?;
        self.db
            .run(move |c| {
                // Un refus abandonne la transaction : rien n'est écrit.
                let tx = c.transaction().map_err(store_error)?;
                if !list_exists(&tx, list)? {
                    return Ok(Err(TaskStoreError::UnknownList));
                }
                for (data, task) in &replace {
                    let changed = tx
                        .execute(
                            "UPDATE tasks SET done = ?3, data = ?4, extra = ?5, parent_uid = ?6 \
                             WHERE list_id = ?1 AND uid = ?2",
                            params![
                                list.get(),
                                task.uid(),
                                task.is_done(),
                                data,
                                task.input().extra.as_str(),
                                task.parent()
                            ],
                        )
                        .map_err(store_error)?;
                    if changed == 0 {
                        return Ok(Err(TaskStoreError::UnknownTask));
                    }
                }
                for (data, task) in &create {
                    if uid_taken(&tx, list.get(), task.uid(), None)? {
                        return Ok(Err(TaskStoreError::DuplicateUid));
                    }
                    tx.execute(
                        "INSERT INTO tasks (list_id, uid, done, data, extra, parent_uid) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![
                            list.get(),
                            task.uid(),
                            task.is_done(),
                            data,
                            task.input().extra.as_str(),
                            task.parent()
                        ],
                    )
                    .map_err(store_error)?;
                }
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }
}

// ---------------------------------------------------------------------
// Lecture
// ---------------------------------------------------------------------

/// Colonnes d'une liste (identifiant, nom, par défaut, tâches à faire,
/// tâches faites), revalidées par le domaine.
fn read_list(r: &Row<'_>) -> rusqlite::Result<Option<TaskListSummary>> {
    let id: i64 = r.get(0)?;
    let fields = (
        tolerant(r.get::<_, String>(1))?,
        tolerant(r.get::<_, bool>(2))?,
        r.get::<_, i64>(3)?,
        r.get::<_, i64>(4)?,
    );
    let (Some(name), Some(default), open, done) = fields else {
        skip_corrupted("task_lists", id, &"type de colonne");
        return Ok(None);
    };
    let (Some(list_id), Ok(name)) = (TaskListId::new(id), TaskListName::new(&name)) else {
        skip_corrupted("task_lists", id, &"identifiant ou nom");
        return Ok(None);
    };
    Ok(Some(TaskListSummary {
        stored: StoredTaskList {
            id: list_id,
            list: TaskList { name },
            default,
        },
        open: usize::try_from(open).unwrap_or(0),
        done: usize::try_from(done).unwrap_or(0),
    }))
}

/// Borne de [`record::MAX_TASK_DATA_BYTES`], liée aux requêtes qui lisent
/// `tasks.data` : au-delà, la colonne n'est pas lue (`octet_length` compte
/// les octets sans charger le contenu) et la ligne est marquée trop grosse
/// (dernière colonne).
fn max_task_data_bytes() -> i64 {
    i64::try_from(record::MAX_TASK_DATA_BYTES).unwrap_or(i64::MAX)
}

/// Lien d'une tâche vers sa parente (identifiant, `UID`, `UID` de la
/// parente, faite) ; `None` pour une ligne aux colonnes illisibles.
fn read_link(r: &Row<'_>) -> rusqlite::Result<Option<TaskLink>> {
    let id: i64 = r.get(0)?;
    let fields = (
        TaskId::new(id),
        tolerant(r.get::<_, String>(1))?,
        tolerant(r.get::<_, Option<String>>(2))?,
        tolerant(r.get::<_, bool>(3))?,
    );
    let (Some(task), Some(uid), Some(parent), Some(done)) = fields else {
        skip_corrupted("tasks", id, &"type de colonne");
        return Ok(None);
    };
    Ok(Some(TaskLink {
        id: task,
        uid,
        parent,
        done,
    }))
}

/// Identifiants `ids` en tableau JSON, lié à `json_each`.
fn id_array(ids: &[TaskId]) -> Result<String, StoreError> {
    serde_json::to_string(&ids.iter().map(|id| id.get()).collect::<Vec<_>>())
        .map_err(|e| StoreError(format!("identifiants de tâches : {e}")))
}

/// Une tâche lue : son identifiant, et la tâche si elle est lisible.
fn read_task(r: &Row<'_>) -> rusqlite::Result<(i64, Option<StoredTask>)> {
    let id: i64 = r.get(0)?;
    let data = if tolerant(r.get::<_, bool>(5))? == Some(true) {
        Some(Err(record::TaskDefect::TooLarge))
    } else {
        tolerant(r.get::<_, String>(3))?.map(Ok)
    };
    let fields = (
        tolerant(r.get::<_, i64>(1))?,
        tolerant(r.get::<_, String>(2))?,
        data,
        tolerant(r.get::<_, String>(4))?,
        tolerant(r.get::<_, Option<String>>(6))?,
    );
    let (Some(list), Some(uid), Some(data), Some(extra), Some(parent)) = fields else {
        skip_corrupted("tasks", id, &"type de colonne");
        return Ok((id, None));
    };
    let decoded = data.and_then(|data| record::decode(&uid, parent, &data, extra));
    let stored = match (TaskId::new(id), TaskListId::new(list), decoded) {
        (Some(id), Some(list), Ok(task)) => Some(StoredTask { id, list, task }),
        (_, _, Err(defect)) => {
            skip_corrupted("tasks", id, &defect);
            None
        }
        _ => {
            skip_corrupted("tasks", id, &"identifiant");
            None
        }
    };
    Ok((id, stored))
}

impl TaskQuery for SqliteTaskStore {
    async fn task_links(&self, list: TaskListId) -> Result<Vec<TaskLink>, StoreError> {
        self.db
            .read(move |c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT id, uid, parent_uid, done FROM tasks \
                         WHERE list_id = ?1 ORDER BY id",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map([list.get()], read_link)
                    .map_err(store_error)?;
                let mut links = Vec::new();
                for row in rows {
                    links.extend(row.map_err(store_error)?);
                }
                Ok(links)
            })
            .await
    }

    async fn tasks_by_id(&self, ids: &[TaskId]) -> Result<Vec<StoredTask>, StoreError> {
        let ids = id_array(ids)?;
        let rows = self
            .db
            .read(move |c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT id, list_id, uid, \
                         CASE WHEN octet_length(data) <= ?2 THEN data END, extra, \
                         octet_length(data) > ?2, parent_uid \
                         FROM tasks WHERE id IN (SELECT value FROM json_each(?1)) \
                         ORDER BY id",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map(params![ids, max_task_data_bytes()], read_task)
                    .map_err(store_error)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(store_error)
            })
            .await?;
        Ok(rows.into_iter().filter_map(|(_, task)| task).collect())
    }

    async fn task_lists(&self) -> Result<Vec<TaskListSummary>, StoreError> {
        self.db
            .read(|c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT l.id, l.name, l.is_default, \
                         (SELECT count(*) FROM tasks t WHERE t.list_id = l.id AND t.done = 0), \
                         (SELECT count(*) FROM tasks t WHERE t.list_id = l.id AND t.done = 1) \
                         FROM task_lists l ORDER BY l.is_default DESC, l.id",
                    )
                    .map_err(store_error)?;
                let rows = stmt.query_map([], read_list).map_err(store_error)?;
                let mut lists = Vec::new();
                for row in rows {
                    lists.extend(row.map_err(store_error)?);
                }
                Ok(lists)
            })
            .await
    }

    async fn tasks(
        &self,
        list: TaskListId,
        filter: TaskFilter,
        after: Option<TaskCursor>,
        size: TaskPageSize,
    ) -> Result<TaskPage, StoreError> {
        let done = filter == TaskFilter::Done;
        let after = after.map_or(0, |cursor| cursor.last().get());
        let limit = i64::try_from(size.get()).unwrap_or(i64::MAX) + 1;
        let rows = self
            .db
            .read(move |c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT id, list_id, uid, \
                         CASE WHEN octet_length(data) <= ?5 THEN data END, extra, \
                         octet_length(data) > ?5, parent_uid \
                         FROM tasks WHERE list_id = ?1 AND done = ?2 AND id > ?3 \
                         ORDER BY id LIMIT ?4",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map(
                        params![list.get(), done, after, limit, max_task_data_bytes()],
                        read_task,
                    )
                    .map_err(store_error)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(store_error)
            })
            .await?;
        // Le curseur suit les lignes lues, lisibles ou non : une tâche
        // illisible ne coupe pas la pagination.
        let more = rows.len() > size.get();
        let page: Vec<(i64, Option<StoredTask>)> = rows.into_iter().take(size.get()).collect();
        let next = if more {
            page.last()
                .and_then(|(id, _)| TaskId::new(*id))
                .map(TaskCursor::after)
        } else {
            None
        };
        Ok(TaskPage {
            tasks: page.into_iter().filter_map(|(_, task)| task).collect(),
            next,
        })
    }

    async fn task(&self, id: TaskId) -> Result<Option<StoredTask>, StoreError> {
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT id, list_id, uid, \
                     CASE WHEN octet_length(data) <= ?2 THEN data END, extra, \
                     octet_length(data) > ?2, parent_uid \
                     FROM tasks WHERE id = ?1",
                    params![id.get(), max_task_data_bytes()],
                    read_task,
                )
                .optional()
                .map(|found| found.and_then(|(_, task)| task))
                .map_err(store_error)
            })
            .await
    }

    async fn tasks_with_uids(&self, uids: &[String]) -> Result<Vec<StoredTask>, StoreError> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let wanted: std::collections::HashSet<String> = uids.iter().cloned().collect();
        self.db
            .read(move |c| {
                // Les identifiants et UID seulement d'abord : le contenu
                // n'est lu que pour les tâches cherchées.
                let mut stmt = c
                    .prepare_cached("SELECT id, uid FROM tasks ORDER BY id")
                    .map_err(store_error)?;
                let ids = stmt
                    .query_map([], |r| {
                        Ok((r.get::<_, i64>(0)?, tolerant(r.get::<_, String>(1))?))
                    })
                    .map_err(store_error)?
                    .filter_map(|row| match row {
                        Ok((id, Some(uid))) if wanted.contains(&uid) => Some(Ok(id)),
                        Ok(_) => None,
                        Err(e) => Some(Err(store_error(e))),
                    })
                    .collect::<Result<Vec<i64>, StoreError>>()?;
                let mut found = Vec::new();
                for id in ids {
                    let task = c
                        .query_row(
                            "SELECT id, list_id, uid, \
                             CASE WHEN octet_length(data) <= ?2 THEN data END, extra, \
                             octet_length(data) > ?2, parent_uid \
                             FROM tasks WHERE id = ?1",
                            params![id, max_task_data_bytes()],
                            read_task,
                        )
                        .optional()
                        .map_err(store_error)?;
                    found.extend(task.and_then(|(_, task)| task));
                }
                Ok(found)
            })
            .await
    }
}

#[cfg(test)]
mod tests;
