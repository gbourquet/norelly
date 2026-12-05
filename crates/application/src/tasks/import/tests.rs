#![allow(clippy::unwrap_used)]

use norelly_domain::calendar::event::OpaqueProperties;
use norelly_domain::tasks::list::{TaskList, TaskListName};
use norelly_domain::tasks::task::TaskInput;
use norelly_test_support::calendar_contracts::FakeTimeZones;
use norelly_test_support::tasks_contracts::InMemoryTaskStore;

use super::*;

fn task(uid: &str, title: &str, sequence: u32) -> Task {
    let mut input = TaskInput::new(uid);
    input.title = title.to_owned();
    input.extra = OpaqueProperties::new(format!(
        "DTSTAMP:20250601T100000Z\r\nSEQUENCE:{sequence}\r\n\
         BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\n"
    ))
    .unwrap();
    Task::new(input, &FakeTimeZones).unwrap()
}

fn decoded(tasks: Vec<Task>) -> DecodedTasks {
    DecodedTasks { tasks, skipped: 2 }
}

fn counts(added: usize, updated: usize, ignored: usize) -> CalendarImportCounts {
    CalendarImportCounts {
        added,
        updated,
        ignored,
    }
}

async fn list(store: &InMemoryTaskStore, name: &str, default: bool) -> TaskListId {
    let list = TaskList {
        name: TaskListName::new(name).unwrap(),
    };
    store.create_task_list(&list, default).await.unwrap().id
}

async fn titles(store: &InMemoryTaskStore, list: TaskListId) -> Vec<String> {
    use norelly_domain::tasks::page::{TaskFilter, TaskOrder, TaskPageSize};
    use norelly_test_support::tasks_contracts::view;
    store
        .tasks(
            list,
            &view(TaskFilter::Open, TaskOrder::Added),
            None,
            TaskPageSize::new(50),
        )
        .await
        .unwrap()
        .tasks
        .into_iter()
        .map(|stored| stored.task.input().title.clone())
        .collect()
}

#[tokio::test]
async fn apercu_pour_chaque_liste_la_liste_par_defaut_d_abord() {
    let store = InMemoryTaskStore::default();
    let work = list(&store, "Travail", false).await;
    let mine = list(&store, "Mes tâches", true).await;
    store.create_task(work, &task("a", "A", 0)).await.unwrap();

    let file = decoded(vec![task("a", "A modifiée", 1), task("b", "B", 0)]);
    let preview = PreviewTaskImport { query: &store }
        .execute(CalendarImportOrigin::File, &file)
        .await
        .unwrap();
    assert_eq!(preview.tasks, 2);
    assert_eq!(preview.invalid, 2);
    assert_eq!(
        preview.lists,
        vec![
            TaskImportTarget {
                list: mine,
                name: TaskListName::new("Mes tâches").unwrap(),
                default: true,
                counts: counts(2, 0, 0),
            },
            TaskImportTarget {
                list: work,
                name: TaskListName::new("Travail").unwrap(),
                default: false,
                counts: counts(1, 1, 0),
            },
        ]
    );

    // D'une pièce jointe, une tâche connue n'est pas remplacée.
    let preview = PreviewTaskImport { query: &store }
        .execute(CalendarImportOrigin::MailAttachment, &file)
        .await
        .unwrap();
    assert_eq!(preview.lists[1].counts, counts(1, 0, 1));
}

/// Sous-tâche `uid` de la tâche `parent`.
fn subtask(uid: &str, title: &str, parent: &str) -> Task {
    let mut input = task(uid, title, 0).into_input();
    input.parent = Some(parent.to_owned());
    Task::new(input, &FakeTimeZones).unwrap()
}

/// D'une pièce jointe, une tâche dont l'`UID` est la parente attendue
/// d'une sous-tâche de la liste n'y est pas ajoutée (aperçu et import,
/// liste par liste) : elle prendrait cette tâche sous elle ; sa fille du
/// fichier va au premier niveau. Un fichier choisi l'ajoute.
#[tokio::test]
async fn piece_jointe_ne_prend_pas_une_sous_tache_de_la_liste() {
    let store = InMemoryTaskStore::default();
    let _mine = list(&store, "Mes tâches", true).await;
    let work = list(&store, "Travail", false).await;
    store
        .create_task(work, &subtask("o", "Orpheline", "mère"))
        .await
        .unwrap();

    let file = decoded(vec![
        task("mère", "Mère", 0),
        subtask("fille", "Fille", "mère"),
    ]);
    let preview = PreviewTaskImport { query: &store }
        .execute(CalendarImportOrigin::MailAttachment, &file)
        .await
        .unwrap();
    assert_eq!(preview.lists[0].counts, counts(2, 0, 0));
    assert_eq!(preview.lists[1].counts, counts(1, 0, 1));

    let imported = ApplyTaskImport { store: &store }
        .execute(CalendarImportOrigin::MailAttachment, &file, work)
        .await
        .unwrap();
    assert_eq!(imported, counts(1, 0, 1));
    assert_eq!(titles(&store, work).await, ["Orpheline", "Fille"]);
    let fille = store.tasks_with_uids(&["fille".into()]).await.unwrap();
    assert_eq!(fille[0].task.parent(), None);
}

#[tokio::test]
async fn fichier_choisi_peut_completer_une_sous_tache_de_la_liste() {
    let store = InMemoryTaskStore::default();
    let mine = list(&store, "Mes tâches", true).await;
    store
        .create_task(mine, &subtask("o", "Orpheline", "mère"))
        .await
        .unwrap();
    let file = decoded(vec![task("mère", "Mère", 0)]);
    let imported = ApplyTaskImport { store: &store }
        .execute(CalendarImportOrigin::File, &file, mine)
        .await
        .unwrap();
    assert_eq!(imported, counts(1, 0, 0));
}

#[tokio::test]
async fn import_dans_une_liste() {
    let store = InMemoryTaskStore::default();
    let mine = list(&store, "Mes tâches", true).await;
    let work = list(&store, "Travail", false).await;
    store.create_task(mine, &task("a", "A", 0)).await.unwrap();
    store
        .create_task(work, &task("b", "B ailleurs", 0))
        .await
        .unwrap();

    let file = decoded(vec![
        task("a", "A modifiée", 1),
        task("b", "B", 0),
        task("a", "A répétée", 3),
    ]);
    let imported = ApplyTaskImport { store: &store }
        .execute(CalendarImportOrigin::File, &file, mine)
        .await
        .unwrap();
    assert_eq!(imported, counts(1, 1, 1));
    assert_eq!(titles(&store, mine).await, ["A modifiée", "B"]);
    assert_eq!(
        titles(&store, work).await,
        ["B ailleurs"],
        "autre liste intouchée"
    );

    // Réimporté : rien à écrire.
    let again = ApplyTaskImport { store: &store }
        .execute(CalendarImportOrigin::File, &file, mine)
        .await
        .unwrap();
    assert_eq!(again, counts(0, 0, 3));
}

#[tokio::test]
async fn import_dans_une_liste_inconnue_refuse() {
    let store = InMemoryTaskStore::default();
    let unknown = TaskListId::new(42).unwrap();
    assert_eq!(
        ApplyTaskImport { store: &store }
            .execute(
                CalendarImportOrigin::File,
                &decoded(vec![task("a", "A", 0)]),
                unknown
            )
            .await,
        Err(TaskFailure::Store(TaskStoreError::UnknownList))
    );
}
