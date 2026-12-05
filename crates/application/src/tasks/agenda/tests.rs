#![allow(clippy::unwrap_used)]

use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::ports::TaskStore;
use norelly_domain::tasks::list::{TaskList, TaskListName};
use norelly_domain::tasks::page::StoredTask;
use norelly_domain::tasks::task::{Task, TaskInput};
use norelly_test_support::calendar_contracts::FakeTimeZones;
use norelly_test_support::tasks_contracts::InMemoryTaskStore;

use super::*;

fn june(d: u8) -> Date {
    Date::new(2025, 6, d).unwrap()
}

fn paris() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap()
}

async fn add(store: &InMemoryTaskStore, uid: &str, due: Option<EventTime>) -> StoredTask {
    let lists = norelly_domain::ports::TaskQuery::task_lists(store)
        .await
        .unwrap();
    let list = match lists.first() {
        Some(summary) => summary.stored.id,
        None => {
            store
                .create_task_list(
                    &TaskList {
                        name: TaskListName::new("Mes tâches").unwrap(),
                    },
                    true,
                )
                .await
                .unwrap()
                .id
        }
    };
    let mut input = TaskInput::new(uid);
    input.title = uid.to_owned();
    input.due = due;
    store
        .create_task(list, &Task::new(input, &FakeTimeZones).unwrap())
        .await
        .unwrap()
}

/// Le 10 juin 2025 à Paris (UTC+2) : de 22 h UTC la veille à 22 h UTC.
fn june_10() -> ExpansionRange {
    let at = |d, h| Instant::from_utc(DateTime::new(june(d), Time::new(h, 0, 0).unwrap()));
    ExpansionRange::new(at(9, 22), at(10, 22)).unwrap()
}

#[tokio::test]
async fn taches_de_la_periode_par_echeance() {
    let store = InMemoryTaskStore::default();
    let wall = |d, h| DateTime::new(june(d), Time::new(h, 0, 0).unwrap());
    let timed = add(&store, "heure", Some(EventTime::Floating(wall(10, 9)))).await;
    let dated = add(&store, "jour", Some(EventTime::Date(june(10)))).await;
    // 23 h UTC le 9 : 1 h du matin le 10 à Paris.
    let late = add(&store, "nuit", Some(EventTime::Utc(wall(9, 23)))).await;
    add(&store, "lendemain", Some(EventTime::Date(june(11)))).await;
    add(&store, "sans", None).await;
    let done = add(&store, "faite", Some(EventTime::Utc(wall(10, 12)))).await;
    store
        .replace_task(
            done.id,
            &done
                .task
                .completed_at(Instant::from_unix_seconds(1).unwrap()),
        )
        .await
        .unwrap();

    let found = ReadAgendaTasks {
        query: &store,
        zones: &FakeTimeZones,
    }
    .execute(june_10(), &paris())
    .await
    .unwrap();
    let uids: Vec<&str> = found.iter().map(|t| t.stored.task.uid()).collect();
    assert_eq!(uids, vec!["jour", "nuit", "heure", "faite"]);
    assert!(found[0].all_day && !found[1].all_day);
    assert_eq!(found[0].stored.id, dated.id);
    assert_eq!(found[1].stored.id, late.id);
    assert_eq!(found[2].stored.id, timed.id);
    assert!(found[3].stored.task.is_done(), "une tâche faite reste");
}
