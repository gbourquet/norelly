use std::sync::Mutex as StdMutex;

use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::event::{Event, EventDuration, EventEnd, EventInput};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};
use norelly_domain::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
use norelly_domain::calendar::time::{Date, SECONDS_PER_DAY};
use norelly_domain::calendar::time::{DateTime, Time};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::CalendarStore;
use norelly_domain::ports::{TaskQuery, TaskStore};
use norelly_domain::tasks::list::{TaskList, TaskListName};
use norelly_domain::tasks::agenda::MAX_AGENDA_TASKS;
use norelly_domain::tasks::page::StoredTask;
use norelly_domain::tasks::task::{Task, TaskInput};
use norelly_test_support::calendar_contracts::{
    FakeRecurrenceExpander, FakeTimeZones, RecordingRecurrenceExpander,
};
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris};
use norelly_test_support::reminder_contracts::InMemoryReminderStore;
use norelly_test_support::tasks_contracts::InMemoryTaskStore;

use super::*;

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;

/// Rappels signalés par le planificateur, avec l'instant du signal.
type Emitted = (Instant, Vec<ReminderView>);

type Service = Reminders<
    InMemoryCalendarStore,
    FakeRecurrenceExpander,
    InMemoryReminderStore,
    InMemoryTaskStore,
    FakeTimeZones,
>;

/// 2 juin 2025 à 8 h UTC, 10 h à Paris.
fn at(seconds: i64) -> Instant {
    Instant::saturating_from_unix_seconds(1_748_851_200 + seconds)
}

fn zone() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"))
}

fn june(d: u8) -> Date {
    Date::new(2025, 6, d).unwrap_or_else(|e| panic!("{e}"))
}

fn service() -> Service {
    Reminders {
        query: InMemoryCalendarStore::default(),
        expander: FakeRecurrenceExpander::default(),
        store: InMemoryReminderStore::default(),
        tasks: InMemoryTaskStore::default(),
        zones: FakeTimeZones,
    }
}

async fn calendar(service: &Service, visible: bool) -> CalendarId {
    service
        .query
        .create_calendar(
            &Calendar {
                name: CalendarName::new(if visible { "Visible" } else { "Masqué" })
                    .unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible,
                owner: CalendarOwner::ThisComputer,
            },
            false,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id
}

fn meeting(uid: &str, day: u8, hour: u8, minutes_before: &[u32]) -> EventInput {
    let mut input = EventInput::new(uid, paris(june(day), hour, 0));
    input.end = Some(EventEnd::Duration(
        EventDuration::new(0, 3600).unwrap_or_else(|e| panic!("{e}")),
    ));
    input.title = format!("Réunion {uid}");
    input.reminders = minutes_before
        .iter()
        .map(|m| Reminder::before_start(*m).unwrap_or_else(|e| panic!("{e}")))
        .collect();
    input
}

async fn add(service: &Service, calendar: CalendarId, input: EventInput) {
    let event = Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"));
    let object = CalendarObject::single(event).unwrap_or_else(|e| panic!("{e}"));
    service
        .query
        .create_object(calendar, &object)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
}

fn key(calendar: CalendarId, uid: &str, start: i64) -> ReminderKey {
    ReminderKey {
        source: ReminderSource::Calendar(calendar),
        uid: uid.to_owned(),
        occurrence_start: at(start),
    }
}

fn view(calendar: CalendarId, uid: &str, start: i64, fire_at: i64) -> ReminderView {
    ReminderView {
        key: key(calendar, uid, start),
        fire_at: at(fire_at),
        title: format!("Réunion {uid}"),
        all_day: false,
    }
}

#[tokio::test]
async fn rappel_signale_une_fois_a_son_echeance() -> Result<(), StoreError> {
    let service = service();
    let cal = calendar(&service, true).await;
    add(&service, cal, meeting("a", 2, 10, &[10, 60 * 24])).await;
    // Premier passage : rien de manqué, même la veille déjà passée.
    assert_eq!(service.tick(at(-HOUR), &zone()).await?, vec![]);
    assert_eq!(service.tick(at(-11 * MINUTE), &zone()).await?, vec![]);
    let fresh = service.tick(at(-9 * MINUTE), &zone()).await?;
    assert_eq!(fresh, vec![view(cal, "a", 0, -10 * MINUTE)]);
    // Pas deux fois.
    assert_eq!(service.tick(at(-8 * MINUTE), &zone()).await?, vec![]);
    assert_eq!(
        service.active(at(-8 * MINUTE)).await?,
        ReminderList {
            reminders: fresh,
            omitted: 0,
        }
    );
    Ok(())
}

#[tokio::test]
async fn rappels_manques_presentes_ensemble() -> Result<(), StoreError> {
    let service = service();
    let cal = calendar(&service, true).await;
    let hidden = calendar(&service, false).await;
    // Dernier passage il y a dix jours.
    service
        .store
        .record_due_reminders(&[], at(-10 * SECONDS_PER_DAY))
        .await?;
    add(&service, cal, meeting("hier", 1, 10, &[15])).await;
    add(&service, cal, meeting("matin", 2, 9, &[30])).await;
    // Trop ancien : il y a huit jours.
    add(&service, cal, meeting("ancien", 25, 10, &[0])).await;
    // Agenda masqué : pas de rappel.
    add(&service, hidden, meeting("masque", 2, 9, &[30])).await;
    // À venir.
    add(&service, cal, meeting("plus-tard", 2, 18, &[10])).await;
    // ancien : 25 mai, hors de la période ; le faux le date bien en mai.
    let now = at(0);
    service.tick(now, &zone()).await?;
    let list = service.active(now).await?;
    assert_eq!(
        list,
        ReminderList {
            reminders: vec![
                view(cal, "matin", -HOUR, -HOUR - 30 * MINUTE),
                view(
                    cal,
                    "hier",
                    -SECONDS_PER_DAY,
                    -SECONDS_PER_DAY - 15 * MINUTE
                ),
            ],
            omitted: 0,
        }
    );
    Ok(())
}

#[tokio::test]
async fn report_puis_nouveau_signal() -> Result<(), StoreError> {
    let service = service();
    let cal = calendar(&service, true).await;
    add(&service, cal, meeting("a", 2, 10, &[10])).await;
    service.tick(at(-HOUR), &zone()).await?;
    service.tick(at(-10 * MINUTE), &zone()).await?;
    let snoozed = service
        .snooze(
            &key(cal, "a", 0),
            SnoozeDelay::minutes(5).unwrap_or_else(|e| panic!("{e}")),
            at(-10 * MINUTE),
        )
        .await?;
    assert!(snoozed);
    assert_eq!(service.active(at(-9 * MINUTE)).await?.reminders, vec![]);
    // Réveil à la fin du report.
    assert_eq!(
        service.next_wake(at(-9 * MINUTE), &zone()).await?,
        at(-5 * MINUTE)
    );
    assert_eq!(service.tick(at(-6 * MINUTE), &zone()).await?, vec![]);
    assert_eq!(
        service.tick(at(-5 * MINUTE), &zone()).await?,
        vec![view(cal, "a", 0, -10 * MINUTE)]
    );
    assert_eq!(service.active(at(-5 * MINUTE)).await?.reminders.len(), 1);
    // Rappel inconnu : rien.
    assert!(
        !service
            .snooze(
                &key(cal, "x", 0),
                SnoozeDelay::minutes(5).unwrap_or_else(|e| panic!("{e}")),
                at(0)
            )
            .await?
    );
    Ok(())
}

#[tokio::test]
async fn ignorer_un_ou_tous() -> Result<(), StoreError> {
    let service = service();
    let cal = calendar(&service, true).await;
    add(&service, cal, meeting("a", 2, 10, &[10])).await;
    add(&service, cal, meeting("b", 2, 10, &[20])).await;
    add(&service, cal, meeting("c", 2, 10, &[30])).await;
    service.tick(at(-HOUR), &zone()).await?;
    service.tick(at(0), &zone()).await?;
    assert_eq!(service.active(at(0)).await?.reminders.len(), 3);
    assert!(service.dismiss(&key(cal, "a", 0)).await?);
    assert!(!service.dismiss(&key(cal, "a", 0)).await?);
    service
        .snooze(
            &key(cal, "b", 0),
            SnoozeDelay::minutes(60).unwrap_or_else(|e| panic!("{e}")),
            at(0),
        )
        .await?;
    // « Tout ignorer » : les rappels présentés, pas celui reporté.
    assert_eq!(service.dismiss_all(at(0)).await?, 1);
    assert_eq!(service.active(at(0)).await?.reminders, vec![]);
    assert_eq!(service.active(at(HOUR)).await?.reminders.len(), 1);
    Ok(())
}

#[tokio::test]
async fn evenement_supprime_rappel_acquitte() -> Result<(), StoreError> {
    let service = service();
    let cal = calendar(&service, true).await;
    add(&service, cal, meeting("a", 2, 10, &[10])).await;
    service.tick(at(-HOUR), &zone()).await?;
    service.tick(at(0), &zone()).await?;
    service
        .query
        .delete_object(cal, "a")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(service.active(at(0)).await?.reminders, vec![]);
    assert_eq!(service.store.pending_reminders().await?, vec![]);
    Ok(())
}

#[tokio::test]
async fn series_un_rappel_par_occurrence() -> Result<(), StoreError> {
    let service = service();
    let cal = calendar(&service, true).await;
    let mut daily = meeting("quotidien", 1, 10, &[15]);
    daily.rule = Some(
        RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily))
            .unwrap_or_else(|e| panic!("{e}")),
    );
    add(&service, cal, daily).await;
    service
        .store
        .record_due_reminders(&[], at(-2 * SECONDS_PER_DAY))
        .await?;
    service.tick(at(0), &zone()).await?;
    let list = service.active(at(0)).await?;
    let starts: Vec<Instant> = list
        .reminders
        .iter()
        .map(|v| v.key.occurrence_start)
        .collect();
    assert_eq!(starts, vec![at(0), at(-SECONDS_PER_DAY)]);
    // Prochain réveil : l'occurrence de demain.
    assert_eq!(
        service.next_wake(at(0), &zone()).await?,
        at(SECONDS_PER_DAY - 15 * MINUTE)
    );
    Ok(())
}

#[tokio::test]
async fn reveil_a_l_horizon_sans_rappel() -> Result<(), StoreError> {
    let service = service();
    calendar(&service, true).await;
    assert_eq!(
        service.next_wake(at(0), &zone()).await?,
        at(REMINDER_LOOKAHEAD_SECONDS)
    );
    Ok(())
}

/// Horloge du planificateur : l'instant de départ plus le temps écoulé
/// de l'horloge virtuelle de tokio.
fn virtual_clock(start: Instant) -> impl Fn() -> Instant + Send {
    let origin = tokio::time::Instant::now();
    move || {
        let elapsed = i64::try_from(origin.elapsed().as_secs()).unwrap_or(i64::MAX);
        Instant::saturating_from_unix_seconds(start.unix_seconds().saturating_add(elapsed))
    }
}

#[tokio::test(start_paused = true)]
async fn planificateur_reveille_a_l_echeance() -> Result<(), StoreError> {
    let service = Arc::new(service());
    let cal = calendar(&service, true).await;
    add(&service, cal, meeting("a", 2, 10, &[10])).await;
    // Premier passage enregistré une heure avant.
    service.tick(at(-HOUR), &zone()).await?;
    let emitted: Arc<StdMutex<Vec<Emitted>>> = Arc::default();
    let control = Arc::new(ReminderControl::new(zone()));
    let clock = Arc::new(virtual_clock(at(-HOUR)));
    let task = tokio::spawn({
        let (service, control, emitted, clock) = (
            Arc::clone(&service),
            Arc::clone(&control),
            Arc::clone(&emitted),
            Arc::clone(&clock),
        );
        let stamp = Arc::clone(&clock);
        async move {
            run_scheduler(
                service,
                control,
                move || clock(),
                move |views| {
                    emitted
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((stamp(), views));
                },
            )
            .await;
        }
    });
    let taken = || {
        emitted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    };
    tokio::time::sleep(Duration::from_secs(49 * 60)).await;
    assert_eq!(taken(), vec![]);
    tokio::time::sleep(Duration::from_secs(2 * 60)).await;
    assert_eq!(
        taken(),
        vec![(at(-10 * MINUTE), vec![view(cal, "a", 0, -10 * MINUTE)])]
    );

    // Un événement ajouté, rappel dans deux minutes : signalé à temps.
    add(&service, cal, meeting("b", 2, 10, &[7])).await;
    control.changed();
    tokio::time::sleep(Duration::from_secs(3 * 60)).await;
    let all = taken();
    assert_eq!(all.len(), 2);
    assert_eq!(
        all[1],
        (at(-7 * MINUTE), vec![view(cal, "b", 0, -7 * MINUTE)])
    );
    task.abort();
    Ok(())
}

#[tokio::test]
async fn une_serie_au_cout_non_borne_n_est_pas_calculee() -> Result<(), StoreError> {
    let service = Reminders {
        query: InMemoryCalendarStore::default(),
        expander: RecordingRecurrenceExpander::default(),
        store: InMemoryReminderStore::default(),
        tasks: InMemoryTaskStore::default(),
        zones: FakeTimeZones,
    };
    let cal = service
        .query
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Visible").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            false,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    // Chaque seconde de 61 en 61, filtrée à 23:59:59 : 3,6 s de calcul
    // réel depuis l'an 1, un coût que le domaine ne borne pas.
    let mut hostile = meeting("infinie", 1, 23, &[10]);
    let mut rule = RecurrenceRuleInput::new(Frequency::Secondly);
    rule.interval = 61;
    rule.by_hour = vec![23];
    rule.by_minute = vec![59];
    rule.by_second = vec![59];
    hostile.rule = Some(RecurrenceRule::new(rule).unwrap_or_else(|e| panic!("{e}")));
    for input in [hostile, meeting("a", 2, 10, &[10])] {
        let event = Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"));
        let object = CalendarObject::single(event).unwrap_or_else(|e| panic!("{e}"));
        service
            .query
            .create_object(cal, &object)
            .await
            .unwrap_or_else(|e| panic!("{e}"));
    }

    assert_eq!(service.tick(at(-HOUR), &zone()).await?, vec![]);
    let fresh = service.tick(at(-9 * MINUTE), &zone()).await?;
    assert_eq!(fresh.len(), 1);
    service.next_wake(at(-9 * MINUTE), &zone()).await?;
    let computed = service.expander.uids();
    assert!(!computed.is_empty());
    assert!(computed.iter().all(|uid| uid == "a"), "{computed:?}");
    // Hors du runtime async.
    let here = std::thread::current().id();
    assert!(service.expander.threads().iter().all(|t| *t != here));
    Ok(())
}

/// Tâche `uid` de la liste par défaut, d'échéance `due`, rappelée
/// `offsets` secondes après l'échéance (avant si négatif).
async fn add_task(service: &Service, uid: &str, due: EventTime, offsets: &[i64]) -> StoredTask {
    let lists = service
        .tasks
        .task_lists()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let list = match lists.first() {
        Some(summary) => summary.stored.id,
        None => {
            service
                .tasks
                .create_task_list(
                    &TaskList {
                        name: TaskListName::new("Mes tâches").unwrap_or_else(|e| panic!("{e}")),
                    },
                    true,
                )
                .await
                .unwrap_or_else(|e| panic!("{e}"))
                .id
        }
    };
    let mut input = TaskInput::new(uid);
    input.title = format!("Tâche {uid}");
    input.due = Some(due);
    input.reminders = offsets
        .iter()
        .map(|offset_seconds| {
            Reminder::new(ReminderTrigger::Relative {
                anchor: ReminderAnchor::End,
                offset_seconds: *offset_seconds,
            })
            .unwrap_or_else(|e| panic!("{e}"))
        })
        .collect();
    let task = Task::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"));
    service
        .tasks
        .create_task(list, &task)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
}

fn task_view(stored: &StoredTask, due: i64, fire_at: i64, all_day: bool) -> ReminderView {
    ReminderView {
        key: ReminderKey {
            source: ReminderSource::Task(stored.id),
            uid: stored.task.uid().to_owned(),
            occurrence_start: at(due),
        },
        fire_at: at(fire_at),
        title: stored.task.input().title.clone(),
        all_day,
    }
}

/// 2 juin 2025 à 8 h UTC.
fn eight_utc() -> EventTime {
    EventTime::Utc(DateTime::new(
        june(2),
        Time::new(8, 0, 0).unwrap_or_else(|e| panic!("{e}")),
    ))
}

#[tokio::test]
async fn rappels_d_une_tache_comme_ceux_d_un_evenement() -> Result<(), StoreError> {
    let service = service();
    let cal = calendar(&service, true).await;
    add(&service, cal, meeting("a", 2, 10, &[10])).await;
    // Échéance à 8 h UTC (10 h à Paris), rappel un quart d'heure avant.
    let timed = add_task(&service, "rapport", eight_utc(), &[-15 * MINUTE]).await;
    // Échéance le 2 juin (minuit à Paris, 22 h UTC la veille), rappel à
    // 9 h 30 à Paris.
    let dated = add_task(
        &service,
        "facture",
        EventTime::Date(june(2)),
        &[9 * HOUR + 30 * MINUTE],
    )
    .await;

    assert_eq!(service.tick(at(-HOUR), &zone()).await?, vec![]);
    assert_eq!(
        service.next_wake(at(-HOUR), &zone()).await?,
        at(-30 * MINUTE)
    );
    let fresh = service.tick(at(-9 * MINUTE), &zone()).await?;
    assert_eq!(fresh.len(), 3, "{fresh:?}");
    assert!(fresh.contains(&view(cal, "a", 0, -10 * MINUTE)));
    assert!(fresh.contains(&task_view(&timed, 0, -15 * MINUTE, false)));
    assert!(fresh.contains(&task_view(&dated, -10 * HOUR, -30 * MINUTE, true)));

    // Report, comme pour un événement.
    let snoozed = task_view(&timed, 0, -15 * MINUTE, false).key;
    let delay = SnoozeDelay::minutes(5).unwrap_or_else(|e| panic!("{e}"));
    assert!(service.snooze(&snoozed, delay, at(-9 * MINUTE)).await?);
    assert_eq!(service.active(at(-8 * MINUTE)).await?.reminders.len(), 2);
    assert_eq!(
        service.tick(at(-3 * MINUTE), &zone()).await?,
        vec![task_view(&timed, 0, -15 * MINUTE, false)],
        "report échu : sonne de nouveau"
    );

    // Une tâche cochée ne sonne plus : son rappel est acquitté.
    service
        .tasks
        .replace_task(dated.id, &dated.task.completed_at(at(-2 * MINUTE)))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let active = service.active(at(-MINUTE)).await?;
    assert!(
        active
            .reminders
            .iter()
            .all(|r| r.key.source != ReminderSource::Task(dated.id)),
        "{active:?}"
    );
    assert_eq!(service.store.pending_reminders().await?.len(), 2);
    // Supprimée : de même.
    service
        .tasks
        .delete_task(timed.id)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        service.active(at(-MINUTE)).await?.reminders,
        vec![view(cal, "a", 0, -10 * MINUTE)]
    );
    Ok(())
}

#[tokio::test]
async fn tache_cochee_ne_sonne_pas() -> Result<(), StoreError> {
    let service = service();
    let stored = add_task(&service, "faite", eight_utc(), &[-15 * MINUTE]).await;
    service
        .tasks
        .replace_task(stored.id, &stored.task.completed_at(at(-2 * HOUR)))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(service.tick(at(-HOUR), &zone()).await?, vec![]);
    assert_eq!(service.tick(at(0), &zone()).await?, vec![]);
    assert_eq!(
        service.next_wake(at(0), &zone()).await?,
        at(SECONDS_PER_DAY),
        "seulement l'horizon"
    );
    Ok(())
}

#[tokio::test]
async fn tache_plus_tardive_sonne_malgre_la_masse_des_rappels() -> Result<(), StoreError> {
    let service = service();
    // Plus de tâches à rappel qu'une lecture n'en rend, dues la veille,
    // rappelées trois semaines après (hors de la fenêtre).
    for i in 0..=MAX_AGENDA_TASKS {
        add_task(
            &service,
            &format!("{i}@masse"),
            EventTime::Date(june(1)),
            &[21 * SECONDS_PER_DAY],
        )
        .await;
    }
    let late = add_task(&service, "tardive", eight_utc(), &[-15 * MINUTE]).await;

    assert_eq!(
        service.next_wake(at(-HOUR), &zone()).await?,
        at(-15 * MINUTE),
        "la tâche la plus tardive est vue"
    );
    assert_eq!(service.tick(at(-HOUR), &zone()).await?, vec![]);
    assert_eq!(
        service.tick(at(-9 * MINUTE), &zone()).await?,
        vec![task_view(&late, 0, -15 * MINUTE, false)],
        "elle sonne"
    );
    Ok(())
}
