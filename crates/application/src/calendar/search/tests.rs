use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::event::{Event, EventDuration, EventEnd, EventInput};
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput,
};
use norelly_domain::calendar::time::{Date, DateTime, Time};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::CalendarStore;
use norelly_test_support::calendar_contracts::{
    FakeRecurrenceExpander, FakeTimeZones, RecordingRecurrenceExpander,
};
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris};

use super::*;

fn day(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap_or_else(|e| panic!("{e}"))
}

fn utc(d: Date, h: u8) -> Instant {
    Instant::from_utc(DateTime::new(
        d,
        Time::new(h, 0, 0).unwrap_or_else(|e| panic!("{e}")),
    ))
}

fn zone() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"))
}

fn hour() -> Option<EventEnd> {
    Some(EventEnd::Duration(
        EventDuration::new(0, 3600).unwrap_or_else(|e| panic!("{e}")),
    ))
}

fn event(input: EventInput) -> Event {
    Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"))
}

fn object(master: Option<Event>, overrides: Vec<Event>) -> CalendarObject {
    CalendarObject::new(master, overrides).unwrap_or_else(|e| panic!("{e}"))
}

/// Événement d'une heure, le `d` à 10 h (Paris).
fn meeting(uid: &str, d: Date, title: &str) -> CalendarObject {
    let mut input = EventInput::new(uid, paris(d, 10, 0));
    input.end = hour();
    input.title = title.to_owned();
    object(Some(event(input)), vec![])
}

/// Série de fréquence `frequency` depuis le `d` à 9 h (Paris).
fn series(uid: &str, d: Date, title: &str, frequency: Frequency, end: RecurrenceEnd) -> EventInput {
    let mut input = EventInput::new(uid, paris(d, 9, 0));
    input.end = hour();
    input.title = title.to_owned();
    let mut rule = RecurrenceRuleInput::new(frequency);
    rule.end = end;
    input.rule = Some(RecurrenceRule::new(rule).unwrap_or_else(|e| panic!("{e}")));
    input
}

async fn calendar(store: &InMemoryCalendarStore) -> CalendarId {
    store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            true,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id
}

async fn put(store: &InMemoryCalendarStore, calendar: CalendarId, object: CalendarObject) {
    store
        .create_object(calendar, &object)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
}

fn query(raw: &str) -> EventQuery {
    EventQuery::parse(raw).unwrap_or_else(|e| panic!("{e}"))
}

/// (UID, début) des résultats, dans l'ordre rendu.
fn results(page: &EventSearchPage) -> Vec<(String, Instant)> {
    page.period
        .occurrences
        .iter()
        .map(|o| {
            (
                page.period.objects[o.object].object.uid().to_owned(),
                o.occurrence.start,
            )
        })
        .collect()
}

/// Instant du `d` à `h` h, heure de Paris en été (UTC+2).
fn summer(d: Date, h: u8) -> Instant {
    utc(d, h - 2)
}

/// Instant du `d` à `h` h, heure de Paris en hiver (UTC+1).
fn winter(d: Date, h: u8) -> Instant {
    utc(d, h - 1)
}

#[tokio::test]
async fn declined_invitations_are_not_found() -> Result<(), StoreError> {
    use norelly_domain::address::EmailAddress;
    use norelly_domain::calendar::itip::{Attendee, Organizer, ReceivedInvitation};
    use norelly_domain::calendar::reply::{Response, answer};
    let store = InMemoryCalendarStore::default();
    let agenda = calendar(&store).await;
    let address = |raw: &str| EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    let invited = |uid: &str, response: Response| {
        let mut input = EventInput::new(uid, paris(day(2025, 6, 20), 10, 0));
        input.end = hour();
        input.title = "Atelier".to_owned();
        input.organizer = Some(Organizer::new(address("alice@example.com")));
        input.attendees = vec![Attendee::new(address("bob@example.org"))];
        let received = event(input).received(
            ReceivedInvitation {
                invited_as: Some(address("bob@example.org")),
            },
            None,
        );
        answer(&object(Some(received), vec![]), response).unwrap_or_else(|e| panic!("{e}"))
    };
    put(&store, agenda, invited("refusee@", Response::Decline)).await;
    put(&store, agenda, invited("acceptee@", Response::Accept)).await;
    let page = SearchEvents {
        index: &store,
        expander: &FakeRecurrenceExpander::default(),
    }
    .execute(
        &query("atelier"),
        EventSearchStart::First(utc(day(2025, 6, 11), 10)),
        EventSearchPageSize::new(50),
        &zone(),
    )
    .await?;
    assert_eq!(
        results(&page),
        vec![("acceptee@".to_owned(), summer(day(2025, 6, 20), 10))]
    );
    Ok(())
}

#[tokio::test]
async fn results_come_upcoming_first_then_past_one_per_series() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let agenda = calendar(&store).await;
    // Mercredi 11 juin 2025, midi.
    let now = utc(day(2025, 6, 11), 10);
    put(&store, agenda, meeting("loin@", day(2027, 1, 5), "Atelier")).await;
    put(
        &store,
        agenda,
        meeting("proche@", day(2025, 6, 20), "Atelier"),
    )
    .await;
    put(
        &store,
        agenda,
        meeting("hier@", day(2025, 6, 10), "Atelier"),
    )
    .await;
    put(
        &store,
        agenda,
        meeting("ancien@", day(2019, 2, 1), "Atelier"),
    )
    .await;
    put(
        &store,
        agenda,
        meeting("autre@", day(2025, 6, 12), "Concert"),
    )
    .await;
    // Chaque lundi depuis 2020 : la prochaine occurrence, le 16 juin.
    put(
        &store,
        agenda,
        object(
            Some(event(series(
                "lundi@",
                day(2020, 1, 6),
                "Atelier du lundi",
                Frequency::Weekly,
                RecurrenceEnd::Forever,
            ))),
            vec![],
        ),
    )
    .await;
    // Trois lundis de mai 2025, finis : la dernière occurrence, le 19 mai.
    put(
        &store,
        agenda,
        object(
            Some(event(series(
                "mai@",
                day(2025, 5, 5),
                "Atelier de mai",
                Frequency::Weekly,
                RecurrenceEnd::Count(3),
            ))),
            vec![],
        ),
    )
    .await;
    // Série quotidienne dont l'occurrence de demain est déplacée à 15 h.
    let moved = {
        let mut later = EventInput::new("deplace@", paris(day(2025, 6, 12), 15, 0));
        later.end = hour();
        later.recurrence_id = Some(paris(day(2025, 6, 12), 9, 0));
        later.title = "Atelier déplacé".to_owned();
        object(
            Some(event(series(
                "deplace@",
                day(2025, 6, 1),
                "Atelier quotidien",
                Frequency::Daily,
                RecurrenceEnd::Count(30),
            ))),
            vec![event(later)],
        )
    };
    put(&store, agenda, moved).await;

    let expander = FakeRecurrenceExpander::default();
    let search = SearchEvents {
        index: &store,
        expander: &expander,
    };
    let page = search
        .execute(
            &query("atelier"),
            EventSearchStart::First(now),
            EventSearchPageSize::new(50),
            &zone(),
        )
        .await?;
    let s = |uid: &str, at: Instant| (uid.to_owned(), at);
    assert_eq!(
        results(&page),
        vec![
            s("deplace@", summer(day(2025, 6, 12), 15)),
            s("lundi@", summer(day(2025, 6, 16), 9)),
            s("proche@", summer(day(2025, 6, 20), 10)),
            s("loin@", winter(day(2027, 1, 5), 10)),
            s("hier@", summer(day(2025, 6, 10), 10)),
            s("mai@", summer(day(2025, 5, 19), 9)),
            s("ancien@", winter(day(2019, 2, 1), 10)),
        ]
    );
    assert_eq!(page.next, None);
    assert!(page.period.failed.is_empty());
    assert!(page.period.truncated.is_empty());
    Ok(())
}

#[tokio::test]
async fn ongoing_occurrence_comes_first() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let agenda = calendar(&store).await;
    put(
        &store,
        agenda,
        meeting("en-cours@", day(2025, 6, 11), "Atelier"),
    )
    .await;
    put(
        &store,
        agenda,
        meeting("ensuite@", day(2025, 6, 12), "Atelier"),
    )
    .await;
    let expander = FakeRecurrenceExpander::default();
    // 10 h 30 à Paris : l'atelier de 10 h est en cours.
    let now = Instant::from_unix_seconds(summer(day(2025, 6, 11), 10).unix_seconds() + 1800)
        .unwrap_or_else(|e| panic!("{e}"));
    let page = SearchEvents {
        index: &store,
        expander: &expander,
    }
    .execute(
        &query("atelier"),
        EventSearchStart::First(now),
        EventSearchPageSize::new(10),
        &zone(),
    )
    .await?;
    let uids: Vec<String> = results(&page).into_iter().map(|(u, _)| u).collect();
    assert_eq!(uids, vec!["en-cours@", "ensuite@"]);
    Ok(())
}

#[tokio::test]
async fn pages_follow_the_cursor_and_report_failures_once() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let agenda = calendar(&store).await;
    let now = utc(day(2025, 6, 11), 10);
    for n in 1..=5 {
        put(
            &store,
            agenda,
            meeting(&format!("j{n}@"), day(2025, 7, n), "Réunion"),
        )
        .await;
    }
    // Règle mensuelle : refusée par le faux développement.
    put(
        &store,
        agenda,
        object(
            Some(event(series(
                "mensuel@",
                day(2025, 1, 1),
                "Réunion mensuelle",
                Frequency::Monthly,
                RecurrenceEnd::Forever,
            ))),
            vec![],
        ),
    )
    .await;
    let expander = FakeRecurrenceExpander::default();
    let search = SearchEvents {
        index: &store,
        expander: &expander,
    };
    let (wanted, paris_zone) = (query("reunion"), zone());
    let read = |start: EventSearchStart| {
        search.execute(&wanted, start, EventSearchPageSize::new(2), &paris_zone)
    };
    let uids = |page: &EventSearchPage| -> Vec<String> {
        results(page).into_iter().map(|(u, _)| u).collect()
    };
    let failed = |page: &EventSearchPage| -> Vec<String> {
        page.period
            .failed
            .iter()
            .map(|&rank| page.period.objects[rank].object.uid().to_owned())
            .collect()
    };

    let first = read(EventSearchStart::First(now)).await?;
    assert_eq!(uids(&first), vec!["j1@", "j2@"]);
    assert_eq!(failed(&first), vec!["mensuel@"]);
    let cursor = first
        .next
        .clone()
        .unwrap_or_else(|| panic!("page suivante"));
    assert_eq!(cursor.now, now, "l'instant de la première page est gardé");
    let second = read(EventSearchStart::After(cursor)).await?;
    assert_eq!(uids(&second), vec!["j3@", "j4@"]);
    assert_eq!(failed(&second), Vec::<String>::new(), "signalé une fois");
    let third = read(EventSearchStart::After(
        second.next.unwrap_or_else(|| panic!("page suivante")),
    ))
    .await?;
    assert_eq!(uids(&third), vec!["j5@"]);
    assert_eq!(third.next, None);
    Ok(())
}

#[tokio::test]
async fn empty_query_finds_nothing() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let agenda = calendar(&store).await;
    put(&store, agenda, meeting("a@", day(2025, 7, 1), "Réunion")).await;
    let expander = FakeRecurrenceExpander::default();
    let page = SearchEvents {
        index: &store,
        expander: &expander,
    }
    .execute(
        &query("  "),
        EventSearchStart::First(utc(day(2025, 6, 1), 0)),
        EventSearchPageSize::new(10),
        &zone(),
    )
    .await?;
    assert_eq!(page, EventSearchPage::default());
    Ok(())
}

#[tokio::test]
async fn a_series_of_unbounded_cost_is_failed_without_expansion() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let agenda = calendar(&store).await;
    let now = utc(day(2025, 6, 11), 10);
    put(
        &store,
        agenda,
        meeting("proche@", day(2025, 6, 20), "Atelier"),
    )
    .await;
    // Chaque seconde de 61 en 61, filtrée à 23:59:59 : 3,6 s de calcul
    // réel depuis l'an 1, un coût que le domaine ne borne pas.
    let mut hostile = series(
        "infinie@",
        day(2025, 6, 1),
        "Atelier infini",
        Frequency::Secondly,
        RecurrenceEnd::Forever,
    );
    let mut rule = RecurrenceRuleInput::new(Frequency::Secondly);
    rule.interval = 61;
    rule.by_hour = vec![23];
    rule.by_minute = vec![59];
    rule.by_second = vec![59];
    hostile.rule = Some(RecurrenceRule::new(rule).unwrap_or_else(|e| panic!("{e}")));
    put(&store, agenda, object(Some(event(hostile)), vec![])).await;

    let expander = RecordingRecurrenceExpander::default();
    let page = SearchEvents {
        index: &store,
        expander: &expander,
    }
    .execute(
        &query("atelier"),
        EventSearchStart::First(now),
        EventSearchPageSize::new(50),
        &zone(),
    )
    .await?;

    let computed = expander.uids();
    assert!(!computed.is_empty());
    assert!(computed.iter().all(|uid| uid == "proche@"), "{computed:?}");
    let here = std::thread::current().id();
    assert!(expander.threads().iter().all(|t| *t != here));
    let failed: Vec<&str> = page
        .period
        .failed
        .iter()
        .map(|&rank| page.period.objects[rank].object.uid())
        .collect();
    assert_eq!(failed, vec!["infinie@"]);
    assert_eq!(results(&page).len(), 1);
    Ok(())
}
