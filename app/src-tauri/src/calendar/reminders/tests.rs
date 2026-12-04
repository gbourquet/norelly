use norelly_calendar::JiffTimeZones;
use norelly_domain::ports::ReminderStore as _;

use super::*;
use crate::calendar::events::create_calendar_event;
use crate::calendar::{ensure_primary_calendars, list_calendars};
use crate::ipc::{
    CivilDateDto, CivilDateTimeDto, ErrorCodeDto, EventDraftDto, EventTimesInputDto,
    PrimaryCalendarNamesDto, RepeatInputDto, TransparencyDto,
};
use crate::test_app::{TestApp, test_app};

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

async fn here(t: &TestApp) -> u32 {
    ensure_primary_calendars(
        t.state(),
        PrimaryCalendarNamesDto {
            this_computer: "Sur cet ordinateur".into(),
            account: "Agenda".into(),
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))[0]
        .id
}

/// Heure murale UTC, à la minute, `seconds` secondes après maintenant.
fn utc_in(seconds: i64) -> CivilDateTimeDto {
    let at = Instant::saturating_from_unix_seconds(system_now().unix_seconds() + seconds).to_utc();
    CivilDateTimeDto {
        date: CivilDateDto {
            year: at.date().year(),
            month: at.date().month(),
            day: at.date().day(),
        },
        hour: at.time().hour(),
        minute: at.time().minute(),
    }
}

fn draft(title: &str, starts_in: i64, reminders: Vec<ReminderDto>) -> EventDraftDto {
    EventDraftDto {
        title: title.into(),
        times: EventTimesInputDto::Timed {
            start: utc_in(starts_in),
            start_zone: "UTC".into(),
            end: utc_in(starts_in + 3600),
            end_zone: "UTC".into(),
        },
        location: String::new(),
        description: String::new(),
        conference: String::new(),
        transparency: TransparencyDto::Busy,
        mail: None,
        repeat: RepeatInputDto::Never,
        reminders,
    }
}

fn before(minutes: i32) -> ReminderDto {
    ReminderDto::Relative {
        seconds: -minutes * 60,
        from_end: false,
    }
}

#[test]
fn rappels_traduits_et_revalides() {
    for dto in [
        before(10),
        ReminderDto::Relative {
            seconds: 300,
            from_end: true,
        },
        ReminderDto::Absolute {
            utc: "2026-12-01T08:30:00".into(),
        },
    ] {
        let reminder = reminder_of(&dto).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(reminder_dto(&reminder), dto);
    }
    for bad in [
        before(28 * 24 * 60 + 1),
        ReminderDto::Absolute {
            utc: "2026-12-01 08:30:00".into(),
        },
        ReminderDto::Absolute {
            utc: "2026-13-01T08:30:00".into(),
        },
        ReminderDto::Absolute {
            utc: "2026-12-01T08:30:0x".into(),
        },
        ReminderDto::Absolute { utc: String::new() },
    ] {
        assert_eq!(
            code(reminder_of(&bad)),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::EventReminders)),
            "{bad:?}"
        );
    }
}

fn view(title: &str, minutes: i64) -> ReminderView {
    let key = ReminderKey {
        source: ReminderSource::Calendar(CalendarId::new(1).unwrap_or_else(|| panic!("agenda"))),
        uid: format!("{title}@norelly"),
        occurrence_start: Instant::saturating_from_unix_seconds(1_780_000_000 + minutes * 60),
    };
    ReminderView {
        fire_at: key.occurrence_start,
        key,
        title: title.into(),
        all_day: false,
    }
}

#[test]
fn notifications_decidees_par_le_domaine() {
    let utc = TimeZoneId::utc();
    assert_eq!(event_dto(&[], &utc), None);
    let views: Vec<ReminderView> = ["A", "B", "C", "D"]
        .iter()
        .zip(0..)
        .map(|(title, i)| view(title, i))
        .collect();
    let alert = |v: &ReminderView| alert_dto(v, &utc).unwrap_or_else(|e| panic!("{e:?}"));
    // Jusqu'à trois : une notification par rappel.
    assert_eq!(
        event_dto(&views[..3], &utc),
        Some(ReminderEventDto {
            notifications: views[..3]
                .iter()
                .map(|v| ReminderNotificationDto::Single { reminder: alert(v) })
                .collect(),
        })
    );
    // Au-delà : une seule, le premier et leur nombre.
    assert_eq!(
        event_dto(&views, &utc),
        Some(ReminderEventDto {
            notifications: vec![ReminderNotificationDto::Group {
                first: alert(&views[0]),
                count: 4,
            }],
        })
    );
}

#[tokio::test]
async fn rappels_manques_presentes_au_demarrage_puis_reportes_ou_ignores() {
    let t = test_app().await;
    let calendar = here(&t).await;
    // Dernier passage il y a une heure.
    let services = &t.state().reminders;
    services
        .reminders
        .store
        .record_due_reminders(
            &[],
            Instant::saturating_from_unix_seconds(system_now().unix_seconds() - 3600),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // Commence dans moins de dix minutes : son rappel est passé.
    for title in ["Point budget", "Visite"] {
        create_calendar_event(
            t.state(),
            calendar,
            draft(title, 9 * 60, vec![before(10)]),
            None,
        )
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    }
    // Rappel à venir : pas présenté.
    create_calendar_event(
        t.state(),
        calendar,
        draft("Plus tard", 3 * 3600, vec![before(10)]),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));

    let list = start_with(&t.state(), "UTC", |_| {})
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut titles: Vec<&str> = list.reminders.iter().map(|r| r.title.as_str()).collect();
    titles.sort_unstable();
    assert_eq!(titles, vec!["Point budget", "Visite"]);
    assert_eq!(list.omitted, 0);
    let first = list.reminders[0].clone();
    assert_eq!(first.calendar, calendar);
    assert_eq!(first.task, 0);
    assert!(!first.all_day);
    // Heure UTC demandée : début et clé identiques.
    assert_eq!(first.start, first.occurrence);

    // Report : le rappel quitte la liste.
    snooze_reminder(
        t.state(),
        first.calendar,
        first.task,
        first.uid.clone(),
        first.occurrence.clone(),
        10,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let after = list_reminders(t.state(), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(after.reminders.len(), 1);
    assert_ne!(after.reminders[0].uid, first.uid);
    // Heure de Paris : une heure de plus que l'UTC en hiver.
    assert_ne!(after.reminders[0].start, after.reminders[0].occurrence);

    // Ignorer tout : le rappel reporté reste.
    assert_eq!(
        dismiss_all_reminders(t.state())
            .await
            .unwrap_or_else(|e| panic!("{e:?}")),
        1
    );
    assert!(
        list_reminders(t.state(), "UTC".into())
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .reminders
            .is_empty()
    );
    dismiss_reminder(
        t.state(),
        first.calendar,
        first.task,
        first.uid.clone(),
        first.occurrence.clone(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    // Déjà ignoré : le reporter n'a plus de sens.
    assert_eq!(
        code(snooze_reminder(t.state(), first.calendar, 0, first.uid, first.occurrence, 5).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Reminder))
    );
    // Second démarrage (rechargement de l'interface) : seulement le fuseau.
    assert!(
        start_with(&t.state(), "UTC", |_| {})
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .reminders
            .is_empty()
    );
}

#[tokio::test]
async fn entrees_revalidees() {
    let t = test_app().await;
    let calendar = here(&t).await;
    assert_eq!(
        code(start_with(&t.state(), "Mars/Olympus", |_| {}).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    assert_eq!(
        code(list_reminders(t.state(), "../etc".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    let occurrence = "2026-12-02T09:00:00".to_owned();
    for (calendar, uid, occurrence, minutes) in [
        (0, "x@norelly", occurrence.clone(), 5),
        (calendar, "", occurrence.clone(), 5),
        (calendar, "x\n@norelly", occurrence.clone(), 5),
        (calendar, "x@norelly", "hier".to_owned(), 5),
        (calendar, "x@norelly", occurrence.clone(), 0),
        (calendar, "x@norelly", occurrence.clone(), 7 * 24 * 60 + 1),
    ] {
        assert_eq!(
            code(snooze_reminder(t.state(), calendar, 0, uid.into(), occurrence, minutes).await),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Reminder)),
            "{uid} {minutes}"
        );
    }
    assert_eq!(
        code(
            dismiss_reminder(
                t.state(),
                calendar,
                0,
                "x@norelly".into(),
                "2026-12-02".into()
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Reminder))
    );
    // Rappels d'un brouillon : bornés et revalidés.
    assert_eq!(
        code(
            create_calendar_event(
                t.state(),
                calendar,
                draft("x", 3600, vec![before(5); 11]),
                None
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventReminders))
    );
    assert_eq!(
        code(
            create_calendar_event(
                t.state(),
                calendar,
                draft("x", 3600, vec![before(5); 101]),
                None
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventReminders))
    );
}

#[tokio::test]
async fn rappel_d_une_tache_presente_reporte_et_ignore() {
    use norelly_domain::calendar::event::EventTime;
    use norelly_domain::tasks::task::{Task, TaskInput};

    let t = test_app().await;
    let services = &t.state().reminders;
    services
        .reminders
        .store
        .record_due_reminders(
            &[],
            Instant::saturating_from_unix_seconds(system_now().unix_seconds() - 3600),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // Échéance dans neuf minutes, rappel dix minutes avant : passé.
    let due = Instant::saturating_from_unix_seconds(system_now().unix_seconds() + 9 * 60);
    let mut input = TaskInput::new("rapport@norelly");
    input.title = "Rendre le rapport".into();
    input.due = Some(EventTime::Utc(due.to_utc()));
    input.reminders = vec![
        reminder_of(&before(10))
            .map(|r| match r.trigger() {
                ReminderTrigger::Relative { offset_seconds, .. } => {
                    Reminder::new(ReminderTrigger::Relative {
                        anchor: ReminderAnchor::End,
                        offset_seconds,
                    })
                    .unwrap_or_else(|e| panic!("{e}"))
                }
                ReminderTrigger::Absolute(_) => r,
            })
            .unwrap_or_else(|e| panic!("{e:?}")),
    ];
    let task = Task::new(input, &JiffTimeZones).unwrap_or_else(|e| panic!("{e}"));
    let stored =
        crate::calendar::agenda_tasks::tests::add_task(&t, task).await;
    let id = id32(stored.id.get()).unwrap_or_else(|e| panic!("{e:?}"));

    let list = start_with(&t.state(), "UTC", |_| {})
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let [alert] = list.reminders.as_slice() else {
        panic!("un rappel : {list:?}");
    };
    assert_eq!(alert.task, id);
    assert_eq!(alert.calendar, 0);
    assert_eq!(alert.title, "Rendre le rapport");
    assert!(!alert.all_day);

    snooze_reminder(
        t.state(),
        0,
        alert.task,
        alert.uid.clone(),
        alert.occurrence.clone(),
        10,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        list_reminders(t.state(), "UTC".into())
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .reminders
            .is_empty()
    );
    dismiss_reminder(
        t.state(),
        0,
        alert.task,
        alert.uid.clone(),
        alert.occurrence.clone(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(
            snooze_reminder(
                t.state(),
                0,
                alert.task,
                alert.uid.clone(),
                alert.occurrence.clone(),
                5
            )
            .await
        ),
        (ErrorCodeDto::NotFound, Some(FieldDto::Reminder))
    );
    // Ni tâche ni agenda : refusé.
    assert_eq!(
        code(
            dismiss_reminder(
                t.state(),
                0,
                0,
                alert.uid.clone(),
                alert.occurrence.clone()
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Reminder))
    );
}
