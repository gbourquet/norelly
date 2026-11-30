use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::event::{Event, EventInput, EventTime};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::period::PeriodError;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::Date;
use norelly_domain::ports::CalendarStore;
use norelly_test_support::calendar_store_contracts::{paris, series, single_event};

use super::*;
use crate::ipc::{CalendarOwnerDto, ErrorCodeDto, FieldDto};
use crate::test_app::{TestApp, test_app};

fn names() -> PrimaryCalendarNamesDto {
    PrimaryCalendarNamesDto {
        this_computer: "Sur cet ordinateur".into(),
        account: "Agenda".into(),
    }
}

fn day(year: i32, month: u8, day: u8) -> CivilDateDto {
    CivilDateDto { year, month, day }
}

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).unwrap_or_else(|_| panic!("date"))
}

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

/// Agendas principaux créés ; identifiant de celui de cet ordinateur.
async fn this_computer(t: &TestApp) -> CalendarId {
    ensure_primary_calendars(t.state(), names())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let calendars = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let id = calendars
        .iter()
        .find(|c| c.owner == CalendarOwnerDto::ThisComputer)
        .map(|c| c.id)
        .unwrap_or_else(|| panic!("agenda de cet ordinateur"));
    CalendarId::new(i64::from(id)).unwrap_or_else(|| panic!("identifiant"))
}

async fn store(t: &TestApp, calendar: CalendarId, object: &CalendarObject) {
    t.state()
        .calendar
        .store
        .create_object(calendar, object)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
}

#[tokio::test]
async fn primary_calendars_are_created_once_then_listed() {
    let t = test_app().await;
    assert_eq!(
        list_calendars(t.state()).await.map(|l| l.len()).ok(),
        Some(0)
    );
    let created = ensure_primary_calendars(t.state(), names())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(created, 2, "cet ordinateur et le compte");
    let again = ensure_primary_calendars(t.state(), names())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(again, 0, "rien de plus au second appel");

    let calendars = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(calendars.len(), 2);
    let first = &calendars[0];
    assert_eq!(first.owner, CalendarOwnerDto::ThisComputer);
    assert_eq!(first.name, "Sur cet ordinateur");
    assert!(first.primary && first.visible);
    assert_eq!(first.color.background, "#3366cc");
    assert_eq!(first.color.text, "#ffffff");
    let account = u32::try_from(t.account.get()).unwrap_or_else(|_| panic!("id"));
    assert_eq!(calendars[1].owner, CalendarOwnerDto::Account { account });
    assert_eq!(calendars[1].name, "Agenda");
}

#[tokio::test]
async fn primary_names_are_revalidated() {
    let t = test_app().await;
    let blank = PrimaryCalendarNamesDto {
        this_computer: "  ".into(),
        account: "Agenda".into(),
    };
    assert_eq!(
        code(ensure_primary_calendars(t.state(), blank).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::CalendarName))
    );
    let control = PrimaryCalendarNamesDto {
        this_computer: "Ici".into(),
        account: "Agen\u{7}da".into(),
    };
    assert_eq!(
        code(ensure_primary_calendars(t.state(), control).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::CalendarName))
    );
    assert_eq!(
        list_calendars(t.state()).await.map(|l| l.len()).ok(),
        Some(0),
        "rien créé"
    );
}

#[tokio::test]
async fn a_week_is_read_in_the_user_time_zone() {
    let t = test_app().await;
    let calendar = this_computer(&t).await;
    store(
        &t,
        calendar,
        &single_event("rdv", paris(date(2026, 12, 2), 9, 30)),
    )
    .await;
    let mut all_day = EventInput::new("conge", EventTime::Date(date(2026, 12, 3)));
    all_day.title = "Congé".into();
    all_day.location = "Maison".into();
    let all_day = Event::from_stored(all_day).unwrap_or_else(|e| panic!("{e}"));
    store(
        &t,
        calendar,
        &CalendarObject::single(all_day).unwrap_or_else(|e| panic!("{e}")),
    )
    .await;
    // Hors de la semaine.
    store(
        &t,
        calendar,
        &single_event("tard", paris(date(2026, 12, 9), 9, 0)),
    )
    .await;

    let week = read_calendar_period(
        t.state(),
        day(2026, 11, 30),
        day(2026, 12, 7),
        "Europe/Paris".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(week.failed.is_empty());
    let id = u32::try_from(calendar.get()).unwrap_or_else(|_| panic!("id"));
    assert_eq!(
        week.occurrences,
        vec![
            CalendarOccurrenceDto {
                calendar: id,
                uid: "rdv".into(),
                recurrence_id: None,
                title: "Événement rdv".into(),
                location: String::new(),
                start: "2026-12-02T09:30:00".into(),
                end: "2026-12-02T10:30:00".into(),
                all_day: false,
                truncated: false,
            },
            CalendarOccurrenceDto {
                calendar: id,
                uid: "conge".into(),
                recurrence_id: None,
                title: "Congé".into(),
                location: "Maison".into(),
                start: "2026-12-03T00:00:00".into(),
                end: "2026-12-04T00:00:00".into(),
                all_day: true,
                truncated: false,
            },
        ]
    );

    // La même heure vue de New York : six heures plus tôt.
    let new_york = read_calendar_period(
        t.state(),
        day(2026, 12, 2),
        day(2026, 12, 3),
        "America/New_York".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let rdv = new_york
        .occurrences
        .iter()
        .find(|o| o.uid == "rdv")
        .unwrap_or_else(|| panic!("rdv"));
    assert_eq!(rdv.start, "2026-12-02T03:30:00");
}

#[tokio::test]
async fn recurring_occurrences_carry_their_recurrence_id() {
    let t = test_app().await;
    let calendar = this_computer(&t).await;
    store(
        &t,
        calendar,
        &series(
            "hebdo",
            paris(date(2026, 11, 2), 10, 0),
            Frequency::Weekly,
            RecurrenceEnd::Forever,
        ),
    )
    .await;
    let week = read_calendar_period(
        t.state(),
        day(2026, 11, 30),
        day(2026, 12, 7),
        "Europe/Paris".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(week.occurrences.len(), 1);
    let occurrence = &week.occurrences[0];
    assert_eq!(occurrence.start, "2026-11-30T10:00:00");
    assert_eq!(
        occurrence.recurrence_id,
        Some(EventTimeDto::Zoned {
            local: "2026-11-30T10:00:00".into(),
            zone: "Europe/Paris".into(),
        })
    );
}

#[tokio::test]
async fn period_inputs_are_revalidated() {
    let t = test_app().await;
    let read = |first: CivilDateDto, end: CivilDateDto, zone: &str| {
        read_calendar_period(t.state(), first, end, zone.to_owned())
    };
    let period = (ErrorCodeDto::InvalidInput, Some(FieldDto::Period));
    let zone = (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone));
    assert_eq!(
        code(read(day(2026, 13, 1), day(2026, 12, 7), "Europe/Paris").await),
        period
    );
    assert_eq!(
        code(read(day(2026, 12, 7), day(2026, 12, 1), "Europe/Paris").await),
        period
    );
    assert_eq!(
        code(read(day(2026, 1, 1), day(2027, 6, 1), "Europe/Paris").await),
        period
    );
    assert_eq!(
        code(read(day(2026, 12, 1), day(2026, 12, 8), "pas un fuseau").await),
        zone
    );
    assert_eq!(
        code(read(day(2026, 12, 1), day(2026, 12, 8), "Mars/Olympus").await),
        zone
    );
}

#[test]
fn period_refusals_name_their_field() {
    assert_eq!(
        period_error(PeriodError::UnknownZone).field,
        Some(FieldDto::TimeZone)
    );
    for e in [
        PeriodError::Empty,
        PeriodError::TooLong,
        PeriodError::OutOfRange,
    ] {
        let e = period_error(e);
        assert_eq!(
            (e.code, e.field),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Period))
        );
    }
}
