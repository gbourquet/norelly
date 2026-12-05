use norelly_test_support::calendar_contracts::FakeTimeZones;
use norelly_test_support::tasks_contracts::{
    sample_tasks, subtask_store_contract, task_import_contract, task_store_contract, view,
};

use super::*;

async fn database() -> Result<Database, StoreError> {
    Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
        .map_err(|e| StoreError(e.to_string()))
}

#[tokio::test]
async fn sqlite_task_store_passes_contract() -> Result<(), TaskStoreError> {
    let db = database().await?;
    task_store_contract(&SqliteTaskStore::new(db.clone(), FakeTimeZones)).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn sqlite_task_store_passes_import_contract() -> Result<(), TaskStoreError> {
    let db = database().await?;
    task_import_contract(&SqliteTaskStore::new(db.clone(), FakeTimeZones)).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn sqlite_task_store_passes_due_tasks_contract() -> Result<(), TaskStoreError> {
    let db = database().await?;
    norelly_test_support::tasks_contracts::due_tasks_contract(&SqliteTaskStore::new(
        db.clone(),
        FakeTimeZones,
    ))
    .await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn sqlite_task_store_passes_subtask_contract() -> Result<(), TaskStoreError> {
    let db = database().await?;
    subtask_store_contract(&SqliteTaskStore::new(db.clone(), FakeTimeZones)).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

/// Une ligne illisible (base modifiée à la main) est écartée sans couper
/// la pagination ni le reste de la liste.
#[tokio::test]
async fn corrupted_task_is_skipped_without_ending_the_pages() -> Result<(), TaskStoreError> {
    let db = database().await?;
    let store = SqliteTaskStore::new(db.clone(), FakeTimeZones);
    let list = store
        .create_task_list(
            &TaskList {
                name: TaskListName::new("Liste").unwrap_or_else(|e| panic!("{e}")),
            },
            true,
        )
        .await?;
    let mut ids = Vec::new();
    for (i, task) in sample_tasks().into_iter().enumerate() {
        let mut input = task.into_input();
        input.uid = format!("{i}@t");
        input.status = None;
        input.completed = None;
        let task = Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"));
        ids.push(store.create_task(list.id, &task).await?.id);
    }
    let third = store
        .create_task(list.id, &sample_tasks().remove(0).reopened())
        .await?;
    ids.push(third.id);
    let broken = ids[1];
    db.run(move |c| {
        c.execute("UPDATE tasks SET data = '{' WHERE id = ?1", [broken.get()])
            .map_err(store_error)
    })
    .await?;

    assert_eq!(store.task(broken).await?, None);
    let first = store
        .tasks(
            list.id,
            &view(TaskFilter::Open, TaskOrder::Added),
            None,
            TaskPageSize::new(1),
        )
        .await?;
    let second = store
        .tasks(
            list.id,
            &view(TaskFilter::Open, TaskOrder::Added),
            first.next,
            TaskPageSize::new(1),
        )
        .await?;
    assert_eq!(second.tasks, vec![], "ligne illisible écartée");
    assert!(second.next.is_some(), "la pagination continue");
    let third_page = store
        .tasks(
            list.id,
            &view(TaskFilter::Open, TaskOrder::Added),
            second.next,
            TaskPageSize::new(1),
        )
        .await?;
    assert_eq!(
        third_page.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![third.id]
    );
    // La ligne illisible se supprime normalement.
    assert!(store.delete_task(broken).await?);
    Ok(())
}

/// Une colonne de texte au-delà de sa borne (propriétés inconnues, `UID`,
/// `UID` de la parente) n'est pas chargée : la ligne est marquée trop
/// grosse et écartée comme une ligne abîmée, les autres restent lues.
#[tokio::test]
async fn oversized_text_columns_are_not_loaded() -> Result<(), TaskStoreError> {
    use norelly_domain::calendar::event::{MAX_EVENT_UID_CHARS, MAX_OPAQUE_PROPERTIES_BYTES};

    let db = database().await?;
    let store = SqliteTaskStore::new(db.clone(), FakeTimeZones);
    let list = store
        .create_task_list(
            &TaskList {
                name: TaskListName::new("Liste").unwrap_or_else(|e| panic!("{e}")),
            },
            true,
        )
        .await?;
    let mut ids = Vec::new();
    for i in 0..4 {
        let mut input = sample_tasks().remove(0).into_input();
        input.uid = format!("{i}@t");
        input.parent = None;
        let task = Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"));
        ids.push(store.create_task(list.id, &task).await?.id);
    }
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let (extra, uid, parent) = (raw[0], raw[1], raw[2]);
    let big_extra = i64::try_from(MAX_OPAQUE_PROPERTIES_BYTES + 1).unwrap_or(i64::MAX);
    let big_uid = i64::try_from(4 * MAX_EVENT_UID_CHARS + 1).unwrap_or(i64::MAX);
    db.run(move |c| {
        let pad = "UPDATE tasks SET {col} = printf('%.*c', ?2, 'x') WHERE id = ?1";
        for (col, id, len) in [
            ("extra", extra, big_extra),
            ("uid", uid, big_uid),
            ("parent_uid", parent, big_uid),
        ] {
            c.execute(&pad.replace("{col}", col), params![id, len])
                .map_err(store_error)?;
        }
        Ok(())
    })
    .await?;

    // La requête ne rend ni le contenu des colonnes trop grosses ni la
    // ligne pour lisible.
    let columns = db
        .read(move |c| {
            let sql = format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = :id");
            let mut found = Vec::new();
            for id in [extra, uid, parent] {
                found.push(
                    c.query_row(
                        &sql,
                        with_bounds(named_params! {":id": id}, &task_bounds()).as_slice(),
                        |r| {
                            Ok((
                                r.get::<_, Option<String>>(2)?.map(|s| s.len()),
                                r.get::<_, Option<String>>(4)?.map(|s| s.len()),
                                r.get::<_, bool>(5)?,
                                r.get::<_, Option<String>>(6)?.map(|s| s.len()),
                            ))
                        },
                    )
                    .map_err(store_error)?,
                );
            }
            Ok(found)
        })
        .await?;
    for (uid_len, extra_len, too_large, parent_len) in columns {
        assert!(too_large, "ligne marquée trop grosse");
        for len in [uid_len, extra_len, parent_len].into_iter().flatten() {
            assert!(
                len <= 4 * MAX_EVENT_UID_CHARS,
                "colonne trop grosse chargée"
            );
        }
    }

    for id in &ids[..3] {
        assert_eq!(store.task(*id).await?, None);
    }
    assert_eq!(
        store
            .tasks_by_id(&ids)
            .await?
            .iter()
            .map(|stored| stored.id)
            .collect::<Vec<_>>(),
        vec![ids[3]],
        "les autres lignes restent lues"
    );
    // Liens vers la parente : `UID` et parente bornés aussi.
    assert_eq!(
        store
            .task_links(list.id)
            .await?
            .iter()
            .map(|link| link.id)
            .collect::<Vec<_>>(),
        vec![ids[0], ids[3]]
    );
    Ok(())
}

/// Tâches d'une liste pour la synchronisation : colonnes bornées comme
/// partout ; une ligne illisible (JSON abîmé, colonne trop grosse) est
/// rendue à part, par son `UID` s'il se lit, jamais omise en silence.
#[tokio::test]
async fn unreadable_tasks_are_reported_apart_to_the_sync() -> Result<(), TaskStoreError> {
    use norelly_domain::calendar::event::{MAX_EVENT_UID_CHARS, MAX_OPAQUE_PROPERTIES_BYTES};
    use norelly_domain::ports::TaskSyncStore;

    let db = database().await?;
    let store = SqliteTaskStore::new(db.clone(), FakeTimeZones);
    let list = store
        .create_task_list(
            &TaskList {
                name: TaskListName::new("Liste").unwrap_or_else(|e| panic!("{e}")),
            },
            true,
        )
        .await?;
    let mut ids = Vec::new();
    for i in 0..5 {
        let mut input = sample_tasks().remove(0).into_input();
        input.uid = format!("{i}@t");
        input.parent = None;
        let task = Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"));
        ids.push(store.create_task(list.id, &task).await?.id.get());
    }
    let big_extra = i64::try_from(MAX_OPAQUE_PROPERTIES_BYTES + 1).unwrap_or(i64::MAX);
    let big_uid = i64::try_from(4 * MAX_EVENT_UID_CHARS + 1).unwrap_or(i64::MAX);
    let (json, extra, parent, uid) = (ids[0], ids[1], ids[2], ids[3]);
    db.run(move |c| {
        c.execute("UPDATE tasks SET data = '{' WHERE id = ?1", [json])
            .map_err(store_error)?;
        let pad = "UPDATE tasks SET {col} = printf('%.*c', ?2, 'x') WHERE id = ?1";
        for (col, id, len) in [
            ("extra", extra, big_extra),
            ("parent_uid", parent, big_uid),
            ("uid", uid, big_uid),
        ] {
            c.execute(&pad.replace("{col}", col), params![id, len])
                .map_err(store_error)?;
        }
        Ok(())
    })
    .await?;

    let local = store.local_tasks(list.id).await?;
    assert_eq!(
        local
            .objects
            .iter()
            .map(|l| l.object.uid())
            .collect::<Vec<_>>(),
        ["4@t"]
    );
    assert_eq!(local.unreadable, ["0@t", "1@t", "2@t"]);
    assert!(local.unnamed, "UID trop gros : ligne sans nom");
    Ok(())
}

/// Suivi des listes de tâches reliées à un agenda en ligne : deux comptes
/// reliés (sans agenda), la liste par défaut créée d'office.
#[tokio::test]
async fn sqlite_task_sync_store_passes_contract()
-> Result<(), norelly_domain::ports::CalendarSyncStoreError> {
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{AccountRepository, CalendarStore, CalendarSyncStore};

    let db = database().await?;
    let repo = crate::SqliteAccountRepository::new(db.clone());
    let calendars = crate::calendar::SqliteCalendarStore::new(db.clone());
    let mut ids = Vec::new();
    for address in ["alice@example.com", "bob@example.com"] {
        let account = repo
            .insert(&norelly_test_support::contracts::sample_account(
                address, false,
            ))
            .await
            .map_err(|e| StoreError(e.to_string()))?;
        calendars
            .create_calendar(
                &Calendar {
                    name: CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}")),
                    color: LabelColor::new(1, 2, 3),
                    visible: true,
                    owner: CalendarOwner::Account(account.id()),
                },
                true,
            )
            .await
            .map_err(|e| StoreError(e.to_string()))?;
        calendars
            .link(
                account.id(),
                &norelly_test_support::calendar_sync_contracts::sample_settings(address),
                &[],
            )
            .await?;
        ids.push(account.id());
    }
    let store = SqliteTaskStore::new(db.clone(), FakeTimeZones);
    store
        .create_task_list(
            &TaskList {
                name: TaskListName::new("Mes tâches").unwrap_or_else(|e| panic!("{e}")),
            },
            true,
        )
        .await
        .map_err(|e| StoreError(e.to_string()))?;
    norelly_test_support::task_sync_contracts::task_sync_store_contract(&store, ids[0], ids[1])
        .await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}
