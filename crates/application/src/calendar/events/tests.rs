use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::edit::DraftTimes;
use norelly_domain::calendar::event::{EventError, EventTime};
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::{Date, DateTime, Time, TimeZoneId};
use norelly_domain::labels::LabelColor;
use norelly_test_support::calendar_contracts::{FakeRecurrenceExpander, FakeTimeZones};
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris, series};

use super::*;

fn day(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap_or_else(|e| panic!("{e}"))
}

fn wall(h: u8) -> DateTime {
    DateTime::new(
        day(2025, 6, 2),
        Time::new(h, 0, 0).unwrap_or_else(|e| panic!("{e}")),
    )
}

fn paris_zone() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"))
}

fn draft(title: &str, from: u8, to: u8) -> EventDraft {
    EventDraft::new(
        title,
        DraftTimes::Timed {
            start: wall(from),
            start_zone: paris_zone(),
            end: wall(to),
            end_zone: paris_zone(),
        },
    )
}

async fn calendar(store: &InMemoryCalendarStore, name: &str) -> CalendarId {
    store
        .create_calendar(
            &Calendar {
                name: CalendarName::new(name).unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            false,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id
}

async fn create(
    store: &InMemoryCalendarStore,
    calendar: CalendarId,
    uid: &str,
    draft: EventDraft,
) -> Result<CalendarObject, EventFailure> {
    CreateEvent {
        store,
        zones: &FakeTimeZones,
    }
    .execute(calendar, uid, draft)
    .await
}

async fn read(
    store: &InMemoryCalendarStore,
    calendar: CalendarId,
    uid: &str,
) -> Result<EventView, EventFailure> {
    ReadEvent { query: store }.execute(calendar, uid).await
}

async fn update(
    store: &InMemoryCalendarStore,
    (calendar, uid): (CalendarId, &str),
    target: CalendarId,
    draft: EventDraft,
) -> Result<CalendarObject, EventFailure> {
    UpdateEvent {
        store,
        zones: &FakeTimeZones,
    }
    .execute(calendar, uid, target, draft)
    .await
}

async fn delete(
    store: &InMemoryCalendarStore,
    calendar: CalendarId,
    uid: &str,
) -> Result<(), EventFailure> {
    DeleteEvent { store }.execute(calendar, uid).await
}

fn title(view: &EventView) -> &str {
    view.object
        .master()
        .map_or("", |event| event.input().title.as_str())
}

#[tokio::test]
async fn created_then_read() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    let created = create(&store, work, "a@norelly", draft("Point", 10, 11))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(created.uid(), "a@norelly");
    let view = read(&store, work, "a@norelly")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(view.object, created);
    assert!(view.editable);
    assert_eq!(title(&view), "Point");
    assert_eq!(
        read(&store, work, "inconnu").await,
        Err(EventFailure::NotFound)
    );
}

#[tokio::test]
async fn refused_draft_stores_nothing() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    assert_eq!(
        create(&store, work, "a", draft("x", 11, 10)).await,
        Err(EventFailure::Edit(EventEditError::Event(
            EventError::EndBeforeStart
        )))
    );
    assert_eq!(read(&store, work, "a").await, Err(EventFailure::NotFound));
    let unknown = CalendarId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        create(&store, unknown, "a", draft("x", 10, 11)).await,
        Err(EventFailure::Store(CalendarStoreError::UnknownCalendar))
    );
}

#[tokio::test]
async fn updated_in_place_or_moved_to_another_calendar() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    let home = calendar(&store, "Maison").await;
    create(&store, work, "a", draft("Point", 10, 11))
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    let edited = update(&store, (work, "a"), work, draft("Point avancé", 9, 10))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let master = edited.master().map(|e| e.input().clone());
    assert_eq!(master.as_ref().map(|m| m.sequence), Some(1));
    assert_eq!(
        master.map(|m| m.start),
        Some(EventTime::Zoned {
            local: wall(9),
            zone: paris_zone()
        })
    );
    let view = read(&store, work, "a")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(title(&view), "Point avancé");

    update(&store, (work, "a"), home, draft("À la maison", 9, 10))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read(&store, work, "a").await, Err(EventFailure::NotFound));
    let moved = read(&store, home, "a")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(title(&moved), "À la maison");
    assert_eq!(moved.object.master().map(|e| e.input().sequence), Some(2));

    assert_eq!(
        update(&store, (work, "a"), work, draft("x", 9, 10)).await,
        Err(EventFailure::NotFound)
    );
    // Saisie refusée : l'événement reste tel quel.
    assert_eq!(
        update(&store, (home, "a"), home, draft("x", 11, 10)).await,
        Err(EventFailure::Edit(EventEditError::Event(
            EventError::EndBeforeStart
        )))
    );
    let unknown = CalendarId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        update(&store, (home, "a"), unknown, draft("x", 9, 10)).await,
        Err(EventFailure::Store(CalendarStoreError::UnknownCalendar))
    );
    let still = read(&store, home, "a")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(still, moved);
}

#[tokio::test]
async fn deleted() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    create(&store, work, "a", draft("Point", 10, 11))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(delete(&store, work, "a").await, Ok(()));
    assert_eq!(read(&store, work, "a").await, Err(EventFailure::NotFound));
    assert_eq!(delete(&store, work, "a").await, Err(EventFailure::NotFound));
}

/// Série hebdomadaire `hebdo` du lundi 2 juin 2025 à 10 h (Paris), quatre
/// fois, dans l'agenda `work`.
async fn weekly(store: &InMemoryCalendarStore, work: CalendarId) -> CalendarObject {
    let weekly = series(
        "hebdo",
        paris(day(2025, 6, 2), 10, 0),
        Frequency::Weekly,
        RecurrenceEnd::Count(4),
    );
    store
        .create_object(work, &weekly)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    weekly
}

/// Le lundi `n` (0 : le 2 juin 2025) à 10 h, à Paris.
fn monday(n: i64) -> EventTime {
    paris(
        day(2025, 6, 2)
            .add_days(7 * n)
            .unwrap_or_else(|| panic!("date")),
        10,
        0,
    )
}

/// Brouillon du lundi `n`, de 10 h à 11 h.
fn monday_draft(title: &str, n: i64) -> EventDraft {
    let date = day(2025, 6, 2)
        .add_days(7 * n)
        .unwrap_or_else(|| panic!("date"));
    let at = |h| DateTime::new(date, Time::new(h, 0, 0).unwrap_or_else(|e| panic!("{e}")));
    EventDraft::new(
        title,
        DraftTimes::Timed {
            start: at(10),
            start_zone: paris_zone(),
            end: at(11),
            end_zone: paris_zone(),
        },
    )
}

async fn update_occurrence(
    store: &InMemoryCalendarStore,
    (calendar, key): (CalendarId, &EventTime),
    scope: EditScope,
    target: CalendarId,
    draft: EventDraft,
) -> Result<SeriesChange, EventFailure> {
    UpdateOccurrence {
        store,
        zones: &FakeTimeZones,
        expander: &FakeRecurrenceExpander::default(),
    }
    .execute(
        calendar,
        "hebdo",
        OccurrenceUpdate {
            key,
            scope,
            target,
            draft,
            split_uid: "suite",
            user_zone: &paris_zone(),
        },
    )
    .await
}

async fn delete_occurrence(
    store: &InMemoryCalendarStore,
    calendar: CalendarId,
    key: &EventTime,
    scope: EditScope,
) -> Result<(), EventFailure> {
    DeleteOccurrence {
        store,
        zones: &FakeTimeZones,
        expander: &FakeRecurrenceExpander::default(),
    }
    .execute(calendar, "hebdo", key, scope)
    .await
}

#[tokio::test]
async fn a_series_is_edited_and_deleted_whole() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    let weekly = weekly(&store, work).await;
    let view = read(&store, work, "hebdo")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(view.editable);
    let edited = update(&store, (work, "hebdo"), work, draft("Renommée", 10, 11))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let rule = |object: &CalendarObject| object.master().and_then(|m| m.input().rule.clone());
    assert_eq!(rule(&edited), rule(&weekly), "répétition gardée");
    assert_eq!(delete(&store, work, "hebdo").await, Ok(()));
    assert_eq!(
        read(&store, work, "hebdo").await,
        Err(EventFailure::NotFound)
    );
}

#[tokio::test]
async fn an_occurrence_is_read_at_its_date() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    weekly(&store, work).await;
    let reader = ReadOccurrence {
        query: &store,
        zones: &FakeTimeZones,
        expander: &FakeRecurrenceExpander::default(),
    };
    let view = reader
        .execute(work, "hebdo", &monday(2))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(view.editable);
    assert_eq!(view.event.start(), &monday(2));
    // Au-delà des quatre fois : pas une occurrence.
    assert_eq!(
        reader.execute(work, "hebdo", &monday(4)).await,
        Err(EventFailure::Edit(EventEditError::NotAnOccurrence))
    );
    assert_eq!(
        reader.execute(work, "inconnu", &monday(2)).await,
        Err(EventFailure::NotFound)
    );
}

#[tokio::test]
async fn this_occurrence_then_this_and_following() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    let home = calendar(&store, "Maison").await;
    weekly(&store, work).await;

    // Cet événement : une occurrence modifiée, dans le même agenda.
    let change = update_occurrence(
        &store,
        (work, &monday(1)),
        EditScope::This,
        work,
        monday_draft("Exception", 1),
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(change.object.overrides().len(), 1);
    let stored = read(&store, work, "hebdo")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(stored.object, change.object);
    // Seule, elle ne change pas d'agenda.
    assert_eq!(
        update_occurrence(
            &store,
            (work, &monday(1)),
            EditScope::This,
            home,
            monday_draft("x", 1)
        )
        .await,
        Err(EventFailure::Edit(EventEditError::OccurrenceMove))
    );

    // Celui-ci et les suivants, vers un autre agenda : la nouvelle série y
    // est créée, l'ancienne coupée.
    let change = update_occurrence(
        &store,
        (work, &monday(2)),
        EditScope::Following,
        home,
        monday_draft("Suite", 2),
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    let split = change.split.unwrap_or_else(|| panic!("nouvelle série"));
    assert_eq!(split.uid(), "suite");
    let moved = read(&store, home, "suite")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(moved.object, split);
    let old = read(&store, work, "hebdo")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(old.object, change.object);
    assert_eq!(old.object.overrides().len(), 1, "l'exception d'avant reste");

    // Tous les événements vers un autre agenda : déplacés.
    update_occurrence(
        &store,
        (work, &monday(0)),
        EditScope::All,
        home,
        monday_draft("Tous", 0),
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        read(&store, work, "hebdo").await,
        Err(EventFailure::NotFound)
    );
    assert!(read(&store, home, "hebdo").await.is_ok());
}

#[tokio::test]
async fn a_failed_split_changes_nothing() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    let weekly = weekly(&store, work).await;
    let unknown = CalendarId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        update_occurrence(
            &store,
            (work, &monday(2)),
            EditScope::Following,
            unknown,
            monday_draft("x", 2)
        )
        .await,
        Err(EventFailure::Store(CalendarStoreError::UnknownCalendar))
    );
    let after = read(&store, work, "hebdo")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(after.object, weekly, "série intacte");
}

#[tokio::test]
async fn occurrences_are_deleted_by_scope() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    weekly(&store, work).await;
    assert_eq!(
        delete_occurrence(&store, work, &monday(1), EditScope::This).await,
        Ok(())
    );
    let exdates = |view: &EventView| {
        view.object
            .master()
            .map(|m| m.input().exdates.clone())
            .unwrap_or_default()
    };
    let view = read(&store, work, "hebdo")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(exdates(&view), vec![monday(1)]);
    assert_eq!(
        delete_occurrence(&store, work, &monday(1), EditScope::This).await,
        Err(EventFailure::Edit(EventEditError::NotAnOccurrence))
    );
    assert_eq!(
        delete_occurrence(&store, work, &monday(2), EditScope::Following).await,
        Ok(())
    );
    assert!(read(&store, work, "hebdo").await.is_ok());
    assert_eq!(
        delete_occurrence(&store, work, &monday(0), EditScope::Following).await,
        Ok(())
    );
    assert_eq!(
        read(&store, work, "hebdo").await,
        Err(EventFailure::NotFound)
    );
    assert_eq!(
        delete_occurrence(&store, work, &monday(0), EditScope::All).await,
        Err(EventFailure::NotFound)
    );
}

/// Agenda abonné rempli d'un événement `feed@` : ses événements ne se
/// modifient pas ici.
async fn subscribed(store: &InMemoryCalendarStore) -> CalendarId {
    use norelly_domain::calendar::subscription::{FeedUrl, FeedValidators};
    use norelly_domain::calendar::time::Instant;
    use norelly_domain::ports::CalendarSubscriptionStore;
    let url = FeedUrl::parse("https://example.org/f.ics").unwrap_or_else(|e| panic!("{e}"));
    let id = store
        .create_subscription(
            &Calendar {
                name: CalendarName::new("Fériés").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            &url,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .id;
    let event = norelly_test_support::calendar_store_contracts::single_event(
        "feed@",
        paris(day(2025, 6, 2), 10, 0),
    );
    store
        .replace_feed(
            id,
            &[event],
            &FeedValidators::default(),
            Instant::saturating_from_unix_seconds(0),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    id
}

#[tokio::test]
async fn a_subscribed_calendar_is_read_only() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    let feed = subscribed(&store).await;
    fn read_only<T>() -> Result<T, EventFailure> {
        Err(EventFailure::Store(CalendarStoreError::ReadOnlyCalendar))
    }

    // Lu, mais pas modifiable.
    let view = read(&store, feed, "feed@")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!view.editable);
    assert_eq!(
        create(&store, feed, "neuf@", draft("Point", 10, 11)).await,
        read_only()
    );
    assert_eq!(
        update(&store, (feed, "feed@"), feed, draft("Autre", 10, 11)).await,
        read_only()
    );
    assert_eq!(delete(&store, feed, "feed@").await, read_only());

    // Ni sorti vers un autre agenda (aucune copie laissée), ni reçu.
    assert_eq!(
        update(&store, (feed, "feed@"), work, draft("Autre", 10, 11)).await,
        read_only()
    );
    assert_eq!(
        read(&store, work, "feed@").await,
        Err(EventFailure::NotFound)
    );
    create(&store, work, "a@", draft("Point", 10, 11))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        update(&store, (work, "a@"), feed, draft("Point", 10, 11)).await,
        read_only()
    );
    assert!(read(&store, work, "a@").await.is_ok());
}

/// Agenda principal d'un compte, relié à un agenda du serveur sans droit
/// d'écriture, après y avoir enregistré l'événement `uid`.
async fn remote_read_only(store: &InMemoryCalendarStore, uid: &str) -> CalendarId {
    use norelly_domain::account::AccountId;
    use norelly_domain::calendar::remote::{
        DavUrl, DavUsername, LinkTarget, PlannedLink, RemoteCalendar, RemoteCalendarSettings,
        RemoteService,
    };
    use norelly_domain::ports::CalendarSyncStore;
    let account = AccountId::new(1).unwrap_or_else(|e| panic!("{e}"));
    let id = store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::Account(account),
            },
            true,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    create(store, id, uid, draft("Point", 10, 11))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let url = |raw: &str| DavUrl::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    store
        .link(
            account,
            &RemoteCalendarSettings::new(
                RemoteService::CalDav,
                url("https://dav.example.com/"),
                DavUsername::parse("moi@example.com").unwrap_or_else(|e| panic!("{e}")),
            ),
            &[PlannedLink {
                remote: RemoteCalendar {
                    url: url("https://dav.example.com/cal/lecture/"),
                    name: "Lecture".into(),
                    color: None,
                    events: true,
                    tasks: false,
                    writable: false,
                    supports_sync: true,
                },
                target: LinkTarget::Primary,
            }],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    id
}

#[tokio::test]
async fn an_online_calendar_without_write_right_is_read_only() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
    let shared = remote_read_only(&store, "lu@").await;

    // Lu, mais pas modifiable, comme un agenda abonné.
    let view = read(&store, shared, "lu@")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!view.editable);

    // Ni sorti vers un autre agenda, ni reçu : refusé avant toute
    // écriture.
    assert_eq!(
        update(&store, (shared, "lu@"), work, draft("Autre", 10, 11)).await,
        Err(EventFailure::Store(CalendarStoreError::ReadOnlyCalendar))
    );
    create(&store, work, "a@", draft("Point", 10, 11))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        update(&store, (work, "a@"), shared, draft("Point", 10, 11)).await,
        Err(EventFailure::Store(CalendarStoreError::ReadOnlyCalendar))
    );
}
