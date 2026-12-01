use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::Date;
use norelly_domain::ports::CalendarStore;
use norelly_test_support::calendar_store_contracts::{paris, series, single_event};

use super::*;
use crate::calendar::{ensure_primary_calendars, list_calendars};
use crate::ipc::{CalendarOwnerDto, ErrorCodeDto, PrimaryCalendarNamesDto};
use crate::test_app::{TestApp, test_app};

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).unwrap_or_else(|_| panic!("date"))
}

/// Agendas principaux créés ; identifiant de celui de cet ordinateur.
async fn this_computer(t: &TestApp) -> CalendarId {
    ensure_primary_calendars(
        t.state(),
        PrimaryCalendarNamesDto {
            this_computer: "Sur cet ordinateur".into(),
            account: "Agenda".into(),
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let id = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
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

/// Recherche `query` dans le fuseau de Paris.
async fn search(
    t: &TestApp,
    query: &str,
    after: Option<String>,
    limit: u32,
) -> Result<CalendarPlanningDto, IpcError> {
    search_calendar_events(t.state(), query.into(), "Europe/Paris".into(), after, limit).await
}

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

#[tokio::test]
async fn events_are_found_upcoming_first_then_past_page_by_page() {
    let t = test_app().await;
    let calendar = this_computer(&t).await;
    // « Événement <uid> » : titres des événements d'essai.
    store(
        &t,
        calendar,
        &single_event("futur@", paris(date(2090, 3, 2), 10, 0)),
    )
    .await;
    store(
        &t,
        calendar,
        &single_event("passe@", paris(date(2005, 3, 2), 10, 0)),
    )
    .await;
    store(
        &t,
        calendar,
        &single_event("autre@", paris(date(2090, 3, 3), 10, 0)),
    )
    .await;
    // « Série hebdo@ », chaque semaine depuis 2020 : sa prochaine
    // occurrence, à venir, avant 2090.
    store(
        &t,
        calendar,
        &series(
            "hebdo@",
            paris(date(2020, 1, 6), 9, 0),
            Frequency::Weekly,
            RecurrenceEnd::Forever,
        ),
    )
    .await;

    let first = search(&t, "evenement", None, 2)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let uids: Vec<&str> = first.occurrences.iter().map(|o| o.uid.as_str()).collect();
    assert_eq!(uids, vec!["futur@", "autre@"]);
    let futur = &first.occurrences[0];
    assert_eq!(futur.start, "2090-03-02T10:00:00", "heure de Paris");
    assert_eq!(futur.title, "Événement futur@");
    assert_eq!(futur.calendar, u32::try_from(calendar.get()).unwrap_or(0));
    let next = first
        .next
        .clone()
        .unwrap_or_else(|| panic!("page suivante"));
    let second = search(&t, "evenement", Some(next), 2)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let uids: Vec<&str> = second.occurrences.iter().map(|o| o.uid.as_str()).collect();
    assert_eq!(uids, vec!["passe@"]);
    assert_eq!(second.next, None);

    let series = search(&t, "serie hebdo", None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(series.occurrences.len(), 1, "une série, un résultat");
    let next_monday = &series.occurrences[0];
    assert!(
        next_monday.recurrence_id.is_some(),
        "occurrence d'une série"
    );
    assert!(next_monday.start.ends_with("T09:00:00"));
    assert!(next_monday.start.as_str() > "2026-11-30", "à venir");

    let none = search(&t, "introuvable", None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(none.occurrences.is_empty());
    assert_eq!(none.next, None);
}

#[tokio::test]
async fn search_inputs_are_revalidated() {
    let t = test_app().await;
    assert_eq!(
        code(search(&t, &"a".repeat(600), None, 10).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Query))
    );
    assert_eq!(
        code(search(&t, "budget", Some("0;x;0;1;a".into()), 10).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Cursor))
    );
    assert_eq!(
        code(
            search_calendar_events(t.state(), "budget".into(), "Mars/Olympus".into(), None, 10)
                .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
}
