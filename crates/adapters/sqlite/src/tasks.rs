//! Tâches (VTODO) : `TaskStore` et `TaskQuery`.
//!
//! Une liste est une ligne de `task_lists`, une tâche une ligne de `tasks`
//! ([`record`] : JSON relu et revalidé par le domaine, parente et
//! propriétés inconnues dans leur propre colonne ; jour d'échéance dans
//! `due_day`, pour lire les tâches d'une période de l'agenda par un index). Une ligne illisible (base modifiée
//! à la main) est écartée de la lecture et signalée une fois dans le
//! journal, sans son contenu ; elle se remplace et se supprime normalement.
//!
//! Chaque écriture range aussi le rang de priorité et la clé d'échéance
//! de la tâche ([`TaskDueKey`], fuseaux résolus par le port `zones`), de
//! quoi filtrer et trier en SQL ([`TaskView`]) sans relire le JSON.

mod record;
mod remote;

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use norelly_domain::calendar::event::{MAX_EVENT_UID_CHARS, MAX_OPAQUE_PROPERTIES_BYTES};
use norelly_domain::calendar::time::{Date, Instant};
use norelly_domain::ports::{
    StoreError, TaskListSummary, TaskQuery, TaskStore, TaskStoreError, TimeZones,
};
use norelly_domain::tasks::agenda::{
    DueCursor, DueDays, DueScope, DueTasks, MAX_AGENDA_TASKS, due_day,
};
use norelly_domain::tasks::list::{StoredTaskList, TaskList, TaskListId, TaskListName};
use norelly_domain::tasks::page::{
    NO_DUE_SORT, StoredTask, TaskCursor, TaskDueKey, TaskFilter, TaskId, TaskOrder, TaskPage,
    TaskPageSize, TaskSortKey, TaskView,
};
use norelly_domain::tasks::priority::priority_rank;
use norelly_domain::tasks::subtasks::TaskLink;
use norelly_domain::tasks::task::Task;
use rusqlite::{Connection, OptionalExtension, Row, ToSql, named_params, params};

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

/// Stockage SQLite des tâches ; `zones` résout le fuseau des échéances
/// à l'écriture.
#[derive(Debug, Clone)]
pub struct SqliteTaskStore<Z> {
    db: Database,
    zones: Z,
}

impl<Z: TimeZones> SqliteTaskStore<Z> {
    #[must_use]
    pub const fn new(db: Database, zones: Z) -> Self {
        Self { db, zones }
    }

    /// Colonnes de tri et de filtre de `task` : rang de priorité,
    /// échéance murale, échéance en instant.
    fn keys(&self, task: &Task) -> SortColumns {
        let due = TaskDueKey::of(task, &self.zones);
        SortColumns {
            priority_rank: priority_rank(task.input().priority),
            due_local: due.local,
            due_at: due.at.map(Instant::unix_seconds),
        }
    }
}

/// Colonnes `priority_rank`, `due_local`, `due_at` d'une tâche.
#[derive(Debug, Clone, Copy)]
struct SortColumns {
    priority_rank: i64,
    due_local: Option<i64>,
    due_at: Option<i64>,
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

/// Colonne `due_day` de `task` : jour de son échéance tel qu'écrit, en
/// jours depuis le 1er janvier 1970 ; `NULL` sans échéance.
fn due_day_of(task: &Task) -> Option<i64> {
    task.input()
        .due
        .as_ref()
        .map(|due| due_day(due).days_since_epoch())
}

fn new_task_id(raw: i64) -> Result<TaskId, StoreError> {
    TaskId::new(raw).ok_or_else(|| StoreError(format!("identifiant de tâche {raw}")))
}

impl<Z: TimeZones> TaskStore for SqliteTaskStore<Z> {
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
        let keys = self.keys(task);
        let task = task.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !list_exists(&tx, list)? {
                    return Ok(Err(TaskStoreError::UnknownList));
                }
                if is_list_read_only(&tx, list.get())? {
                    return Ok(Err(TaskStoreError::ReadOnlyList));
                }
                if uid_taken(&tx, list.get(), task.uid(), None)? {
                    return Ok(Err(TaskStoreError::DuplicateUid));
                }
                tx.execute(
                    "INSERT INTO tasks (list_id, uid, done, data, extra, parent_uid, \
                     priority_rank, due_local, due_at, due_day) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        list.get(),
                        task.uid(),
                        task.is_done(),
                        data,
                        task.input().extra.as_str(),
                        task.parent(),
                        keys.priority_rank,
                        keys.due_local,
                        keys.due_at,
                        due_day_of(&task)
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
        let keys = self.keys(task);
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
                if is_list_read_only(&tx, list)? {
                    return Ok(Err(TaskStoreError::ReadOnlyList));
                }
                if uid_taken(&tx, list, task.uid(), Some(id))? {
                    return Ok(Err(TaskStoreError::DuplicateUid));
                }
                tx.execute(
                    "UPDATE tasks SET uid = ?2, done = ?3, data = ?4, extra = ?5, \
                     parent_uid = ?6, priority_rank = ?7, due_local = ?8, due_at = ?9, \
                     due_day = ?10 \
                     WHERE id = ?1",
                    params![
                        id.get(),
                        task.uid(),
                        task.is_done(),
                        data,
                        task.input().extra.as_str(),
                        task.parent(),
                        keys.priority_rank,
                        keys.due_local,
                        keys.due_at,
                        due_day_of(&task)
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
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if touches_read_only_list(&tx, &ids)? {
                    return Ok(Err(TaskStoreError::ReadOnlyList));
                }
                let deleted = tx
                    .execute(
                        "DELETE FROM tasks WHERE id IN (SELECT value FROM json_each(?1))",
                        [&ids],
                    )
                    .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(deleted))
            })
            .await?
    }

    async fn delete_task(&self, id: TaskId) -> Result<bool, TaskStoreError> {
        Ok(self.delete_tasks(&[id]).await? > 0)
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
                .map(|task| Ok((record::encode(task)?, self.keys(task), task.clone())))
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
                if is_list_read_only(&tx, list.get())? {
                    return Ok(Err(TaskStoreError::ReadOnlyList));
                }
                for (data, keys, task) in &replace {
                    let changed = tx
                        .execute(
                            "UPDATE tasks SET done = ?3, data = ?4, extra = ?5, parent_uid = ?6, \
                             priority_rank = ?7, due_local = ?8, due_at = ?9, due_day = ?10 \
                             WHERE list_id = ?1 AND uid = ?2",
                            params![
                                list.get(),
                                task.uid(),
                                task.is_done(),
                                data,
                                task.input().extra.as_str(),
                                task.parent(),
                                keys.priority_rank,
                                keys.due_local,
                                keys.due_at,
                                due_day_of(task)
                            ],
                        )
                        .map_err(store_error)?;
                    if changed == 0 {
                        return Ok(Err(TaskStoreError::UnknownTask));
                    }
                }
                for (data, keys, task) in &create {
                    if uid_taken(&tx, list.get(), task.uid(), None)? {
                        return Ok(Err(TaskStoreError::DuplicateUid));
                    }
                    tx.execute(
                        "INSERT INTO tasks (list_id, uid, done, data, extra, parent_uid, \
                         priority_rank, due_local, due_at, due_day) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                        params![
                            list.get(),
                            task.uid(),
                            task.is_done(),
                            data,
                            task.input().extra.as_str(),
                            task.parent(),
                            keys.priority_rank,
                            keys.due_local,
                            keys.due_at,
                            due_day_of(task)
                        ],
                    )
                    .map_err(store_error)?;
                }
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }

    async fn advance_task(
        &self,
        id: TaskId,
        next: &Task,
        done: &Task,
        subtasks: &[StoredTask],
    ) -> Result<StoredTask, TaskStoreError> {
        let done_data = record::encode(done)?;
        let done_keys = self.keys(done);
        let done = done.clone();
        // La tâche avancée puis ses sous-tâches, chacune à sa place.
        let replaced = std::iter::once((id, next))
            .chain(subtasks.iter().map(|sub| (sub.id, &sub.task)))
            .map(|(row, task)| Ok((row, record::encode(task)?, self.keys(task), task.clone())))
            .collect::<Result<Vec<_>, StoreError>>()?;
        let next = next.clone();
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
                if is_list_read_only(&tx, list)? {
                    return Ok(Err(TaskStoreError::ReadOnlyList));
                }
                // Un refus abandonne la transaction : rien n'est écrit.
                for (row, ..) in &replaced {
                    if !task_in_list(&tx, *row, list)? {
                        return Ok(Err(TaskStoreError::UnknownTask));
                    }
                }
                if next.uid() == done.uid() || uid_taken(&tx, list, done.uid(), Some(id))? {
                    return Ok(Err(TaskStoreError::DuplicateUid));
                }
                for (row, _, _, task) in &replaced {
                    if uid_taken(&tx, list, task.uid(), Some(*row))? {
                        return Ok(Err(TaskStoreError::DuplicateUid));
                    }
                }
                for (row, data, keys, task) in &replaced {
                    update_task_row(&tx, *row, data, keys, task)?;
                }
                tx.execute(
                    "INSERT INTO tasks (list_id, uid, done, data, extra, parent_uid, due_day, \
                     priority_rank, due_local, due_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        list,
                        done.uid(),
                        done.is_done(),
                        done_data,
                        done.input().extra.as_str(),
                        done.parent(),
                        due_day_of(&done),
                        done_keys.priority_rank,
                        done_keys.due_local,
                        done_keys.due_at
                    ],
                )
                .map_err(store_error)?;
                let added = new_task_id(tx.last_insert_rowid())?;
                let list = TaskListId::new(list)
                    .ok_or_else(|| StoreError(format!("identifiant de liste {list}")))?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(StoredTask {
                    id: added,
                    list,
                    task: done,
                }))
            })
            .await?
    }

    async fn complete_tasks(
        &self,
        id: TaskId,
        done: &Task,
        subtasks: &[StoredTask],
    ) -> Result<(), TaskStoreError> {
        // La tâche cochée puis ses sous-tâches, chacune à sa place.
        let replaced = std::iter::once((id, done))
            .chain(subtasks.iter().map(|sub| (sub.id, &sub.task)))
            .map(|(row, task)| Ok((row, record::encode(task)?, self.keys(task), task.clone())))
            .collect::<Result<Vec<_>, StoreError>>()?;
        self.db
            .run(move |c| {
                // Un refus abandonne la transaction : rien n'est écrit.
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
                if is_list_read_only(&tx, list)? {
                    return Ok(Err(TaskStoreError::ReadOnlyList));
                }
                for (row, ..) in &replaced {
                    if !task_in_list(&tx, *row, list)? {
                        return Ok(Err(TaskStoreError::UnknownTask));
                    }
                }
                for (row, _, _, task) in &replaced {
                    if uid_taken(&tx, list, task.uid(), Some(*row))? {
                        return Ok(Err(TaskStoreError::DuplicateUid));
                    }
                }
                for (row, data, keys, task) in &replaced {
                    update_task_row(&tx, *row, data, keys, task)?;
                }
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }
}

/// La tâche `row` est dans la liste `list`.
fn task_in_list(c: &Connection, row: TaskId, list: i64) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT 1 FROM tasks WHERE id = ?1 AND list_id = ?2",
        params![row.get(), list],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
}

/// Remplace la ligne `row` par `task` (encodée en `data`), à sa place.
fn update_task_row(
    c: &Connection,
    row: TaskId,
    data: &str,
    keys: &SortColumns,
    task: &Task,
) -> Result<(), StoreError> {
    c.execute(
        "UPDATE tasks SET uid = ?2, done = ?3, data = ?4, extra = ?5, \
         parent_uid = ?6, due_day = ?7, priority_rank = ?8, due_local = ?9, \
         due_at = ?10 WHERE id = ?1",
        params![
            row.get(),
            task.uid(),
            task.is_done(),
            data,
            task.input().extra.as_str(),
            task.parent(),
            due_day_of(task),
            keys.priority_rank,
            keys.due_local,
            keys.due_at
        ],
    )
    .map(|_| ())
    .map_err(store_error)
}

/// La liste `list` est reliée à une liste du serveur sans droit
/// d'écriture : seule la synchronisation écrit ses tâches.
fn is_list_read_only(c: &Connection, list: i64) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT 1 FROM caldav_task_lists WHERE list_id = ?1 AND writable = 0",
        [list],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
}

/// L'une des tâches `ids` (tableau JSON) est dans une liste en lecture
/// seule.
fn touches_read_only_list(c: &Connection, ids: &str) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT 1 FROM tasks t JOIN caldav_task_lists l ON l.list_id = t.list_id \
         WHERE l.writable = 0 AND t.id IN (SELECT value FROM json_each(?1)) LIMIT 1",
        [ids],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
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
        r.get::<_, bool>(5)?,
    );
    let (Some(name), Some(default), open, done, read_only) = fields else {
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
        read_only,
    }))
}

/// Borne de [`record::MAX_TASK_DATA_BYTES`], liée aux requêtes qui lisent
/// `tasks.data` : au-delà, la colonne n'est pas lue (`octet_length` compte
/// les octets sans charger le contenu) et la ligne est marquée trop grosse
/// (dernière colonne).
fn max_task_data_bytes() -> i64 {
    i64::try_from(record::MAX_TASK_DATA_BYTES).unwrap_or(i64::MAX)
}

/// Octets au plus d'un `UID` (de la tâche ou de sa parente) que le
/// domaine accepte : [`MAX_EVENT_UID_CHARS`] caractères de quatre octets.
fn max_uid_bytes() -> i64 {
    i64::try_from(4 * MAX_EVENT_UID_CHARS).unwrap_or(i64::MAX)
}

/// Bornes liées des colonnes de [`TASK_COLUMNS`], ajoutées aux
/// paramètres d'une requête par [`with_bounds`] : JSON, propriétés
/// inconnues ([`MAX_OPAQUE_PROPERTIES_BYTES`]) et `UID`.
fn task_bounds() -> [(&'static str, i64); 3] {
    [
        (":max_data", max_task_data_bytes()),
        (
            ":max_extra",
            i64::try_from(MAX_OPAQUE_PROPERTIES_BYTES).unwrap_or(i64::MAX),
        ),
        (":max_uid", max_uid_bytes()),
    ]
}

/// Paramètres `own` d'une requête suivis des bornes `bounds`.
fn with_bounds<'a>(
    own: &[(&'a str, &'a dyn ToSql)],
    bounds: &'a [(&'static str, i64)],
) -> Vec<(&'a str, &'a dyn ToSql)> {
    own.iter()
        .copied()
        .chain(
            bounds
                .iter()
                .map(|(name, value)| (*name, value as &dyn ToSql)),
        )
        .collect()
}

/// Colonnes d'une tâche lue par [`read_task`] : identifiant, liste,
/// `UID`, JSON, propriétés inconnues, ligne trop grosse, `UID` de la
/// parente. Une colonne de texte au-delà de sa borne ([`task_bounds`])
/// n'est pas chargée (`octet_length` compte les octets sans lire le
/// contenu) : elle vaut `NULL` et la ligne est marquée trop grosse.
const TASK_COLUMNS: &str = "id, list_id, \
    CASE WHEN octet_length(uid) <= :max_uid THEN uid END, \
    CASE WHEN octet_length(data) <= :max_data THEN data END, \
    CASE WHEN octet_length(extra) <= :max_extra THEN extra END, \
    octet_length(data) > :max_data OR octet_length(extra) > :max_extra \
    OR octet_length(uid) > :max_uid OR coalesce(octet_length(parent_uid), 0) > :max_uid, \
    CASE WHEN octet_length(parent_uid) <= :max_uid THEN parent_uid END";

/// Tâches à échéance d'une période ([`TaskQuery::tasks_due`]) : jours
/// `:first` à `:last` par l'index de `due_day`, après le jour
/// `:after_day` et l'identifiant `:after_id` s'ils sont donnés, dans cet
/// ordre puis par identifiant. Avec `:ringing`, seules celles qui
/// sonnent encore et ont au moins un rappel
/// ([`norelly_domain::tasks::agenda::DueScope`]) : ni faites (`done`), ni
/// annulées (état `:cancelled` du JSON), avec un tableau `reminders` non
/// vide ; le JSON n'est lu qu'en deçà de sa borne et s'il est valide, une
/// ligne illisible ne sonne pas.
const TASKS_DUE_FROM: &str = "FROM tasks \
    WHERE due_day BETWEEN :first AND :last \
    AND (:after_day IS NULL OR due_day > :after_day \
      OR (due_day = :after_day AND id > :after_id)) \
    AND (NOT :ringing OR (done = 0 AND CASE \
      WHEN octet_length(data) > :max_data THEN 0 \
      WHEN NOT json_valid(data) THEN 0 \
      WHEN json_extract(data, '$.status') IS :cancelled THEN 0 \
      ELSE coalesce(json_array_length(data, '$.reminders'), 0) > 0 END)) \
    ORDER BY due_day, id LIMIT :limit";

/// Lien d'une tâche vers sa parente (identifiant, `UID`, `UID` de la
/// parente, faite, rang de priorité, échéance murale, échéance en
/// instant) ; `None` pour une ligne aux colonnes illisibles.
fn read_link(r: &Row<'_>) -> rusqlite::Result<Option<TaskLink>> {
    let id: i64 = r.get(0)?;
    let fields = (
        TaskId::new(id),
        tolerant(r.get::<_, String>(1))?,
        tolerant(r.get::<_, Option<String>>(2))?,
        tolerant(r.get::<_, bool>(3))?,
        tolerant(r.get::<_, i64>(4))?,
        tolerant(r.get::<_, Option<i64>>(5))?,
        tolerant(r.get::<_, Option<i64>>(6))?,
    );
    let (Some(task), Some(uid), Some(parent), Some(done), Some(rank), Some(local), Some(at)) =
        fields
    else {
        skip_corrupted("tasks", id, &"type de colonne");
        return Ok(None);
    };
    let Ok(at) = at.map(Instant::from_unix_seconds).transpose() else {
        skip_corrupted("tasks", id, &"échéance hors bornes");
        return Ok(None);
    };
    Ok(Some(TaskLink {
        id: task,
        uid,
        parent,
        done,
        rank,
        due: TaskDueKey { local, at },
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
    if tolerant(r.get::<_, bool>(5))? == Some(true) {
        skip_corrupted("tasks", id, &"colonne trop grosse");
        return Ok((id, None));
    }
    let fields = (
        tolerant(r.get::<_, i64>(1))?,
        tolerant(r.get::<_, String>(2))?,
        tolerant(r.get::<_, String>(3))?,
        tolerant(r.get::<_, String>(4))?,
        tolerant(r.get::<_, Option<String>>(6))?,
    );
    let (Some(list), Some(uid), Some(data), Some(extra), Some(parent)) = fields else {
        skip_corrupted("tasks", id, &"type de colonne");
        return Ok((id, None));
    };
    let decoded = record::decode(&uid, parent, &data, extra);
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

/// Code SQL d'un filtre (paramètre `:filter` de [`TASK_PAGE_FROM`]).
const fn filter_code(filter: TaskFilter) -> i64 {
    match filter {
        TaskFilter::Open => 0,
        TaskFilter::Today => 1,
        TaskFilter::Overdue => 2,
        TaskFilter::Done => 3,
        TaskFilter::All => 4,
    }
}

/// Code SQL d'un ordre (paramètre `:order` de [`TASK_PAGE_FROM`]).
const fn order_code(order: TaskOrder) -> i64 {
    match order {
        TaskOrder::Added => 0,
        TaskOrder::Due => 1,
        TaskOrder::Priority => 2,
    }
}

/// Page de tâches d'une liste : le filtre et l'ordre sont des paramètres
/// (codes de [`filter_code`] et [`order_code`]), comme l'instant courant
/// ([`norelly_domain::tasks::page::TaskNow`]) et le curseur. Mêmes règles
/// que le domaine :
/// - `ds` : clé de tri de l'échéance ([`TaskNow::due_sort`]) ;
/// - `ka`, `kb` : clé de tri de l'ordre ([`TaskOrder::key`]) ;
/// - aujourd'hui et en retard : [`TaskNow::is_today`],
///   [`TaskNow::is_overdue`] (une comparaison à NULL n'est jamais vraie).
///
/// [`TaskNow::due_sort`]: norelly_domain::tasks::page::TaskNow::due_sort
/// [`TaskNow::is_today`]: norelly_domain::tasks::page::TaskNow::is_today
/// [`TaskNow::is_overdue`]: norelly_domain::tasks::page::TaskNow::is_overdue
const TASK_PAGE_FROM: &str = "FROM ( \
      SELECT *, \
        CASE :order WHEN 1 THEN ds WHEN 2 THEN priority_rank ELSE 0 END AS ka, \
        CASE :order WHEN 2 THEN ds ELSE 0 END AS kb \
      FROM ( \
        SELECT *, coalesce(due_at, due_local - :offset, :no_due) AS ds \
        FROM tasks WHERE list_id = :list \
      ) WHERE CASE :filter \
        WHEN 0 THEN done = 0 \
        WHEN 1 THEN done = 0 AND ( \
          (due_local >= :today_wall AND due_local < :tomorrow_wall) \
          OR (due_at >= :today_at AND due_at < :tomorrow_at)) \
        WHEN 2 THEN done = 0 AND (due_local < :wall OR due_at < :now) \
        WHEN 3 THEN done = 1 \
        ELSE 1 END \
    ) WHERE (ka, kb, id) > (:after_a, :after_b, :after_id) \
    ORDER BY ka, kb, id LIMIT :limit";

impl<Z: TimeZones> TaskQuery for SqliteTaskStore<Z> {
    async fn task_links(&self, list: TaskListId) -> Result<Vec<TaskLink>, StoreError> {
        self.db
            .read(move |c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT id, \
                         CASE WHEN octet_length(uid) <= ?2 \
                         AND coalesce(octet_length(parent_uid), 0) <= ?2 THEN uid END, \
                         CASE WHEN octet_length(parent_uid) <= ?2 THEN parent_uid END, \
                         done, priority_rank, due_local, due_at \
                         FROM tasks WHERE list_id = ?1 ORDER BY id",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map(params![list.get(), max_uid_bytes()], read_link)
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
                // sql-const : colonnes constantes, valeurs liées.
                let sql = format!(
                    "SELECT {TASK_COLUMNS} FROM tasks \
                     WHERE id IN (SELECT value FROM json_each(:ids)) ORDER BY id"
                );
                let mut stmt = c.prepare_cached(&sql).map_err(store_error)?;
                let rows = stmt
                    .query_map(
                        with_bounds(
                            named_params! {
                                ":ids": ids,
                            },
                            &task_bounds(),
                        )
                        .as_slice(),
                        read_task,
                    )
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
                         (SELECT count(*) FROM tasks t WHERE t.list_id = l.id AND t.done = 1), \
                         EXISTS (SELECT 1 FROM caldav_task_lists r \
                         WHERE r.list_id = l.id AND r.writable = 0) \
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
        view: &TaskView,
        after: Option<TaskCursor>,
        size: TaskPageSize,
    ) -> Result<TaskPage, StoreError> {
        let view = *view;
        // Sans curseur : avant toute clé (les identifiants sont positifs).
        let (after_key, after_id) = after.map_or(
            (
                TaskSortKey {
                    first: i64::MIN,
                    second: i64::MIN,
                },
                0,
            ),
            |cursor| (cursor.key(), cursor.last().get()),
        );
        let limit = i64::try_from(size.get()).unwrap_or(i64::MAX) + 1;
        let rows = self
            .db
            .read(move |c| {
                let now = view.now;
                let (today_wall, tomorrow_wall) = now.today_wall();
                let (today_at, tomorrow_at) = now.today();
                // sql-const : colonnes et requête constantes, valeurs liées.
                let sql = format!("SELECT {TASK_COLUMNS}, ka, kb {TASK_PAGE_FROM}");
                let mut stmt = c.prepare_cached(&sql).map_err(store_error)?;
                let rows = stmt
                    .query_map(
                        with_bounds(
                            named_params! {
                                ":list": list.get(),
                                ":filter": filter_code(view.filter),
                                ":order": order_code(view.order),
                                ":offset": now.offset(),
                                ":no_due": NO_DUE_SORT,
                                ":today_wall": today_wall,
                                ":tomorrow_wall": tomorrow_wall,
                                ":today_at": today_at.unix_seconds(),
                                ":tomorrow_at": tomorrow_at.unix_seconds(),
                                ":wall": now.wall(),
                                ":now": now.now().unix_seconds(),
                                ":after_a": after_key.first,
                                ":after_b": after_key.second,
                                ":after_id": after_id,
                                ":limit": limit,
                            },
                            &task_bounds(),
                        )
                        .as_slice(),
                        |r| {
                            let key = TaskSortKey {
                                first: r.get(7)?,
                                second: r.get(8)?,
                            };
                            read_task(r).map(|(id, task)| (key, id, task))
                        },
                    )
                    .map_err(store_error)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(store_error)
            })
            .await?;
        // Le curseur suit les lignes lues, lisibles ou non : une tâche
        // illisible ne coupe pas la pagination.
        let more = rows.len() > size.get();
        let page: Vec<(TaskSortKey, i64, Option<StoredTask>)> =
            rows.into_iter().take(size.get()).collect();
        let next = if more {
            page.last()
                .and_then(|(key, id, _)| TaskId::new(*id).map(|id| TaskCursor::after(*key, id)))
        } else {
            None
        };
        Ok(TaskPage {
            tasks: page.into_iter().filter_map(|(_, _, task)| task).collect(),
            next,
        })
    }

    async fn tasks_due(
        &self,
        days: DueDays,
        scope: DueScope,
        after: Option<DueCursor>,
    ) -> Result<DueTasks, StoreError> {
        // Une ligne de plus que la borne : de quoi savoir s'il y en avait
        // davantage.
        let limit = i64::try_from(MAX_AGENDA_TASKS)
            .unwrap_or(i64::MAX)
            .saturating_add(1);
        self.db
            .read(move |c| {
                // sql-const : colonnes et requête constantes, valeurs liées.
                let sql = format!("SELECT {TASK_COLUMNS}, due_day {TASKS_DUE_FROM}");
                let mut stmt = c.prepare_cached(&sql).map_err(store_error)?;
                let rows = stmt
                    .query_map(
                        with_bounds(
                            named_params! {
                                ":first": days.first().days_since_epoch(),
                                ":last": days.last().days_since_epoch(),
                                ":after_day": after.map(|cursor| cursor.day().days_since_epoch()),
                                ":after_id": after.map(|cursor| cursor.last().get()),
                                ":limit": limit,
                                ":ringing": scope == DueScope::Ringing,
                                ":cancelled": record::CANCELLED,
                            },
                            &task_bounds(),
                        )
                        .as_slice(),
                        |r| {
                            let day = tolerant(r.get::<_, i64>(7))?;
                            read_task(r).map(|(id, task)| (day, id, task))
                        },
                    )
                    .map_err(store_error)?;
                // La borne compte les lignes lues, lisibles ou non, et le
                // curseur les suit : une tâche illisible ne coupe pas la
                // lecture des suivantes.
                let mut found = Vec::new();
                let mut read = 0_usize;
                let mut last = None;
                for row in rows {
                    let (day, id, task) = row.map_err(store_error)?;
                    read += 1;
                    if read > MAX_AGENDA_TASKS {
                        return Ok(DueTasks {
                            tasks: found,
                            next: last,
                        });
                    }
                    last = day
                        .and_then(Date::from_days_since_epoch)
                        .zip(TaskId::new(id))
                        .map(|(day, id)| DueCursor::after(day, id))
                        .or(last);
                    found.extend(task);
                }
                Ok(DueTasks {
                    tasks: found,
                    next: None,
                })
            })
            .await
    }

    async fn task(&self, id: TaskId) -> Result<Option<StoredTask>, StoreError> {
        self.db
            .read(move |c| {
                c.query_row(
                    // sql-const : colonnes constantes, valeurs liées.
                    &format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = :id"),
                    with_bounds(named_params! {":id": id.get()}, &task_bounds()).as_slice(),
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
                    .prepare_cached(
                        "SELECT id, CASE WHEN octet_length(uid) <= ?1 THEN uid END \
                         FROM tasks ORDER BY id",
                    )
                    .map_err(store_error)?;
                let ids = stmt
                    .query_map([max_uid_bytes()], |r| {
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
                            // sql-const : colonnes constantes, valeurs liées.
                            &format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = :id"),
                            with_bounds(named_params! {":id": id}, &task_bounds()).as_slice(),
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
