use norelly_calendar::JiffTimeZones;
use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::time::{Date, DateTime, Time};
use norelly_domain::ports::{TaskQuery as _, TaskStore as _};
use norelly_domain::tasks::list::{TaskList, TaskListName};
use norelly_domain::tasks::page::StoredTask;
use norelly_domain::tasks::task::{Task, TaskInput};

use super::*;
use crate::ipc::ErrorCodeDto;
use crate::test_app::{TestApp, test_app};

fn june(day: u8) -> CivilDateDto {
    CivilDateDto {
        year: 2025,
        month: 6,
        day,
    }
}

fn date(day: u8) -> Date {
    Date::new(2025, 6, day).unwrap_or_else(|e| panic!("{e}"))
}

/// Tâche `title` de la liste par défaut (créée au besoin), d'échéance `due`.
pub(crate) async fn add_task(t: &TestApp, task: Task) -> StoredTask {
    let store = &t.state().reminders.reminders.tasks;
    let lists = store.task_lists().await.unwrap_or_else(|e| panic!("{e}"));
    let list = match lists.first() {
        Some(summary) => summary.stored.id,
        None => {
            let name = TaskListName::new("Mes tâches").unwrap_or_else(|e| panic!("{e}"));
            store
                .create_task_list(&TaskList { name }, true)
                .await
                .unwrap_or_else(|e| panic!("{e}"))
                .id
        }
    };
    store
        .create_task(list, &task)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
}

fn task(uid: &str, due: Option<EventTime>) -> Task {
    let mut input = TaskInput::new(uid);
    input.title = format!("Tâche {uid}");
    input.due = due;
    Task::new(input, &JiffTimeZones).unwrap_or_else(|e| panic!("{e}"))
}

#[tokio::test]
async fn taches_de_la_periode_rendues_dans_le_fuseau() {
    let t = test_app().await;
    let at = |day, hour| {
        DateTime::new(
            date(day),
            Time::new(hour, 30, 0).unwrap_or_else(|e| panic!("{e}")),
        )
    };
    let dated = add_task(&t, task("jour", Some(EventTime::Date(date(10))))).await;
    // 23 h 30 UTC le 9 : 1 h 30 le 10 à Paris.
    let late = add_task(&t, task("nuit", Some(EventTime::Utc(at(9, 23))))).await;
    add_task(&t, task("lendemain", Some(EventTime::Date(date(11))))).await;
    add_task(&t, task("sans", None)).await;

    let found = read_calendar_tasks(t.state(), june(10), june(11), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        found,
        vec![
            CalendarTaskDto {
                id: id32(dated.id.get()).unwrap_or_else(|e| panic!("{e:?}")),
                list: id32(dated.list.get()).unwrap_or_else(|e| panic!("{e:?}")),
                title: "Tâche jour".into(),
                due: "2025-06-10T00:00:00".into(),
                all_day: true,
                done: false,
            },
            CalendarTaskDto {
                id: id32(late.id.get()).unwrap_or_else(|e| panic!("{e:?}")),
                list: id32(late.list.get()).unwrap_or_else(|e| panic!("{e:?}")),
                title: "Tâche nuit".into(),
                due: "2025-06-10T01:30:00".into(),
                all_day: false,
                done: false,
            },
        ]
    );
}

#[tokio::test]
async fn periode_et_fuseau_revalides() {
    let t = test_app().await;
    let code = |r: Result<Vec<CalendarTaskDto>, IpcError>| match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    };
    assert_eq!(
        code(read_calendar_tasks(t.state(), june(10), june(11), "Mars/Olympus".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    assert_eq!(
        code(read_calendar_tasks(t.state(), june(11), june(10), "UTC".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Period))
    );
}
