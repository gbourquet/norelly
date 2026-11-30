use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::ports::AccountRepository;
use norelly_test_support::calendar_store_contracts::{
    calendar_period_contract, calendar_store_contract, paris, single_event,
};
use norelly_test_support::contracts::sample_account;

use super::*;
use crate::SqliteAccountRepository;

async fn database() -> Result<Database, StoreError> {
    Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
        .map_err(|e| StoreError(e.to_string()))
}

async fn accounts(db: &Database) -> Result<(AccountId, AccountId), StoreError> {
    let repo = SqliteAccountRepository::new(db.clone());
    let mut ids = Vec::new();
    for address in ["alice@example.com", "bob@example.com"] {
        let account = repo
            .insert(&sample_account(address, false))
            .await
            .map_err(|e| StoreError(e.to_string()))?;
        ids.push(account.id());
    }
    Ok((ids[0], ids[1]))
}

fn calendar(name: &str, owner: CalendarOwner) -> Calendar {
    Calendar {
        name: CalendarName::new(name).unwrap_or_else(|e| panic!("{e}")),
        color: LabelColor::new(0x33, 0x66, 0xcc),
        visible: true,
        owner,
    }
}

fn day(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap_or_else(|e| panic!("{e}"))
}

fn june_week() -> ExpansionRange {
    let at = |d| Instant::from_utc(DateTime::new(day(2025, 6, d), Time::MIDNIGHT));
    ExpansionRange::new(at(9), at(16)).unwrap_or_else(|e| panic!("{e}"))
}

#[tokio::test]
async fn sqlite_calendar_store_passes_contract() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    let (a, b) = accounts(&db).await?;
    calendar_store_contract(&SqliteCalendarStore::new(db.clone()), a, b).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn sqlite_calendar_period_passes_contract() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    let (a, _) = accounts(&db).await?;
    calendar_period_contract(&SqliteCalendarStore::new(db), a).await
}

#[tokio::test]
async fn deleting_an_account_deletes_its_calendars() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    let (a, b) = accounts(&db).await?;
    let store = SqliteCalendarStore::new(db.clone());
    let gone = store
        .create_calendar(&calendar("Agenda", CalendarOwner::Account(a)), true)
        .await?;
    let kept = store
        .create_calendar(&calendar("Agenda", CalendarOwner::Account(b)), true)
        .await?;
    let event = single_event("juin@", paris(day(2025, 6, 11), 10, 0));
    store.create_object(gone.id, &event).await?;
    store.create_object(kept.id, &event).await?;

    let repo = SqliteAccountRepository::new(db.clone());
    assert!(
        repo.delete(a)
            .await
            .map_err(|e| StoreError(e.to_string()))?
    );
    let ids: Vec<CalendarId> = store
        .calendars()
        .await?
        .iter()
        .map(|s| s.stored.id)
        .collect();
    assert_eq!(ids, vec![kept.id]);
    let left = db
        .read_for_tests(|c| {
            c.query_row(
                "SELECT (SELECT count(*) FROM calendar_objects), \
                 (SELECT count(*) FROM calendar_events)",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .map_err(crate::store_error)
        })
        .await?;
    assert_eq!(left, (1, 1), "objets du compte supprimé");
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn the_schema_refuses_a_second_primary_calendar() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    let store = SqliteCalendarStore::new(db.clone());
    store
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer), true)
        .await?;
    let refused = db
        .write_for_tests(
            "INSERT INTO calendars (account_id, name, color, is_primary) \
             VALUES (NULL, 'Bis', '#000000', 1)",
        )
        .await;
    assert!(refused.is_err(), "second agenda principal accepté");
    Ok(())
}

#[tokio::test]
async fn a_corrupted_object_is_skipped() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    let store = SqliteCalendarStore::new(db.clone());
    let local = store
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer), true)
        .await?;
    let broken = single_event("casse@", paris(day(2025, 6, 11), 10, 0));
    let sound = single_event("sain@", paris(day(2025, 6, 12), 10, 0));
    store.create_object(local.id, &broken).await?;
    store.create_object(local.id, &sound).await?;
    db.write_for_tests(
        "UPDATE calendar_events SET data = '{' WHERE object_id = \
         (SELECT id FROM calendar_objects WHERE uid = 'casse@')",
    )
    .await?;
    let found = store.objects_in(june_week()).await?;
    assert_eq!(
        found.iter().map(|e| e.object.uid()).collect::<Vec<_>>(),
        vec!["sain@"]
    );
    assert_eq!(store.object(local.id, "casse@").await?, None);
    // Une ligne d'un objet refusée par le domaine (UID vide).
    db.write_for_tests("UPDATE calendar_objects SET uid = ' ' WHERE uid = 'sain@'")
        .await?;
    assert_eq!(store.objects_in(june_week()).await?, vec![]);
    // L'objet illisible se remplace et se supprime encore.
    store.replace_object(local.id, &broken).await?;
    assert_eq!(store.object(local.id, "casse@").await?, Some(broken));
    assert!(store.delete_object(local.id, " ").await?);
    Ok(())
}

#[tokio::test]
async fn a_corrupted_calendar_is_skipped() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    let store = SqliteCalendarStore::new(db.clone());
    let local = store
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer), true)
        .await?;
    store
        .create_calendar(&calendar("Abîmé", CalendarOwner::ThisComputer), false)
        .await?;
    db.write_for_tests("UPDATE calendars SET color = 'rouge' WHERE name = 'Abîmé'")
        .await?;
    let ids: Vec<CalendarId> = store
        .calendars()
        .await?
        .iter()
        .map(|s| s.stored.id)
        .collect();
    assert_eq!(ids, vec![local.id]);
    Ok(())
}

/// Forme stockée d'un événement : relue telle qu'écrite par une version
/// précédente (champs vides absents).
#[tokio::test]
async fn the_stored_form_is_stable() -> Result<(), CalendarStoreError> {
    use norelly_domain::calendar::event::{Event, EventEnd, EventInput};
    use norelly_domain::calendar::recurrence::{
        Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
    };
    use norelly_domain::calendar::time::Weekday;

    let db = database().await?;
    let store = SqliteCalendarStore::new(db.clone());
    let local = store
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer), true)
        .await?;
    db.write_for_tests(
        "INSERT INTO calendar_objects (calendar_id, uid, span_start, span_end, long_span) \
         VALUES (1, 'forme@', 0, NULL, 1); \
         INSERT INTO calendar_events (object_id, position, data, extra) VALUES (1, 0, \
         '{\"sequence\":2,\"start\":{\"z\":[1749204000,\"Europe/Paris\"]},\
         \"end\":{\"for\":[0,3600]},\"title\":\"Point\",\
         \"rule\":{\"freq\":\"WEEKLY\",\"interval\":1,\"end\":{\"count\":3},\
         \"by_day\":[[null,0],[null,2]],\"week_start\":0},\
         \"exdates\":[{\"z\":[1749376800,\"Europe/Paris\"]}]}', 'X-A:b\r\n')",
    )
    .await?;
    let paris_at = |d, h| paris(day(2025, 6, d), h, 0);
    let mut input = EventInput::new("forme@", paris_at(6, 10));
    input.sequence = 2;
    input.end = Some(EventEnd::Duration(
        norelly_domain::calendar::event::EventDuration::new(0, 3600)
            .unwrap_or_else(|e| panic!("{e}")),
    ));
    input.title = "Point".to_owned();
    let mut rule = RecurrenceRuleInput::new(Frequency::Weekly);
    rule.end = RecurrenceEnd::Count(3);
    rule.by_day = vec![
        WeekdayNum::every(Weekday::Monday),
        WeekdayNum::every(Weekday::Wednesday),
    ];
    input.rule = Some(RecurrenceRule::new(rule).unwrap_or_else(|e| panic!("{e}")));
    input.exdates = vec![paris_at(8, 10)];
    input.extra = norelly_domain::calendar::event::OpaqueProperties::new("X-A:b\r\n".to_owned())
        .unwrap_or_else(|e| panic!("{e}"));
    let expected =
        CalendarObject::single(Event::from_stored(input).unwrap_or_else(|e| panic!("{e}")))
            .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(store.object(local.id, "forme@").await?, Some(expected));
    Ok(())
}
