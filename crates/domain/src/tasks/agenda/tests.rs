use super::*;
use crate::calendar::event::tests::ZoneTable;
use crate::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
use crate::calendar::time::{DateTime, Time};
use crate::tasks::list::TaskListId;
use crate::tasks::task::TaskInput;

fn day(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap()
}

fn wall(d: Date, h: u8, mi: u8) -> DateTime {
    DateTime::new(d, Time::new(h, mi, 0).unwrap())
}

fn paris() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap()
}

fn utc_instant(d: Date, h: u8, mi: u8) -> Instant {
    Instant::from_utc(wall(d, h, mi))
}

fn stored(id: i64, due: Option<EventTime>) -> StoredTask {
    let mut input = TaskInput::new(format!("t{id}@norelly"));
    input.title = format!("Tâche {id}");
    input.due = due;
    StoredTask {
        id: TaskId::new(id).unwrap(),
        list: TaskListId::new(1).unwrap(),
        task: Task::from_stored(input).unwrap(),
    }
}

/// Le 10 juin 2025, de minuit à minuit à Paris (UTC+1 pour le faux).
fn june_10() -> ExpansionRange {
    ExpansionRange::new(
        utc_instant(day(2025, 6, 9), 23, 0),
        utc_instant(day(2025, 6, 10), 23, 0),
    )
    .unwrap()
}

#[test]
fn jour_d_echeance_tel_qu_ecrit() {
    let d = day(2025, 6, 10);
    assert_eq!(due_day(&EventTime::Date(d)), d);
    assert_eq!(due_day(&EventTime::Floating(wall(d, 23, 30))), d);
    assert_eq!(due_day(&EventTime::Utc(wall(d, 0, 30))), d);
    assert_eq!(
        due_day(&EventTime::Zoned {
            local: wall(d, 8, 0),
            zone: paris(),
        }),
        d
    );
}

#[test]
fn jours_lus_elargis_de_la_marge() {
    let days = DueDays::around(june_10());
    assert_eq!(days.first(), day(2025, 6, 7));
    assert_eq!(days.last(), day(2025, 6, 12));
    assert!(days.contains(day(2025, 6, 7)) && days.contains(day(2025, 6, 12)));
    assert!(!days.contains(day(2025, 6, 6)) && !days.contains(day(2025, 6, 13)));
    assert_eq!(DueDays::new(day(2025, 6, 2), day(2025, 6, 1)), None);
}

#[test]
fn tache_placee_au_jour_ou_a_l_heure_de_son_echeance() {
    let zone = paris();
    // Date seule : sur la journée.
    let dated = in_period(
        stored(1, Some(EventTime::Date(day(2025, 6, 10)))),
        june_10(),
        &zone,
        &ZoneTable,
    )
    .unwrap();
    assert!(dated.all_day);
    assert_eq!(dated.due, utc_instant(day(2025, 6, 9), 23, 0));
    assert_eq!(
        in_period(
            stored(2, Some(EventTime::Date(day(2025, 6, 11)))),
            june_10(),
            &zone,
            &ZoneTable
        ),
        None
    );
    // Heure UTC écrite le 9 juin, le 10 à Paris.
    let late = in_period(
        stored(3, Some(EventTime::Utc(wall(day(2025, 6, 9), 23, 30)))),
        june_10(),
        &zone,
        &ZoneTable,
    )
    .unwrap();
    assert!(!late.all_day);
    assert_eq!(late.due, utc_instant(day(2025, 6, 9), 23, 30));
    // Heure UTC écrite le 10 juin, le 11 à Paris : hors de la période.
    assert_eq!(
        in_period(
            stored(4, Some(EventTime::Utc(wall(day(2025, 6, 10), 23, 30)))),
            june_10(),
            &zone,
            &ZoneTable
        ),
        None
    );
    // Sans échéance, ou d'un fuseau inconnu : pas dans l'agenda.
    assert_eq!(
        in_period(stored(5, None), june_10(), &zone, &ZoneTable),
        None
    );
    let unknown = EventTime::Zoned {
        local: wall(day(2025, 6, 10), 9, 0),
        zone: TimeZoneId::new("Mars/Olympus").unwrap(),
    };
    assert_eq!(
        in_period(stored(6, Some(unknown)), june_10(), &zone, &ZoneTable),
        None
    );
}

#[test]
fn ordre_de_l_agenda() {
    let zone = paris();
    let place = |id, due| in_period(stored(id, Some(due)), june_10(), &zone, &ZoneTable).unwrap();
    let mut tasks = vec![
        place(
            1,
            EventTime::Zoned {
                local: wall(day(2025, 6, 10), 9, 0),
                zone: paris(),
            },
        ),
        place(3, EventTime::Floating(wall(day(2025, 6, 10), 0, 0))),
        place(2, EventTime::Date(day(2025, 6, 10))),
    ];
    sort_agenda(&mut tasks);
    let ids: Vec<i64> = tasks.iter().map(|t| t.stored.id.get()).collect();
    assert_eq!(ids, vec![2, 3, 1]);
}

fn on_due(offset_seconds: i64) -> Reminder {
    Reminder::new(ReminderTrigger::Relative {
        anchor: ReminderAnchor::End,
        offset_seconds,
    })
    .unwrap()
}

fn with_reminders(status: Option<TaskStatus>, reminders: Vec<Reminder>) -> Task {
    let mut input = TaskInput::new("r@norelly");
    input.title = "Rapport".to_owned();
    input.due = Some(EventTime::Utc(wall(day(2025, 6, 10), 9, 0)));
    input.status = status;
    input.reminders = reminders;
    Task::from_stored(input).unwrap()
}

#[test]
fn rappels_d_une_tache_a_faire() {
    let due = utc_instant(day(2025, 6, 10), 9, 0);
    let fixed = utc_instant(day(2025, 6, 9), 18, 0);
    let task = with_reminders(
        None,
        vec![
            on_due(-3600),
            on_due(-15 * 60),
            Reminder::new(ReminderTrigger::Absolute(fixed)).unwrap(),
        ],
    );
    let id = TaskId::new(7).unwrap();
    let at = |h, mi| utc_instant(day(2025, 6, 10), h, mi);

    // Le plus tardif de la fenêtre, clé de la tâche et de son échéance.
    let due_reminder = task_due_reminder(id, &task, due, at(7, 0), at(9, 0)).unwrap();
    assert_eq!(due_reminder.fire_at, at(8, 45));
    assert_eq!(
        due_reminder.key,
        ReminderKey {
            source: ReminderSource::Task(id),
            uid: "r@norelly".to_owned(),
            occurrence_start: due,
        }
    );
    assert_eq!(task_due_reminder(id, &task, due, at(8, 45), at(9, 0)), None);
    assert_eq!(
        task_due_reminder(id, &task, due, fixed.checked_add(-1).unwrap(), fixed).map(|r| r.fire_at),
        Some(fixed)
    );

    assert_eq!(task_next_reminder(&task, due, at(0, 0)), Some(at(8, 0)));
    assert_eq!(task_next_reminder(&task, due, at(8, 0)), Some(at(8, 45)));
    assert_eq!(task_next_reminder(&task, due, at(8, 45)), None);
    assert_eq!(
        task_next_reminder(&task, due, utc_instant(day(2025, 6, 1), 0, 0)),
        Some(fixed)
    );
}

#[test]
fn tache_faite_ou_annulee_ne_sonne_plus() {
    let due = utc_instant(day(2025, 6, 10), 9, 0);
    let before = utc_instant(day(2025, 6, 1), 0, 0);
    for status in [TaskStatus::Completed, TaskStatus::Cancelled] {
        let task = with_reminders(Some(status), vec![on_due(-60)]);
        assert!(!rings(&task));
        assert_eq!(task_next_reminder(&task, due, before), None);
        assert_eq!(
            task_due_reminder(TaskId::new(1).unwrap(), &task, due, before, due),
            None
        );
    }
    assert!(rings(&with_reminders(
        Some(TaskStatus::InProcess),
        vec![on_due(-60)]
    )));
}

#[test]
fn les_rappels_ne_lisent_que_les_taches_a_rappel() {
    let ringing = with_reminders(None, vec![on_due(-60)]);
    let silent = with_reminders(None, Vec::new());
    let done = with_reminders(Some(TaskStatus::Completed), vec![on_due(-60)]);
    assert!(DueScope::Ringing.keeps(&ringing));
    assert!(!DueScope::Ringing.keeps(&silent), "aucun rappel");
    assert!(!DueScope::Ringing.keeps(&done), "faite");
    assert!(DueScope::All.keeps(&silent));
    assert!(DueScope::All.keeps(&done));
}
