use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::event::Event;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::Date;
use norelly_domain::ports::CalendarStore;
use norelly_test_support::calendar_store_contracts::{paris, series};

use super::*;
use crate::calendar::occurrences::{
    delete_calendar_occurrence, get_calendar_occurrence, update_calendar_occurrence,
};
use crate::calendar::{ensure_primary_calendars, list_calendars};
use crate::ipc::{
    CalendarOwnerDto, CivilDateDto, EditScopeDto, ErrorCodeDto, EventTimeDto, FieldDto,
    OccurrenceScopeDto, PrimaryCalendarNamesDto, ReminderDto, RepeatDto, RepeatEndDto,
    RepeatFrequencyDto, RepeatInputDto, SimpleRepeatDto, WeekdayDto,
};
use crate::test_app::{TestApp, test_app};

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

/// Agendas principaux créés ; identifiants de celui de cet ordinateur et
/// de celui du compte.
async fn calendars(t: &TestApp) -> (u32, u32) {
    ensure_primary_calendars(
        t.state(),
        PrimaryCalendarNamesDto {
            this_computer: "Sur cet ordinateur".into(),
            account: "Agenda".into(),
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let all = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let here = all
        .iter()
        .find(|c| c.owner == CalendarOwnerDto::ThisComputer)
        .map(|c| c.id)
        .unwrap_or_else(|| panic!("cet ordinateur"));
    let account = all
        .iter()
        .find(|c| c.owner != CalendarOwnerDto::ThisComputer)
        .map(|c| c.id)
        .unwrap_or_else(|| panic!("compte"));
    (here, account)
}

fn day(year: i32, month: u8, day: u8) -> CivilDateDto {
    CivilDateDto { year, month, day }
}

fn at(hour: u8, minute: u8) -> CivilDateTimeDto {
    CivilDateTimeDto {
        date: day(2026, 12, 2),
        hour,
        minute,
    }
}

fn timed(from: u8, to: u8) -> EventTimesInputDto {
    EventTimesInputDto::Timed {
        start: at(from, 30),
        start_zone: "Europe/Paris".into(),
        end: at(to, 0),
        end_zone: "Europe/Paris".into(),
    }
}

fn draft(title: &str) -> EventDraftDto {
    EventDraftDto {
        title: title.into(),
        times: timed(9, 11),
        location: "Salle 2".into(),
        description: "Ordre du jour :\n<b>budget</b>".into(),
        conference: "https://visio.example/abc".into(),
        transparency: TransparencyDto::Free,
        mail: None,
        repeat: RepeatInputDto::Keep,
        reminders: vec![ReminderDto::Relative {
            seconds: -600,
            from_end: false,
        }],
    }
}

async fn create(t: &TestApp, calendar: u32, draft: EventDraftDto) -> CalendarEventRefDto {
    create_calendar_event(t.state(), calendar, draft, None)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
}

async fn get(t: &TestApp, calendar: u32, uid: &str) -> Result<CalendarEventDto, IpcError> {
    get_calendar_event(t.state(), calendar, uid.into(), "Europe/Paris".into()).await
}

#[tokio::test]
async fn an_event_is_created_read_updated_and_deleted() {
    let t = test_app().await;
    let (here, account) = calendars(&t).await;
    let created = create(&t, here, draft("Point budget")).await;
    assert_eq!(created.calendar, here);
    assert!(created.uid.ends_with("@norelly"), "{}", created.uid);
    let other = create(&t, here, draft("Autre")).await;
    assert_ne!(other.uid, created.uid, "UID tiré au hasard");

    let event = get(&t, here, &created.uid)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        event,
        CalendarEventDto {
            calendar: here,
            uid: created.uid.clone(),
            title: "Point budget".into(),
            times: EventTimesDto::Timed {
                start: "2026-12-02T09:30:00".into(),
                start_zone: "Europe/Paris".into(),
                end: "2026-12-02T11:00:00".into(),
                end_zone: "Europe/Paris".into(),
            },
            location: "Salle 2".into(),
            description: "Ordre du jour :\n<b>budget</b>".into(),
            conference: "https://visio.example/abc".into(),
            url: String::new(),
            transparency: TransparencyDto::Free,
            mail: None,
            reminders: vec![ReminderDto::Relative {
                seconds: -600,
                from_end: false,
            }],
            editable: true,
            occurrence: None,
            repeat: RepeatDto::Never,
            organizer: None,
            organizer_account: None,
            attendees: vec![],
        }
    );

    let mut change = draft("Congés");
    change.times = EventTimesInputDto::AllDay {
        first: day(2026, 12, 21),
        last: day(2026, 12, 24),
    };
    change.conference = String::new();
    change.transparency = TransparencyDto::Busy;
    let moved = update_calendar_event(
        t.state(),
        here,
        created.uid.clone(),
        account,
        change,
        None,
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        moved,
        CalendarEventRefDto {
            calendar: account,
            uid: created.uid.clone()
        }
    );
    assert_eq!(
        code(get(&t, here, &created.uid).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Event))
    );
    let event = get(&t, account, &created.uid)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        event.times,
        EventTimesDto::AllDay {
            first: "2026-12-21".into(),
            last: "2026-12-24".into()
        }
    );
    assert_eq!(event.transparency, TransparencyDto::Busy);
    assert_eq!(event.conference, "");

    // L'événement modifié apparaît dans la période.
    let period = crate::calendar::read_calendar_period(
        t.state(),
        day(2026, 12, 21),
        day(2026, 12, 28),
        "Europe/Paris".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(period.occurrences.len(), 1);
    assert_eq!(period.occurrences[0].title, "Congés");

    delete_calendar_event(t.state(), account, created.uid.clone(), None)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(get(&t, account, &created.uid).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Event))
    );
    assert_eq!(
        code(delete_calendar_event(t.state(), account, created.uid.clone(), None).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Event))
    );
}

#[tokio::test]
async fn inputs_are_revalidated() {
    let t = test_app().await;
    let (here, _) = calendars(&t).await;
    let refused = |draft: EventDraftDto| create_calendar_event(t.state(), here, draft, None);

    let mut title = draft("x");
    title.title = "a\u{7}b".into();
    assert_eq!(
        code(refused(title).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventTitle))
    );
    let mut place = draft("x");
    place.location = "a".repeat(2000);
    assert_eq!(
        code(refused(place).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventLocation))
    );
    let mut text = draft("x");
    text.description = "a\u{1b}[31m".into();
    assert_eq!(
        code(refused(text).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventDescription))
    );
    let mut link = draft("x");
    link.conference = "javascript:alert(1)".into();
    assert_eq!(
        code(refused(link).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventLink))
    );
    let mut reversed = draft("x");
    reversed.times = timed(11, 9);
    assert_eq!(
        code(refused(reversed).await),
        (ErrorCodeDto::EventEndBeforeStart, None)
    );
    let mut zone = draft("x");
    zone.times = EventTimesInputDto::Timed {
        start: at(9, 0),
        start_zone: "Mars/Olympus".into(),
        end: at(10, 0),
        end_zone: "Mars/Olympus".into(),
    };
    assert_eq!(
        code(refused(zone).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    let mut bad_zone = draft("x");
    bad_zone.times = EventTimesInputDto::Timed {
        start: at(9, 0),
        start_zone: "../etc".into(),
        end: at(10, 0),
        end_zone: "Europe/Paris".into(),
    };
    assert_eq!(
        code(refused(bad_zone).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    let mut hour = draft("x");
    hour.times = EventTimesInputDto::Timed {
        start: at(24, 0),
        start_zone: "Europe/Paris".into(),
        end: at(10, 0),
        end_zone: "Europe/Paris".into(),
    };
    assert_eq!(
        code(refused(hour).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventTimes))
    );
    let mut date = draft("x");
    date.times = EventTimesInputDto::AllDay {
        first: day(2026, 2, 30),
        last: day(2026, 3, 1),
    };
    assert_eq!(
        code(refused(date).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventTimes))
    );
    assert_eq!(
        code(create_calendar_event(t.state(), 0, draft("x"), None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Calendar))
    );
    assert_eq!(
        code(create_calendar_event(t.state(), 999, draft("x"), None).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Calendar))
    );
    assert_eq!(
        code(get(&t, here, "a\u{0}b").await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Event))
    );
    assert_eq!(
        code(get_calendar_event(t.state(), here, "x".into(), "Mars".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    let period = crate::calendar::read_calendar_period(
        t.state(),
        day(2026, 1, 1),
        day(2026, 12, 31),
        "Europe/Paris".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(period.occurrences.is_empty(), "rien créé");
}

#[tokio::test]
async fn an_orphan_occurrence_is_read_only() {
    let t = test_app().await;
    let (here, _) = calendars(&t).await;
    let id = CalendarId::new(i64::from(here)).unwrap_or_else(|| panic!("id"));
    let start = Date::new(2026, 12, 7).unwrap_or_else(|_| panic!("date"));
    let weekly = series(
        "hebdo",
        paris(start, 10, 0),
        Frequency::Weekly,
        RecurrenceEnd::Count(3),
    );
    let mut alone = weekly
        .master()
        .map(|m| m.input().clone())
        .unwrap_or_else(|| panic!("série"));
    alone.rule = None;
    alone.recurrence_id = Some(paris(start, 10, 0));
    let alone = Event::new(alone, &t.state().calendar.zones).unwrap_or_else(|e| panic!("{e}"));
    let object = CalendarObject::new(None, vec![alone]).unwrap_or_else(|e| panic!("{e}"));
    t.state()
        .calendar
        .store
        .create_object(id, &object)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let event = get(&t, here, "hebdo")
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!event.editable);
    assert_eq!(
        code(
            update_calendar_event(
                t.state(),
                here,
                "hebdo".into(),
                here,
                draft("x"),
                None,
                None
            )
            .await
        ),
        (ErrorCodeDto::EventSeriesReadOnly, None)
    );
    assert_eq!(
        code(delete_calendar_event(t.state(), here, "hebdo".into(), None).await),
        (ErrorCodeDto::EventSeriesReadOnly, None)
    );
    assert!(get(&t, here, "hebdo").await.is_ok());
}

fn weekly_draft(title: &str, end: RepeatEndDto) -> EventDraftDto {
    let mut draft = draft(title);
    draft.repeat = RepeatInputDto::Simple {
        repeat: SimpleRepeatDto {
            frequency: RepeatFrequencyDto::Weekly,
            interval: 1,
            weekdays: vec![],
            end,
        },
    };
    draft
}

/// Occurrences de décembre 2026 : titre, `UID` et clé.
async fn december(t: &TestApp) -> Vec<(String, String, Option<EventTimeDto>)> {
    crate::calendar::read_calendar_period(
        t.state(),
        day(2026, 12, 1),
        day(2027, 1, 1),
        "Europe/Paris".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"))
    .occurrences
    .into_iter()
    .map(|o| (o.title, o.uid, o.recurrence_id))
    .collect()
}

fn scope(occurrence: &Option<EventTimeDto>, scope: EditScopeDto) -> OccurrenceScopeDto {
    OccurrenceScopeDto {
        occurrence: occurrence.clone().unwrap_or_else(|| panic!("clé")),
        scope,
    }
}

/// Heures saisies du jour `d` décembre 2026, de `h1`:`m1` à 11 h à Paris.
fn december_times(d: u8, h1: u8, m1: u8) -> EventTimesInputDto {
    EventTimesInputDto::Timed {
        start: CivilDateTimeDto {
            date: day(2026, 12, d),
            hour: h1,
            minute: m1,
        },
        start_zone: "Europe/Paris".into(),
        end: CivilDateTimeDto {
            date: day(2026, 12, d),
            hour: 16,
            minute: 0,
        },
        end_zone: "Europe/Paris".into(),
    }
}

#[tokio::test]
async fn a_repeated_event_is_created_and_read_back() {
    let t = test_app().await;
    let (here, _) = calendars(&t).await;
    let created = create(
        &t,
        here,
        weekly_draft("Point", RepeatEndDto::After { count: 3 }),
    )
    .await;
    let event = get(&t, here, &created.uid)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(event.editable);
    assert_eq!(event.occurrence, None);
    assert_eq!(
        event.repeat,
        RepeatDto::Simple {
            repeat: SimpleRepeatDto {
                frequency: RepeatFrequencyDto::Weekly,
                interval: 1,
                weekdays: vec![],
                end: RepeatEndDto::After { count: 3 },
            }
        }
    );
    let titles: Vec<String> = december(&t).await.into_iter().map(|o| o.0).collect();
    assert_eq!(titles, vec!["Point"; 3]);

    // Répétition refusée par le domaine.
    let mut monthly = weekly_draft("x", RepeatEndDto::Never);
    monthly.repeat = RepeatInputDto::Simple {
        repeat: SimpleRepeatDto {
            frequency: RepeatFrequencyDto::Monthly,
            interval: 1,
            weekdays: vec![WeekdayDto::Monday],
            end: RepeatEndDto::Never,
        },
    };
    assert_eq!(
        code(create_calendar_event(t.state(), here, monthly, None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventRepeat))
    );
    let bad_date = weekly_draft(
        "x",
        RepeatEndDto::OnDate {
            date: day(2026, 2, 30),
        },
    );
    assert_eq!(
        code(create_calendar_event(t.state(), here, bad_date, None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventRepeat))
    );
}

#[tokio::test]
async fn an_occurrence_is_read_edited_and_deleted_by_scope() {
    let t = test_app().await;
    let (here, account) = calendars(&t).await;
    let created = create(
        &t,
        here,
        weekly_draft("Point", RepeatEndDto::After { count: 4 }),
    )
    .await;
    let occurrences = december(&t).await;
    assert_eq!(occurrences.len(), 4);
    let second = occurrences[1].2.clone();

    // Lue à sa date.
    let shown = get_calendar_occurrence(
        t.state(),
        here,
        created.uid.clone(),
        second.clone().unwrap_or_else(|| panic!("clé")),
        "Europe/Paris".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(shown.occurrence, second);
    assert_eq!(
        shown.times,
        EventTimesDto::Timed {
            start: "2026-12-09T09:30:00".into(),
            start_zone: "Europe/Paris".into(),
            end: "2026-12-09T11:00:00".into(),
            end_zone: "Europe/Paris".into(),
        }
    );
    assert!(matches!(shown.repeat, RepeatDto::Simple { .. }));

    // Cet événement.
    let mut change = draft("Exception");
    change.times = december_times(9, 14, 0);
    let edited = update_calendar_occurrence(
        t.state(),
        here,
        created.uid.clone(),
        scope(&second, EditScopeDto::This),
        here,
        "Europe/Paris".into(),
        change.clone(),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(edited.uid, created.uid);
    let titles: Vec<String> = december(&t).await.into_iter().map(|o| o.0).collect();
    assert_eq!(titles, vec!["Point", "Exception", "Point", "Point"]);
    // Seule, elle ne change pas d'agenda.
    assert_eq!(
        code(
            update_calendar_occurrence(
                t.state(),
                here,
                created.uid.clone(),
                scope(&second, EditScopeDto::This),
                account,
                "Europe/Paris".into(),
                change,
                None,
            )
            .await
        ),
        (ErrorCodeDto::EventOccurrenceMove, None)
    );

    // Celui-ci et les suivants : une nouvelle série, d'UID tiré.
    let third = december(&t).await[2].2.clone();
    let mut later = draft("Nouveau point");
    later.times = december_times(16, 9, 30);
    let split = update_calendar_occurrence(
        t.state(),
        here,
        created.uid.clone(),
        scope(&third, EditScopeDto::Following),
        here,
        "Europe/Paris".into(),
        later,
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_ne!(split.uid, created.uid);
    assert!(split.uid.ends_with("@norelly"));
    let after = december(&t).await;
    let titles: Vec<&str> = after.iter().map(|o| o.0.as_str()).collect();
    assert_eq!(
        titles,
        vec!["Point", "Exception", "Nouveau point", "Nouveau point"]
    );

    // Supprimer celui-ci et les suivants, dans la nouvelle série.
    let fourth = after[3].2.clone();
    delete_calendar_occurrence(
        t.state(),
        here,
        split.uid.clone(),
        scope(&fourth, EditScopeDto::Following),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    // Cet événement, dans l'ancienne.
    delete_calendar_occurrence(
        t.state(),
        here,
        created.uid.clone(),
        scope(&second, EditScopeDto::This),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let titles: Vec<String> = december(&t).await.into_iter().map(|o| o.0).collect();
    assert_eq!(titles, vec!["Point", "Nouveau point"]);

    // Clé qui n'est plus une occurrence, clé illisible.
    assert_eq!(
        code(
            delete_calendar_occurrence(
                t.state(),
                here,
                created.uid.clone(),
                scope(&second, EditScopeDto::This),
                None,
            )
            .await
        ),
        (ErrorCodeDto::NotFound, Some(FieldDto::Event))
    );
    let unreadable = OccurrenceScopeDto {
        occurrence: EventTimeDto::Zoned {
            local: "2026-13-09T09:30:00".into(),
            zone: "Europe/Paris".into(),
        },
        scope: EditScopeDto::This,
    };
    assert_eq!(
        code(
            delete_calendar_occurrence(t.state(), here, created.uid.clone(), unreadable, None)
                .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Event))
    );
}

#[tokio::test]
async fn reminders_are_saved_replaced_and_read_back() {
    let t = test_app().await;
    let (here, _) = calendars(&t).await;
    let mut with = draft("Rappels");
    with.reminders = vec![
        ReminderDto::Relative {
            seconds: -86_400,
            from_end: false,
        },
        ReminderDto::Relative {
            seconds: 300,
            from_end: true,
        },
        ReminderDto::Absolute {
            utc: "2026-12-01T08:00:00".into(),
        },
    ];
    let created = create(&t, here, with.clone()).await;
    let read = get(&t, here, &created.uid)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(read.reminders, with.reminders);
    let mut none = draft("Rappels");
    none.reminders = vec![];
    update_calendar_event(t.state(), here, created.uid.clone(), here, none, None, None)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        get(&t, here, &created.uid)
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .reminders,
        vec![]
    );
    let mut far = draft("Loin");
    far.reminders = vec![ReminderDto::Relative {
        seconds: -40 * 86_400,
        from_end: false,
    }];
    assert_eq!(
        code(create_calendar_event(t.state(), here, far, None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventReminders))
    );
}
