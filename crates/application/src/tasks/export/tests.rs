#![allow(clippy::unwrap_used)]

use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::ports::{TaskStore, TaskStoreError};
use norelly_domain::tasks::list::{TaskList, TaskListName};
use norelly_test_support::calendar_contracts::FakeCalendarCodec;
use norelly_test_support::tasks_contracts::{InMemoryTaskStore, other_tasks, sample_tasks};

use super::*;

fn codec() -> FakeCalendarCodec {
    FakeCalendarCodec::new(
        Vec::new(),
        DecodedCalendar {
            method: None,
            objects: Vec::new(),
            skipped: 0,
            tasks: norelly_domain::calendar::codec::DecodedTasks::default(),
        },
    )
}

fn stamp() -> Instant {
    Instant::saturating_from_unix_seconds(1_750_000_000)
}

async fn list(store: &InMemoryTaskStore, name: &str) -> TaskListId {
    let list = TaskList {
        name: TaskListName::new(name).unwrap(),
    };
    store.create_task_list(&list, false).await.unwrap().id
}

#[tokio::test]
async fn toutes_les_taches_de_la_liste_faites_comprises_dans_l_ordre() -> Result<(), TaskStoreError>
{
    let store = InMemoryTaskStore::default();
    let work = list(&store, "Travail/2025").await;
    let other = list(&store, "Autre").await;
    // Faites et à faire mêlées, sur plus d'une page de lecture.
    let mut tasks: Vec<_> = sample_tasks().into_iter().chain(other_tasks()).collect();
    for i in 0..250 {
        let mut input = norelly_domain::tasks::task::TaskInput::new(format!("n{i}@t"));
        input.title = format!("Tâche {i}");
        tasks.push(
            norelly_domain::tasks::task::Task::new(
                input,
                &norelly_test_support::calendar_contracts::FakeTimeZones,
            )
            .unwrap(),
        );
    }
    for task in &tasks {
        store.create_task(work, task).await?;
    }
    store.create_task(other, &tasks[0]).await?;

    let codec = codec();
    let file = ExportTaskList {
        query: &store,
        codec: &codec,
    }
    .execute(work, stamp())
    .await
    .unwrap();
    assert_eq!(file.file_name, "Travail_2025.ics");
    assert_eq!(file.tasks, tasks.len());
    let decoded = codec.decode(&file.bytes).unwrap();
    assert_eq!(decoded.tasks.tasks, tasks);
    Ok(())
}

#[tokio::test]
async fn liste_vide_ou_inconnue_refusee() {
    let store = InMemoryTaskStore::default();
    let empty = list(&store, "Vide").await;
    let codec = codec();
    let export = ExportTaskList {
        query: &store,
        codec: &codec,
    };
    assert_eq!(
        export.execute(empty, stamp()).await,
        Err(TaskExportFailure::Refused(CalendarExportError::Empty))
    );
    assert_eq!(
        export.execute(TaskListId::new(99).unwrap(), stamp()).await,
        Err(TaskExportFailure::UnknownList)
    );
}

/// Le lien vers le mail d'origine ne sort jamais du poste.
#[tokio::test]
async fn lien_vers_le_mail_jamais_exporte() {
    use norelly_domain::account::AccountId;
    use norelly_domain::calendar::mail_link::MailLink;

    let store = InMemoryTaskStore::default();
    let work = list(&store, "Travail").await;
    let link = MailLink::new(AccountId::new(3).unwrap(), "abc@x").unwrap();
    let task = sample_tasks()[0].with_mail_link(Some(link));
    store.create_task(work, &task).await.unwrap();
    let codec = codec();
    let file = ExportTaskList {
        query: &store,
        codec: &codec,
    }
    .execute(work, stamp())
    .await
    .unwrap();
    let decoded = codec.decode(&file.bytes).unwrap();
    assert_eq!(decoded.tasks.tasks, vec![task.without_mail_link()]);
}
