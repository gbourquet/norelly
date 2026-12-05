//! Listes de tâches d'un agenda en ligne (ADR-019, complément du
//! 2026-12-04) : `TaskSyncStore`.
//!
//! Tables de la migration 44 : `caldav_task_lists` (listes reliées),
//! `caldav_task_resources` (ressources connues du serveur). La révision et
//! la date de modification d'une tâche sont posées par déclencheur à
//! chaque écriture, quel que soit le chemin ; la suppression d'une tâche
//! reliée date sa ressource (déclencheur). Les reprises du serveur
//! écrivent la tâche et sa ressource dans une même transaction, à
//! condition que la tâche n'ait pas changé ici depuis la lecture.

use norelly_domain::account::AccountId;
use norelly_domain::calendar::remote::tasks::{PlannedTaskListLink, RemoteTaskListLink};
use norelly_domain::calendar::remote::{
    CTag, CollectionState, DavUrl, ETag, Href, LocalObject, LocalObjects, RemoteResource,
    ResourceLink, ResourceState, SyncToken,
};
use norelly_domain::ports::{CalendarSyncStoreError, StoreError, TaskSyncStore, TimeZones};
use norelly_domain::tasks::list::TaskListId;
use norelly_domain::tasks::task::Task;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, named_params, params};

use super::{
    SortColumns, SqliteTaskStore, TASK_COLUMNS, read_task, record, skip_corrupted, task_bounds,
    with_bounds,
};
use crate::contact_lists::tolerant;
use crate::store_error;

fn is_linked(c: &Connection, list: TaskListId) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT 1 FROM caldav_task_lists WHERE list_id = ?1",
        [list.get()],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
    .map_err(store_error)
}

/// Tâche d'une liste pour la synchronisation (colonnes de
/// [`TASK_COLUMNS`], puis révision et date de modification) ; une ligne
/// illisible rend son `UID` s'il se lit (`Err(None)` sinon) : elle n'est
/// pas supprimée ici, la synchronisation ne doit pas la supprimer ailleurs.
fn read_local_task(r: &Row<'_>) -> rusqlite::Result<Result<LocalObject<Task>, Option<String>>> {
    let (_, stored) = read_task(r)?;
    let Some(stored) = stored else {
        return Ok(Err(tolerant(r.get::<_, String>(2))?));
    };
    Ok(Ok(LocalObject {
        object: stored.task,
        revision: tolerant(r.get::<_, i64>(7))?.unwrap_or(0),
        modified_at: tolerant(r.get::<_, i64>(8))?.unwrap_or(0),
    }))
}

/// Identifiant et révision de la tâche `uid` de `list`, si elle existe.
fn revision(c: &Connection, list: TaskListId, uid: &str) -> Result<Option<(i64, i64)>, StoreError> {
    c.query_row(
        "SELECT id, revision FROM tasks WHERE list_id = ?1 AND uid = ?2",
        params![list.get(), uid],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(store_error)
}

/// Relie la ressource `link` (tâche `task` ou aucune) : une ressource
/// reliée remplace celle qui l'était à la même tâche.
fn upsert_resource(
    tx: &Transaction<'_>,
    list: TaskListId,
    link: &ResourceLink,
    task: Option<i64>,
) -> Result<(), StoreError> {
    if let Some(task) = task {
        tx.execute(
            "DELETE FROM caldav_task_resources \
             WHERE list_id = ?1 AND task_id = ?2 AND href <> ?3",
            params![list.get(), task, link.href.as_str()],
        )
        .map_err(store_error)?;
    }
    let deleted_at = match link.state {
        ResourceState::Deleted { at } => Some(at),
        ResourceState::Linked | ResourceState::Ignored => None,
    };
    tx.execute(
        "INSERT INTO caldav_task_resources \
         (list_id, href, etag, uid, task_id, deleted_at, synced_revision) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT (list_id, href) DO UPDATE SET etag = excluded.etag, \
         uid = excluded.uid, task_id = excluded.task_id, \
         deleted_at = excluded.deleted_at, synced_revision = excluded.synced_revision",
        params![
            list.get(),
            link.href.as_str(),
            link.etag.as_str(),
            link.uid,
            task,
            deleted_at,
            link.synced_revision
        ],
    )
    .map_err(store_error)?;
    Ok(())
}

/// Liste reliée d'une ligne (`list_id`, `url`, `writable`,
/// `supports_sync`, `sync_token`, `ctag`), revalidée ; `None` (et
/// signalée) si elle est illisible.
fn read_link(r: &Row<'_>) -> rusqlite::Result<Option<RemoteTaskListLink>> {
    let id: i64 = r.get(0)?;
    let fields = (
        tolerant(r.get::<_, String>(1))?,
        tolerant(r.get::<_, bool>(2))?,
        tolerant(r.get::<_, bool>(3))?,
        tolerant(r.get::<_, Option<String>>(4))?,
        tolerant(r.get::<_, Option<String>>(5))?,
    );
    let link = match fields {
        (Some(url), Some(writable), Some(supports_sync), Some(token), Some(ctag)) => {
            TaskListId::new(id)
                .zip(DavUrl::parse(&url).ok())
                .map(|(list, url)| RemoteTaskListLink {
                    list,
                    url,
                    writable,
                    supports_sync,
                    state: CollectionState {
                        ctag: ctag.as_deref().and_then(CTag::parse),
                        sync_token: token.as_deref().and_then(SyncToken::parse),
                    },
                })
        }
        _ => None,
    };
    if link.is_none() {
        skip_corrupted("caldav_task_lists", id, &"liste reliée illisible");
    }
    Ok(link)
}

/// Ressource d'une ligne (`rowid`, `href`, `etag`, `uid`, `task_id`,
/// `deleted_at`, `synced_revision`) ; `None` (et signalée) si illisible.
fn read_resource(r: &Row<'_>) -> rusqlite::Result<Option<ResourceLink>> {
    let row: i64 = r.get(0)?;
    let fields = (
        tolerant(r.get::<_, String>(1))?,
        tolerant(r.get::<_, String>(2))?,
        tolerant(r.get::<_, Option<String>>(3))?,
        tolerant(r.get::<_, Option<i64>>(4))?,
        tolerant(r.get::<_, Option<i64>>(5))?,
        tolerant(r.get::<_, i64>(6))?,
    );
    let link = match fields {
        (Some(href), Some(etag), Some(uid), Some(task), Some(deleted), Some(synced)) => {
            Href::parse(&href)
                .ok()
                .zip(ETag::parse(&etag))
                .map(|(href, etag)| ResourceLink {
                    href,
                    etag,
                    uid,
                    state: match (task, deleted) {
                        (Some(_), _) => ResourceState::Linked,
                        (None, Some(at)) => ResourceState::Deleted { at },
                        (None, None) => ResourceState::Ignored,
                    },
                    synced_revision: synced,
                })
        }
        _ => None,
    };
    if link.is_none() {
        skip_corrupted("caldav_task_resources", row, &"ressource illisible");
    }
    Ok(link)
}

/// Écrit la tâche `task` dans la liste `list` : à la place de la ligne
/// `id`, ou comme nouvelle ligne. Rend son identifiant.
fn write_task(
    tx: &Transaction<'_>,
    list: TaskListId,
    task: &Task,
    data: &str,
    keys: SortColumns,
    id: Option<i64>,
) -> Result<i64, StoreError> {
    match id {
        Some(id) => {
            tx.execute(
                "UPDATE tasks SET uid = ?2, done = ?3, data = ?4, extra = ?5, parent_uid = ?6, \
                 priority_rank = ?7, due_local = ?8, due_at = ?9, due_day = ?10 WHERE id = ?1",
                params![
                    id,
                    task.uid(),
                    task.is_done(),
                    data,
                    task.input().extra.as_str(),
                    task.parent(),
                    keys.priority_rank,
                    keys.due_local,
                    keys.due_at,
                    super::due_day_of(task)
                ],
            )
            .map_err(store_error)?;
            Ok(id)
        }
        None => {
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
                    super::due_day_of(task)
                ],
            )
            .map_err(store_error)?;
            Ok(tx.last_insert_rowid())
        }
    }
}

impl<Z: TimeZones> TaskSyncStore for SqliteTaskStore<Z> {
    async fn link_task_lists(
        &self,
        account: AccountId,
        links: &[PlannedTaskListLink],
    ) -> Result<Vec<RemoteTaskListLink>, CalendarSyncStoreError> {
        let links = links.to_vec();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                let linked = tx
                    .query_row(
                        "SELECT 1 FROM caldav_accounts WHERE account_id = ?1",
                        [account.get()],
                        |_| Ok(()),
                    )
                    .optional()
                    .map_err(store_error)?;
                if linked.is_none() {
                    return Ok(Err(CalendarSyncStoreError::NotLinked));
                }
                let mut out = Vec::with_capacity(links.len());
                for planned in &links {
                    tx.execute(
                        "INSERT INTO task_lists (name, is_default) VALUES (?1, 0)",
                        [planned.list.name.as_str()],
                    )
                    .map_err(store_error)?;
                    let raw = tx.last_insert_rowid();
                    let list = TaskListId::new(raw)
                        .ok_or_else(|| StoreError(format!("identifiant de liste {raw}")))?;
                    let url = planned.remote.url.collection();
                    tx.execute(
                        "INSERT INTO caldav_task_lists \
                         (list_id, account_id, url, writable, supports_sync) \
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            list.get(),
                            account.get(),
                            url.to_string(),
                            planned.remote.writable,
                            planned.remote.supports_sync
                        ],
                    )
                    .map_err(store_error)?;
                    out.push(RemoteTaskListLink {
                        list,
                        url,
                        writable: planned.remote.writable,
                        supports_sync: planned.remote.supports_sync,
                        state: CollectionState::default(),
                    });
                }
                tx.commit().map_err(store_error)?;
                Ok(Ok(out))
            })
            .await?
    }

    async fn unlink_task_lists(&self, account: AccountId) -> Result<(), StoreError> {
        self.db
            .run(move |c| {
                // Ressources reliées supprimées avec leur liste (ON DELETE
                // CASCADE) ; les listes et leurs tâches restent.
                c.execute(
                    "DELETE FROM caldav_task_lists WHERE account_id = ?1",
                    [account.get()],
                )
                .map_err(store_error)?;
                Ok(())
            })
            .await
    }

    async fn remote_task_lists(
        &self,
        account: AccountId,
    ) -> Result<Vec<RemoteTaskListLink>, StoreError> {
        self.db
            .read(move |c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT list_id, url, writable, supports_sync, sync_token, ctag \
                         FROM caldav_task_lists WHERE account_id = ?1 ORDER BY list_id",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map([account.get()], read_link)
                    .map_err(store_error)?;
                let links: Vec<Option<RemoteTaskListLink>> =
                    rows.collect::<Result<_, _>>().map_err(store_error)?;
                Ok(links.into_iter().flatten().collect())
            })
            .await
    }

    async fn save_task_list_state(
        &self,
        list: TaskListId,
        collection: &CollectionState,
    ) -> Result<(), CalendarSyncStoreError> {
        let ctag = collection.ctag.as_ref().map(|t| t.as_str().to_owned());
        let token = collection
            .sync_token
            .as_ref()
            .map(|t| t.as_str().to_owned());
        let changed = self
            .db
            .run(move |c| {
                c.execute(
                    "UPDATE caldav_task_lists SET ctag = ?2, sync_token = ?3 WHERE list_id = ?1",
                    params![list.get(), ctag, token],
                )
                .map_err(store_error)
            })
            .await?;
        if changed == 0 {
            return Err(CalendarSyncStoreError::NotLinked);
        }
        Ok(())
    }

    async fn task_resources(&self, list: TaskListId) -> Result<Vec<ResourceLink>, StoreError> {
        self.db
            .read(move |c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT rowid, href, etag, uid, task_id, deleted_at, synced_revision \
                         FROM caldav_task_resources WHERE list_id = ?1 ORDER BY href",
                    )
                    .map_err(store_error)?;
                let rows = stmt
                    .query_map([list.get()], read_resource)
                    .map_err(store_error)?;
                let links: Vec<Option<ResourceLink>> =
                    rows.collect::<Result<_, _>>().map_err(store_error)?;
                Ok(links.into_iter().flatten().collect())
            })
            .await
    }

    async fn local_tasks(&self, list: TaskListId) -> Result<LocalObjects<Task>, StoreError> {
        self.db
            .read(move |c| {
                // sql-const : colonnes constantes, valeurs liées.
                let sql = format!(
                    "SELECT {TASK_COLUMNS}, revision, modified_at FROM tasks \
                     WHERE list_id = :list ORDER BY id"
                );
                let mut stmt = c.prepare_cached(&sql).map_err(store_error)?;
                let rows = stmt
                    .query_map(
                        with_bounds(named_params! {":list": list.get()}, &task_bounds()).as_slice(),
                        read_local_task,
                    )
                    .map_err(store_error)?;
                let mut local = LocalObjects::readable(Vec::new());
                for row in rows {
                    match row.map_err(store_error)? {
                        Ok(task) => local.objects.push(task),
                        Err(Some(uid)) => local.unreadable.push(uid),
                        Err(None) => local.unnamed = true,
                    }
                }
                Ok(local)
            })
            .await
    }

    async fn pull_task(
        &self,
        list: TaskListId,
        task: &Task,
        expected: Option<i64>,
        resource: &RemoteResource,
    ) -> Result<bool, CalendarSyncStoreError> {
        let data = record::encode(task)?;
        let keys = self.keys(task);
        let task = task.clone();
        let resource = resource.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !is_linked(&tx, list)? {
                    return Ok(Err(CalendarSyncStoreError::NotLinked));
                }
                let current = revision(&tx, list, task.uid())?;
                if current.map(|(_, r)| r) != expected {
                    return Ok(Ok(false));
                }
                let id = write_task(&tx, list, &task, &data, keys, current.map(|(id, _)| id))?;
                let synced = revision(&tx, list, task.uid())?.map_or(0, |(_, r)| r);
                upsert_resource(
                    &tx,
                    list,
                    &ResourceLink {
                        href: resource.href,
                        etag: resource.etag,
                        uid: Some(task.uid().to_owned()),
                        state: ResourceState::Linked,
                        synced_revision: synced,
                    },
                    Some(id),
                )?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(true))
            })
            .await?
    }

    async fn remove_pulled_task(
        &self,
        list: TaskListId,
        uid: &str,
        expected: i64,
        href: &Href,
    ) -> Result<bool, CalendarSyncStoreError> {
        let uid = uid.to_owned();
        let href = href.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !is_linked(&tx, list)? {
                    return Ok(Err(CalendarSyncStoreError::NotLinked));
                }
                let Some((id, current)) = revision(&tx, list, &uid)? else {
                    return Ok(Ok(false));
                };
                if current != expected {
                    return Ok(Ok(false));
                }
                // La ressource d'abord : la suppression de la tâche ne la
                // date pas (elle est supprimée sur le serveur).
                tx.execute(
                    "DELETE FROM caldav_task_resources WHERE list_id = ?1 AND href = ?2",
                    params![list.get(), href.as_str()],
                )
                .map_err(store_error)?;
                tx.execute("DELETE FROM tasks WHERE id = ?1", [id])
                    .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(true))
            })
            .await?
    }

    async fn save_task_resource(
        &self,
        list: TaskListId,
        link: &ResourceLink,
    ) -> Result<(), CalendarSyncStoreError> {
        let mut link = link.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                if !is_linked(&tx, list)? {
                    return Ok(Err(CalendarSyncStoreError::NotLinked));
                }
                let task = match (&link.state, &link.uid) {
                    (ResourceState::Linked, Some(uid)) => {
                        revision(&tx, list, uid)?.map(|(id, _)| id)
                    }
                    _ => None,
                };
                if link.state == ResourceState::Linked && task.is_none() {
                    // Tâche absente : la ressource n'est reliée à rien.
                    link.state = ResourceState::Ignored;
                }
                upsert_resource(&tx, list, &link, task)?;
                tx.commit().map_err(store_error)?;
                Ok(Ok(()))
            })
            .await?
    }

    async fn forget_task_resource(&self, list: TaskListId, href: &Href) -> Result<(), StoreError> {
        let href = href.clone();
        self.db
            .run(move |c| {
                c.execute(
                    "DELETE FROM caldav_task_resources WHERE list_id = ?1 AND href = ?2",
                    params![list.get(), href.as_str()],
                )
                .map_err(store_error)?;
                Ok(())
            })
            .await
    }
}
