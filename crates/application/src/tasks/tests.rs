#![allow(clippy::unwrap_used)]

use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::time::Date;
use norelly_domain::tasks::task::TaskStatus;
use norelly_test_support::calendar_contracts::FakeTimeZones;
use norelly_test_support::tasks_contracts::InMemoryTaskStore;

use super::*;

fn name(raw: &str) -> TaskListName {
    TaskListName::new(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn now() -> Instant {
    Instant::saturating_from_unix_seconds(1_750_000_000)
}

async fn with_default(store: &InMemoryTaskStore) -> StoredTaskList {
    EnsureDefaultTaskList { store }
        .execute(&name("Mes tâches"))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("liste créée"))
}

#[tokio::test]
async fn la_liste_par_defaut_est_creee_une_fois() {
    let store = InMemoryTaskStore::default();
    let created = with_default(&store).await;
    assert!(created.default);
    assert_eq!(created.list.name.as_str(), "Mes tâches");
    assert_eq!(
        EnsureDefaultTaskList { store: &store }
            .execute(&name("Mes tâches"))
            .await,
        Ok(None)
    );
    assert_eq!(store.task_lists().await.map(|l| l.len()), Ok(1));
}

#[tokio::test]
async fn creer_renommer_supprimer_une_liste() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let lists = ManageTaskLists { store: &store };
    let shopping = lists.create(name("Courses")).await.unwrap();
    assert!(!shopping.default);
    assert_eq!(
        lists.create(name("courses")).await,
        Err(TaskFailure::List(TaskListError::NameTaken))
    );
    assert_eq!(
        lists.rename(shopping.id, name("MES TÂCHES")).await,
        Err(TaskFailure::List(TaskListError::NameTaken))
    );
    lists
        .rename(shopping.id, name("Courses du samedi"))
        .await
        .unwrap();
    // La liste par défaut se renomme, mais ne se supprime pas.
    lists.rename(mine.id, name("À faire")).await.unwrap();
    assert_eq!(
        lists.delete(mine.id).await,
        Err(TaskFailure::Store(TaskStoreError::DefaultList))
    );
    let unknown = TaskListId::new(99).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        lists.rename(unknown, name("X")).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownList))
    );
    assert_eq!(
        lists.delete(unknown).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownList))
    );

    EditTasks {
        store: &store,
        zones: &FakeTimeZones,
    }
    .create(shopping.id, "u1", TaskDraft::new("Pain"))
    .await
    .unwrap();
    assert_eq!(lists.delete(shopping.id).await, Ok(1));
    let names: Vec<String> = ReadTasks { query: &store }
        .lists()
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.stored.list.name.as_str().to_owned())
        .collect();
    assert_eq!(names, vec!["À faire".to_owned()]);
}

#[tokio::test]
async fn ajouter_modifier_cocher_decocher_supprimer() {
    let store = InMemoryTaskStore::default();
    let mine = with_default(&store).await;
    let edit = EditTasks {
        store: &store,
        zones: &FakeTimeZones,
    };
    let read = ReadTasks { query: &store };

    assert_eq!(
        edit.create(mine.id, "u0", TaskDraft::new("  ")).await,
        Err(TaskFailure::Task(TaskError::NoTitle))
    );
    let added = edit
        .create(mine.id, "u1", TaskDraft::new(" Acheter du pain "))
        .await
        .unwrap();
    assert_eq!(added.task.input().title, "Acheter du pain");
    assert_eq!(added.task.input().status, Some(TaskStatus::NeedsAction));

    let mut draft = TaskDraft::new("Acheter du pain complet");
    draft.notes = "Boulangerie du coin".to_owned();
    draft.due = Some(EventTime::Date(
        Date::new(2025, 6, 10).unwrap_or_else(|e| panic!("{e}")),
    ));
    let updated = edit.update(added.id, draft.clone()).await.unwrap();
    assert_eq!(updated.task.input().notes, "Boulangerie du coin");
    assert_eq!(read.task(added.id).await.unwrap(), updated);

    let done = edit.set_done(added.id, true, now()).await.unwrap();
    assert!(done.task.is_done());
    assert_eq!(done.task.input().completed, Some(now()));
    let page = |filter| read.page(mine.id, filter, None, TaskPageSize::new(10));
    assert_eq!(page(TaskFilter::Open).await.unwrap().tasks, vec![]);
    assert_eq!(
        page(TaskFilter::Done).await.unwrap().tasks,
        vec![done.clone()]
    );
    // Modifier une tâche faite la laisse faite.
    assert!(edit.update(added.id, draft).await.unwrap().task.is_done());

    let reopened = edit.set_done(added.id, false, now()).await.unwrap();
    assert!(!reopened.task.is_done());
    assert_eq!(page(TaskFilter::Open).await.unwrap().tasks, vec![reopened]);

    assert_eq!(edit.delete(added.id).await, Ok(true));
    assert_eq!(edit.delete(added.id).await, Ok(false));
    assert_eq!(
        edit.set_done(added.id, true, now()).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
    assert_eq!(
        edit.update(added.id, TaskDraft::new("x")).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
    assert_eq!(
        read.task(added.id).await,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask))
    );
}
