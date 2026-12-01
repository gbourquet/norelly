use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{
    Calendar, CalendarError, CalendarId, CalendarOwner, primary_calendar,
};
use norelly_domain::calendar::event::{Event, EventDuration, EventEnd, EventInput, EventTime};
use norelly_domain::calendar::expansion::ExpansionRange;
use norelly_domain::calendar::itip::ReceivedInvitation;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::period::PeriodError;
use norelly_domain::calendar::planning::{PlanningPageSize, PlanningStart};
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput,
};
use norelly_domain::calendar::reply::{Response, answer};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::labels::LabelColor;
use norelly_test_support::calendar_contracts::sample_invitation;
use norelly_test_support::calendar_contracts::{
    FakeRecurrenceExpander, FakeTimeZones, RecordingRecurrenceExpander,
};
use norelly_test_support::calendar_store_contracts::{
    InMemoryCalendarStore, paris, series, single_event,
};
use norelly_test_support::contracts::{InMemoryAccountRepository, sample_account};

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

fn range(start: Instant, end: Instant) -> ExpansionRange {
    ExpansionRange::new(start, end).unwrap_or_else(|e| panic!("{e}"))
}

fn paris_zone() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"))
}

fn name(raw: &str) -> CalendarName {
    CalendarName::new(raw).unwrap_or_else(|e| panic!("{e}"))
}

async fn calendar(store: &InMemoryCalendarStore, raw: &str, visible: bool) -> CalendarId {
    let created = store
        .create_calendar(
            &Calendar {
                name: name(raw),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible,
                owner: CalendarOwner::ThisComputer,
            },
            false,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    created.id
}

async fn put(store: &InMemoryCalendarStore, calendar: CalendarId, object: CalendarObject) {
    store
        .create_object(calendar, &object)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
}

/// (UID, début) des occurrences, dans l'ordre rendu.
fn starts(period: &Period) -> Vec<(&str, Instant)> {
    period
        .occurrences
        .iter()
        .map(|o| (period.objects[o.object].object.uid(), o.occurrence.start))
        .collect()
}

#[tokio::test]
async fn read_period_expands_and_sorts_occurrences() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail", true).await;
    let home = calendar(&store, "Maison", true).await;
    let hidden = calendar(&store, "Masqué", false).await;
    // Le lundi à 10 h (Paris), sans fin.
    put(
        &store,
        work,
        series(
            "lundi@",
            paris(day(2025, 6, 2), 10, 0),
            Frequency::Weekly,
            RecurrenceEnd::Forever,
        ),
    )
    .await;
    put(
        &store,
        home,
        single_event("rdv@", paris(day(2025, 6, 9), 9, 0)),
    )
    .await;
    put(
        &store,
        home,
        single_event("vendredi@", paris(day(2025, 6, 13), 9, 0)),
    )
    .await;
    put(
        &store,
        hidden,
        single_event("cache@", paris(day(2025, 6, 10), 9, 0)),
    )
    .await;
    put(
        &store,
        home,
        single_event("apres@", paris(day(2025, 6, 30), 9, 0)),
    )
    .await;
    // Série de mai : lue (sa plage recoupe la semaine) mais sans
    // occurrence.
    put(
        &store,
        home,
        series(
            "mai@",
            paris(day(2025, 5, 26), 9, 0),
            Frequency::Daily,
            RecurrenceEnd::Count(14),
        ),
    )
    .await;

    let period = ReadPeriod {
        query: &store,
        expander: &FakeRecurrenceExpander::default(),
    }
    .execute(
        range(utc(day(2025, 6, 9), 0), utc(day(2025, 6, 16), 0)),
        &paris_zone(),
    )
    .await?;
    assert_eq!(
        starts(&period),
        vec![
            ("rdv@", utc(day(2025, 6, 9), 7)),
            ("lundi@", utc(day(2025, 6, 9), 8)),
            ("vendredi@", utc(day(2025, 6, 13), 7)),
        ]
    );
    let of = |uid: &str| {
        period
            .occurrences
            .iter()
            .find(|o| period.objects[o.object].object.uid() == uid)
            .map(|o| period.objects[o.object].calendar)
    };
    assert_eq!(of("lundi@"), Some(work));
    assert_eq!(of("rdv@"), Some(home));
    assert!(period.truncated.is_empty());
    assert!(period.failed.is_empty());
    Ok(())
}

#[tokio::test]
async fn read_period_orders_equal_starts_by_end_then_calendar() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let first = calendar(&store, "A", true).await;
    let second = calendar(&store, "B", true).await;
    let at = || paris(day(2025, 6, 10), 9, 0);
    put(&store, second, single_event("b@", at())).await;
    put(&store, first, single_event("c@", at())).await;
    let short = {
        let mut input = EventInput::new("a@", at());
        input.end = Some(EventEnd::Duration(
            EventDuration::new(0, 60).unwrap_or_else(|e| panic!("{e}")),
        ));
        CalendarObject::single(Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}")))
            .unwrap_or_else(|e| panic!("{e}"))
    };
    put(&store, second, short).await;
    let period = ReadPeriod {
        query: &store,
        expander: &FakeRecurrenceExpander::default(),
    }
    .execute(
        range(utc(day(2025, 6, 9), 0), utc(day(2025, 6, 16), 0)),
        &paris_zone(),
    )
    .await?;
    let uids: Vec<&str> = starts(&period).into_iter().map(|(uid, _)| uid).collect();
    assert_eq!(uids, vec!["a@", "c@", "b@"]);
    Ok(())
}

#[tokio::test]
async fn read_period_reports_failed_and_truncated_objects() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let home = calendar(&store, "Maison", true).await;
    // Le faux développement ne sait pas faire le mensuel.
    put(
        &store,
        home,
        series(
            "mensuel@",
            paris(day(2025, 6, 2), 10, 0),
            Frequency::Monthly,
            RecurrenceEnd::Forever,
        ),
    )
    .await;
    // Quotidienne avec 1000 dates ajoutées toutes les six heures : plus
    // de 1000 occurrences sur la période.
    let crowded = {
        let mut input = EventInput::new("foule@", paris(day(2025, 1, 1), 10, 0));
        input.rule = Some(
            RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily))
                .unwrap_or_else(|e| panic!("{e}")),
        );
        input.rdates = (0..1000)
            .map(|i| {
                let local = DateTime::new(
                    day(2025, 1, 1),
                    Time::new(12, 0, 0).unwrap_or_else(|e| panic!("{e}")),
                )
                .add_seconds(i64::from(i) * 21_600)
                .unwrap_or_else(|| panic!("date"));
                EventTime::Zoned {
                    local,
                    zone: paris_zone(),
                }
            })
            .collect();
        CalendarObject::single(Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}")))
            .unwrap_or_else(|e| panic!("{e}"))
    };
    put(&store, home, crowded).await;
    put(
        &store,
        home,
        single_event("simple@", paris(day(2025, 6, 10), 9, 0)),
    )
    .await;

    let period = ReadPeriod {
        query: &store,
        expander: &FakeRecurrenceExpander::default(),
    }
    .execute(
        range(utc(day(2025, 1, 1), 0), utc(day(2026, 2, 1), 0)),
        &paris_zone(),
    )
    .await?;
    let uid = |rank: &usize| period.objects[*rank].object.uid();
    assert_eq!(
        period.failed.iter().map(uid).collect::<Vec<_>>(),
        vec!["mensuel@"]
    );
    assert_eq!(
        period.truncated.iter().map(uid).collect::<Vec<_>>(),
        vec!["foule@"]
    );
    let count = |wanted: &str| {
        period
            .occurrences
            .iter()
            .filter(|o| period.objects[o.object].object.uid() == wanted)
            .count()
    };
    assert_eq!(count("foule@"), 1000);
    assert_eq!(count("simple@"), 1);
    assert_eq!(count("mensuel@"), 0);
    Ok(())
}

/// UID des occurrences d'une page, dans l'ordre rendu.
fn page_uids(page: &PlanningPage) -> Vec<&str> {
    page.period
        .occurrences
        .iter()
        .map(|o| page.period.objects[o.object].object.uid())
        .collect()
}

#[tokio::test]
async fn read_planning_pages_through_weeks_in_order() -> Result<(), PlanningFailure> {
    let store = InMemoryCalendarStore::default();
    let home = calendar(&store, "Maison", true).await;
    let hidden = calendar(&store, "Masqué", false).await;
    // Le lundi à 10 h (Paris), sans fin ; un rendez-vous déjà passé, un
    // autre dans deux mois, un dans un agenda masqué.
    put(
        &store,
        home,
        series(
            "lundi@",
            paris(day(2025, 6, 2), 10, 0),
            Frequency::Weekly,
            RecurrenceEnd::Forever,
        ),
    )
    .await;
    put(
        &store,
        home,
        single_event("passe@", paris(day(2025, 6, 1), 9, 0)),
    )
    .await;
    put(
        &store,
        home,
        single_event("juillet@", paris(day(2025, 7, 30), 9, 0)),
    )
    .await;
    put(
        &store,
        hidden,
        single_event("cache@", paris(day(2025, 6, 3), 9, 0)),
    )
    .await;

    let read = ReadPlanning {
        query: &store,
        expander: &FakeRecurrenceExpander::default(),
        zones: &FakeTimeZones,
    };
    let first = read
        .execute(
            PlanningStart::From(day(2025, 6, 2)),
            PlanningPageSize::new(3),
            &paris_zone(),
        )
        .await?;
    assert_eq!(page_uids(&first), vec!["lundi@", "lundi@", "lundi@"]);
    let starts: Vec<Instant> = first
        .period
        .occurrences
        .iter()
        .map(|o| o.occurrence.start)
        .collect();
    // Lundis 2, 9 et 16 juin à 10 h de Paris (8 h UTC).
    assert_eq!(
        starts,
        vec![
            utc(day(2025, 6, 2), 8),
            utc(day(2025, 6, 9), 8),
            utc(day(2025, 6, 16), 8)
        ]
    );
    let cursor = first
        .next
        .unwrap_or_else(|| panic!("page suivante attendue"));

    let mut seen: Vec<(String, Instant)> = Vec::new();
    let mut next = Some(cursor);
    while let Some(cursor) = next.take() {
        let page = read
            .execute(
                PlanningStart::After(cursor),
                PlanningPageSize::new(3),
                &paris_zone(),
            )
            .await?;
        seen.extend(page.period.occurrences.iter().map(|o| {
            (
                page.period.objects[o.object].object.uid().to_owned(),
                o.occurrence.start,
            )
        }));
        if seen.len() >= 8 {
            break;
        }
        next = page.next;
    }
    let uids: Vec<&str> = seen.iter().take(8).map(|(uid, _)| uid.as_str()).collect();
    // 23 et 30 juin, 7, 14, 21, 28 juillet, le 30 juillet, 4 août.
    assert_eq!(
        uids,
        vec![
            "lundi@", "lundi@", "lundi@", "lundi@", "lundi@", "lundi@", "juillet@", "lundi@"
        ]
    );
    Ok(())
}

#[tokio::test]
async fn read_planning_ends_after_a_year_without_events() -> Result<(), PlanningFailure> {
    let store = InMemoryCalendarStore::default();
    let home = calendar(&store, "Maison", true).await;
    put(
        &store,
        home,
        single_event("demain@", paris(day(2025, 6, 3), 9, 0)),
    )
    .await;
    let read = ReadPlanning {
        query: &store,
        expander: &FakeRecurrenceExpander::default(),
        zones: &FakeTimeZones,
    };
    let page = read
        .execute(
            PlanningStart::From(day(2025, 6, 2)),
            PlanningPageSize::new(10),
            &paris_zone(),
        )
        .await?;
    assert_eq!(page_uids(&page), vec!["demain@"]);
    let next = page.next.unwrap_or_else(|| panic!("suite possible"));
    let page = read
        .execute(
            PlanningStart::After(next),
            PlanningPageSize::new(10),
            &paris_zone(),
        )
        .await?;
    assert!(page.period.occurrences.is_empty());
    assert_eq!(page.next, None);
    Ok(())
}

#[tokio::test]
async fn read_planning_reports_a_failed_series_once() -> Result<(), PlanningFailure> {
    let store = InMemoryCalendarStore::default();
    let home = calendar(&store, "Maison", true).await;
    // Le faux développement ne sait pas faire le mensuel : en échec dans
    // chaque fenêtre lue.
    put(
        &store,
        home,
        series(
            "mensuel@",
            paris(day(2025, 6, 2), 10, 0),
            Frequency::Monthly,
            RecurrenceEnd::Forever,
        ),
    )
    .await;
    let page = ReadPlanning {
        query: &store,
        expander: &FakeRecurrenceExpander::default(),
        zones: &FakeTimeZones,
    }
    .execute(
        PlanningStart::From(day(2025, 6, 2)),
        PlanningPageSize::new(10),
        &paris_zone(),
    )
    .await?;
    let failed: Vec<&str> = page
        .period
        .failed
        .iter()
        .map(|&rank| page.period.objects[rank].object.uid())
        .collect();
    assert_eq!(failed, vec!["mensuel@"]);
    Ok(())
}

#[tokio::test]
async fn read_planning_refuses_an_unknown_zone() {
    let store = InMemoryCalendarStore::default();
    let mars = TimeZoneId::new("Mars/Olympus").unwrap_or_else(|e| panic!("{e}"));
    let result = ReadPlanning {
        query: &store,
        expander: &FakeRecurrenceExpander::default(),
        zones: &FakeTimeZones,
    }
    .execute(
        PlanningStart::From(day(2025, 6, 2)),
        PlanningPageSize::new(10),
        &mars,
    )
    .await;
    assert_eq!(
        result.err(),
        Some(PlanningFailure::Period(PeriodError::UnknownZone))
    );
}

#[tokio::test]
async fn primary_calendars_are_created_once() -> Result<(), CalendarFailure> {
    let accounts = InMemoryAccountRepository::default();
    let one = accounts
        .insert(&sample_account("alice@example.com", false))
        .await?
        .id();
    let two = accounts
        .insert(&sample_account("bob@example.com", false))
        .await?
        .id();
    let store = InMemoryCalendarStore::default();
    let names = PrimaryCalendarNames {
        this_computer: name("Sur cet ordinateur"),
        account: name("Agenda"),
    };
    let ensure = EnsurePrimaryCalendars {
        accounts: &accounts,
        store: &store,
    };
    let created = ensure.execute(&names).await?;
    let expected = |owner, raw: &str| primary_calendar(owner, name(raw));
    assert_eq!(
        created
            .iter()
            .map(|s| s.calendar.clone())
            .collect::<Vec<_>>(),
        vec![
            expected(CalendarOwner::ThisComputer, "Sur cet ordinateur"),
            expected(CalendarOwner::Account(one), "Agenda"),
            expected(CalendarOwner::Account(two), "Agenda"),
        ]
    );
    assert!(created.iter().all(|s| s.primary));
    // Une seconde fois : rien de plus.
    assert_eq!(ensure.execute(&names).await?, vec![]);
    assert_eq!(store.calendars().await?.len(), 3);

    // Un compte ajouté reçoit le sien.
    let three = accounts
        .insert(&sample_account("carol@example.com", false))
        .await?
        .id();
    let added = ensure.execute(&names).await?;
    assert_eq!(
        added.iter().map(|s| s.calendar.owner).collect::<Vec<_>>(),
        vec![CalendarOwner::Account(three)]
    );
    Ok(())
}

fn blue() -> LabelColor {
    LabelColor::new(0x33, 0x66, 0xcc)
}

#[tokio::test]
async fn a_calendar_is_created_for_an_owner_shown_and_not_primary() -> Result<(), CalendarFailure> {
    let accounts = InMemoryAccountRepository::default();
    let alice = accounts
        .insert(&sample_account("alice@example.com", false))
        .await?
        .id();
    let store = InMemoryCalendarStore::default();
    let create = CreateCalendar {
        accounts: &accounts,
        store: &store,
    };
    let owner = CalendarOwner::Account(alice);
    let created = create.execute(owner, name("Travail"), blue()).await?;
    assert_eq!(
        created.calendar,
        Calendar {
            name: name("Travail"),
            color: blue(),
            visible: true,
            owner,
        }
    );
    assert!(!created.primary);
    let local = create
        .execute(CalendarOwner::ThisComputer, name("Travail"), blue())
        .await?;
    assert_eq!(local.calendar.owner, CalendarOwner::ThisComputer);
    assert_eq!(store.calendars().await?.len(), 2);

    // Même nom chez le même propriétaire, à la casse près : refusé.
    assert_eq!(
        create.execute(owner, name("TRAVAIL"), blue()).await,
        Err(CalendarFailure::Calendar(CalendarError::NameTaken))
    );
    // Compte inconnu : refusé, rien créé.
    let gone = AccountId::new(99).unwrap_or_else(|_| panic!("id"));
    assert_eq!(
        create
            .execute(CalendarOwner::Account(gone), name("Perso"), blue())
            .await,
        Err(CalendarFailure::UnknownOwner)
    );
    assert_eq!(store.calendars().await?.len(), 2);
    Ok(())
}

async fn stored_calendar(store: &InMemoryCalendarStore, id: CalendarId) -> Calendar {
    store
        .calendars()
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|s| s.stored.id == id)
        .unwrap_or_else(|| panic!("agenda"))
        .stored
        .calendar
}

#[tokio::test]
async fn a_calendar_is_renamed_colored_hidden_then_shown() -> Result<(), CalendarFailure> {
    let store = InMemoryCalendarStore::default();
    let family = calendar(&store, "Famille", true).await;
    let sport = calendar(&store, "Sport", true).await;
    let manage = ManageCalendar { store: &store };

    manage.rename(family, name("famille")).await?;
    assert_eq!(
        manage.rename(sport, name("FAMILLE")).await,
        Err(CalendarFailure::Calendar(CalendarError::NameTaken))
    );
    manage.set_color(family, LabelColor::new(1, 2, 3)).await?;
    manage.set_visible(family, false).await?;
    let changed = stored_calendar(&store, family).await;
    assert_eq!(changed.name, name("famille"));
    assert_eq!(changed.color, LabelColor::new(1, 2, 3));
    assert!(!changed.visible);
    manage.set_visible(family, true).await?;
    assert!(stored_calendar(&store, family).await.visible);
    assert_eq!(stored_calendar(&store, sport).await.name, name("Sport"));

    let unknown = CalendarId::new(99).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        manage.rename(unknown, name("X")).await,
        Err(CalendarFailure::Store(CalendarStoreError::UnknownCalendar))
    );
    Ok(())
}

#[tokio::test]
async fn deleting_a_calendar_counts_its_events_and_spares_a_primary() -> Result<(), CalendarFailure>
{
    let store = InMemoryCalendarStore::default();
    let primary = store
        .create_calendar(
            &primary_calendar(CalendarOwner::ThisComputer, name("Sur cet ordinateur")),
            true,
        )
        .await?
        .id;
    let family = calendar(&store, "Famille", true).await;
    put(
        &store,
        family,
        single_event("a@", paris(day(2026, 3, 2), 9, 0)),
    )
    .await;
    put(
        &store,
        family,
        single_event("b@", paris(day(2026, 3, 3), 9, 0)),
    )
    .await;
    let manage = ManageCalendar { store: &store };

    assert_eq!(manage.object_count(family).await?, 2);
    assert_eq!(
        manage.delete(primary).await,
        Err(CalendarFailure::Store(CalendarStoreError::PrimaryCalendar))
    );
    assert_eq!(manage.delete(family).await?, 2);
    assert_eq!(store.calendars().await?.len(), 1, "le principal reste");
    assert_eq!(
        manage.object_count(family).await,
        Err(CalendarFailure::Store(CalendarStoreError::UnknownCalendar))
    );
    assert_eq!(
        manage.delete(family).await,
        Err(CalendarFailure::Store(CalendarStoreError::UnknownCalendar))
    );
    Ok(())
}

/// Série `uid` d'une heure depuis `start`, de règle `rule`.
fn ruled(uid: &str, start: EventTime, rule: RecurrenceRuleInput) -> CalendarObject {
    let mut input = EventInput::new(uid, start);
    input.end = Some(EventEnd::Duration(
        EventDuration::new(0, 3600).unwrap_or_else(|e| panic!("{e}")),
    ));
    input.rule = Some(RecurrenceRule::new(rule).unwrap_or_else(|e| panic!("{e}")));
    let event = Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"));
    CalendarObject::new(Some(event), Vec::new()).unwrap_or_else(|e| panic!("{e}"))
}

/// Chaque seconde, de 61 en 61, filtrée à 23:59:59 : 3,6 s de calcul réel
/// depuis l'an 1, un coût que le domaine ne borne pas.
fn unbounded(uid: &str) -> CalendarObject {
    let mut rule = RecurrenceRuleInput::new(Frequency::Secondly);
    rule.interval = 61;
    rule.by_hour = vec![23];
    rule.by_minute = vec![59];
    rule.by_second = vec![59];
    ruled(uid, paris(day(2025, 6, 1), 0, 0), rule)
}

/// Un lundi tous les sept jours : un lundi manqué n'est jamais rattrapé,
/// le calcul réel peut chercher cent mille périodes vides (environ un
/// million de pas, le vingtième du budget). Le faux la refuse sans calcul
/// : seuls comptent les calculs demandés.
fn costly(uid: &str) -> CalendarObject {
    let mut rule = RecurrenceRuleInput::new(Frequency::Daily);
    rule.interval = 7;
    rule.by_day = vec![norelly_domain::calendar::recurrence::WeekdayNum::every(
        norelly_domain::calendar::time::Weekday::Monday,
    )];
    ruled(uid, paris(day(2025, 6, 2), 9, 0), rule)
}

#[tokio::test]
async fn read_period_does_not_expand_an_unbounded_series() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let home = calendar(&store, "Maison", true).await;
    put(&store, home, unbounded("infinie@")).await;
    put(
        &store,
        home,
        single_event("rdv@", paris(day(2025, 6, 10), 9, 0)),
    )
    .await;
    let expander = RecordingRecurrenceExpander::default();
    let period = ReadPeriod {
        query: &store,
        expander: &expander,
    }
    .execute(
        range(utc(day(2025, 6, 9), 0), utc(day(2025, 6, 16), 0)),
        &paris_zone(),
    )
    .await?;

    assert_eq!(expander.uids(), vec!["rdv@".to_owned()]);
    let failed: Vec<&str> = period
        .failed
        .iter()
        .map(|&rank| period.objects[rank].object.uid())
        .collect();
    assert_eq!(failed, vec!["infinie@"]);
    assert_eq!(starts(&period).len(), 1);
    Ok(())
}

#[tokio::test]
async fn read_period_stops_at_the_pass_budget() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let home = calendar(&store, "Maison", true).await;
    let total = 30;
    for n in 0..total {
        put(&store, home, costly(&format!("lundi-{n:02}@"))).await;
    }
    put(
        &store,
        home,
        single_event("rdv@", paris(day(2025, 6, 10), 9, 0)),
    )
    .await;
    let week = range(utc(day(2025, 6, 9), 0), utc(day(2025, 6, 16), 0));
    let each = norelly_domain::calendar::cost::expansion_cost(&costly("x@"), week);
    let fits = usize::try_from((norelly_domain::calendar::cost::MAX_EXPANSION_COST - 2000) / each)
        .unwrap_or(0);
    assert!(fits < total, "{each}");
    let expander = RecordingRecurrenceExpander::default();
    let period = ReadPeriod {
        query: &store,
        expander: &expander,
    }
    .execute(week, &paris_zone())
    .await?;

    // L'événement simple d'abord (le moins coûteux), puis les séries tant
    // que le budget les couvre ; les autres en échec, sans calcul.
    let computed = expander.uids();
    assert!(computed.iter().any(|uid| uid == "rdv@"));
    assert_eq!(computed.len(), fits + 1);
    let failed: Vec<&str> = period
        .failed
        .iter()
        .map(|&rank| period.objects[rank].object.uid())
        .collect();
    for entry in &period.objects {
        let uid = entry.object.uid();
        assert!(
            computed.iter().any(|c| c == uid) || failed.contains(&uid),
            "{uid} ni calculé ni en échec"
        );
    }
    Ok(())
}

#[tokio::test]
async fn read_period_expands_off_the_async_runtime() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let home = calendar(&store, "Maison", true).await;
    put(
        &store,
        home,
        single_event("rdv@", paris(day(2025, 6, 10), 9, 0)),
    )
    .await;
    let expander = RecordingRecurrenceExpander::default();
    ReadPeriod {
        query: &store,
        expander: &expander,
    }
    .execute(
        range(utc(day(2025, 6, 9), 0), utc(day(2025, 6, 16), 0)),
        &paris_zone(),
    )
    .await?;

    let here = std::thread::current().id();
    assert!(!expander.threads().is_empty());
    assert!(expander.threads().iter().all(|thread| *thread != here));
    Ok(())
}

#[tokio::test]
async fn read_planning_shares_one_budget_across_its_windows() -> Result<(), PlanningFailure> {
    let store = InMemoryCalendarStore::default();
    let home = calendar(&store, "Maison", true).await;
    for n in 0..4 {
        put(&store, home, costly(&format!("lundi-{n}@"))).await;
    }
    let expander = RecordingRecurrenceExpander::default();
    let page = ReadPlanning {
        query: &store,
        expander: &expander,
        zones: &FakeTimeZones,
    }
    .execute(
        PlanningStart::From(day(2025, 6, 2)),
        PlanningPageSize::new(200),
        &paris_zone(),
    )
    .await?;

    // Quatre séries sur douze fenêtres dépassent le budget d'une page :
    // les dernières fenêtres les signalent en échec, sans calcul.
    let window = range(utc(day(2025, 6, 2), 0), utc(day(2025, 7, 3), 0));
    let each = norelly_domain::calendar::cost::expansion_cost(&costly("x@"), window);
    let fits = norelly_domain::calendar::cost::MAX_EXPANSION_COST / each;
    assert!(fits < 4 * 12, "{each}");
    let computed = u64::try_from(expander.uids().len()).unwrap_or(u64::MAX);
    assert!(computed <= fits + 4, "{computed} calculs pour {fits}");
    assert!(!page.period.failed.is_empty());
    Ok(())
}

/// Invitation reçue par Bob (lundi 2 juin 2025, 10 h à Paris), avec sa
/// réponse `response` (`None` : en attente).
pub(crate) fn invitation(response: Option<Response>) -> CalendarObject {
    let decoded = sample_invitation();
    let received = decoded.objects[0]
        .master()
        .unwrap_or_else(|| panic!("série"))
        .received(
            ReceivedInvitation {
                invited_as: EmailAddress::parse("bob@example.org").ok(),
            },
            None,
        );
    let object = CalendarObject::single(received).unwrap_or_else(|e| panic!("{e}"));
    match response {
        Some(response) => answer(&object, response).unwrap_or_else(|e| panic!("{e}")),
        None => object,
    }
}

#[tokio::test]
async fn read_period_hides_declined_invitations() -> Result<(), StoreError> {
    let store = InMemoryCalendarStore::default();
    let home = calendar(&store, "Maison", true).await;
    let other = calendar(&store, "Travail", true).await;
    put(&store, home, invitation(Some(Response::Decline))).await;
    put(&store, other, invitation(Some(Response::Tentative))).await;
    put(
        &store,
        home,
        single_event("rdv@", paris(day(2025, 6, 2), 9, 0)),
    )
    .await;
    let period = ReadPeriod {
        query: &store,
        expander: &FakeRecurrenceExpander::default(),
    }
    .execute(
        range(utc(day(2025, 6, 2), 0), utc(day(2025, 6, 3), 0)),
        &paris_zone(),
    )
    .await?;
    let shown: Vec<(&str, CalendarId)> = period
        .occurrences
        .iter()
        .map(|o| {
            let entry = &period.objects[o.object];
            (entry.object.uid(), entry.calendar)
        })
        .collect();
    assert_eq!(shown, vec![("rdv@", home), ("revue@norelly.test", other)]);
    Ok(())
}
