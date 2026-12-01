use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::edit::DraftTimes;
use norelly_domain::calendar::event::{EventError, EventTime};
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::{Date, DateTime, Time, TimeZoneId};
use norelly_domain::labels::LabelColor;
use norelly_test_support::calendar_contracts::FakeTimeZones;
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

#[tokio::test]
async fn series_stay_read_only() {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail").await;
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
    let view = read(&store, work, "hebdo")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!view.editable);
    assert_eq!(
        update(&store, (work, "hebdo"), work, draft("x", 10, 11)).await,
        Err(EventFailure::Edit(EventEditError::SeriesReadOnly))
    );
    assert_eq!(
        delete(&store, work, "hebdo").await,
        Err(EventFailure::Edit(EventEditError::SeriesReadOnly))
    );
    let after = read(&store, work, "hebdo")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(after.object, weekly, "série intacte");
}
