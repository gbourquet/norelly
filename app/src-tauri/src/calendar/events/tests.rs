use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::Date;
use norelly_domain::ports::CalendarStore;
use norelly_test_support::calendar_store_contracts::{paris, series};

use super::*;
use crate::calendar::{ensure_primary_calendars, list_calendars};
use crate::ipc::{CalendarOwnerDto, CivilDateDto, ErrorCodeDto, FieldDto, PrimaryCalendarNamesDto};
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
    }
}

async fn create(t: &TestApp, calendar: u32, draft: EventDraftDto) -> CalendarEventRefDto {
    create_calendar_event(t.state(), calendar, draft)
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
            editable: true,
        }
    );

    let mut change = draft("Congés");
    change.times = EventTimesInputDto::AllDay {
        first: day(2026, 12, 21),
        last: day(2026, 12, 24),
    };
    change.conference = String::new();
    change.transparency = TransparencyDto::Busy;
    let moved = update_calendar_event(t.state(), here, created.uid.clone(), account, change)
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

    delete_calendar_event(t.state(), account, created.uid.clone())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(get(&t, account, &created.uid).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Event))
    );
    assert_eq!(
        code(delete_calendar_event(t.state(), account, created.uid.clone()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Event))
    );
}

#[tokio::test]
async fn inputs_are_revalidated() {
    let t = test_app().await;
    let (here, _) = calendars(&t).await;
    let refused = |draft: EventDraftDto| create_calendar_event(t.state(), here, draft);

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
        code(create_calendar_event(t.state(), 0, draft("x")).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Calendar))
    );
    assert_eq!(
        code(create_calendar_event(t.state(), 999, draft("x")).await),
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
async fn a_series_is_read_only() {
    let t = test_app().await;
    let (here, _) = calendars(&t).await;
    let id = CalendarId::new(i64::from(here)).unwrap_or_else(|| panic!("id"));
    let start = Date::new(2026, 12, 7).unwrap_or_else(|_| panic!("date"));
    t.state()
        .calendar
        .store
        .create_object(
            id,
            &series(
                "hebdo",
                paris(start, 10, 0),
                Frequency::Weekly,
                RecurrenceEnd::Count(3),
            ),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let event = get(&t, here, "hebdo")
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!event.editable);
    assert_eq!(
        code(update_calendar_event(t.state(), here, "hebdo".into(), here, draft("x")).await),
        (ErrorCodeDto::EventSeriesReadOnly, None)
    );
    assert_eq!(
        code(delete_calendar_event(t.state(), here, "hebdo".into()).await),
        (ErrorCodeDto::EventSeriesReadOnly, None)
    );
    assert!(get(&t, here, "hebdo").await.is_ok());
}
