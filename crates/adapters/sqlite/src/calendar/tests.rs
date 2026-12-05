use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::ports::AccountRepository;
use norelly_test_support::calendar_store_contracts::{
    calendar_import_contract, calendar_period_contract, calendar_store_contract, paris,
    single_event,
};
use norelly_test_support::calendar_subscription_contracts::calendar_subscription_contract;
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
async fn sqlite_calendar_import_passes_contract() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    calendar_import_contract(&SqliteCalendarStore::new(db.clone())).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn sqlite_subscription_store_passes_contract() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    calendar_subscription_contract(&SqliteCalendarStore::new(db.clone())).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_feed_fingerprint_is_the_sha256_of_the_canonical_link() {
    use norelly_domain::calendar::subscription::FeedUrl;
    let url = |raw: &str| FeedUrl::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    // SHA-256 de « https://example.org/f.ics?token=s3cr3t ».
    let expected = "d64f71065fe7ee2127ecebb8ab5ccae917be7c2c6aa7a260fb80561902c424f1";
    let fingerprint =
        subscriptions::feed_fingerprint(&url("https://example.org/f.ics?token=s3cr3t"));
    assert_eq!(fingerprint.len(), 64);
    assert!(
        fingerprint
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_eq!(
        subscriptions::feed_fingerprint(&url("webcal://EXAMPLE.org:443/f.ics?token=s3cr3t#x")),
        fingerprint
    );
    assert_ne!(
        subscriptions::feed_fingerprint(&url("https://example.org/f.ics?token=autre")),
        fingerprint
    );
    assert_eq!(fingerprint, expected);
}

#[tokio::test]
async fn the_feed_link_never_reaches_the_database() -> Result<(), CalendarStoreError> {
    use norelly_domain::calendar::subscription::FeedUrl;
    use norelly_domain::ports::CalendarSubscriptionStore;
    let db = database().await?;
    let store = SqliteCalendarStore::new(db.clone());
    let url = FeedUrl::parse("webcal://example.org/prive-s3cr3t/f.ics?token=s3cr3t")
        .unwrap_or_else(|e| panic!("{e}"));
    store
        .create_subscription(&calendar("Fériés", CalendarOwner::ThisComputer), &url)
        .await?;
    let rows: Vec<String> = db
        .read(|c| {
            let mut stmt = c
                .prepare(
                    "SELECT origin || ' ' || fingerprint || ' ' || coalesce(etag, '') \
                     FROM calendar_subscriptions",
                )
                .map_err(store_error)?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(store_error)?;
            rows.collect::<Result<_, _>>().map_err(store_error)
        })
        .await?;
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].contains("s3cr3t"), "{rows:?}");
    assert!(rows[0].starts_with("https://example.org "), "{rows:?}");
    Ok(())
}

/// SQLite reprend l'identifiant du dernier agenda supprimé : le nouvel
/// abonnement qui le reprend a un autre lien, et le lien de l'ancien
/// reste à effacer.
#[tokio::test]
async fn a_reused_calendar_id_never_reuses_a_feed_link() -> Result<(), CalendarStoreError> {
    use norelly_domain::calendar::subscription::FeedUrl;
    use norelly_domain::ports::CalendarSubscriptionStore;
    let db = database().await?;
    let store = SqliteCalendarStore::new(db.clone());
    let url = |raw: &str| FeedUrl::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    let (old, old_link) = store
        .create_subscription(
            &calendar("Fériés", CalendarOwner::ThisComputer),
            &url("https://example.org/feries.ics"),
        )
        .await?;
    store.delete_calendar(old.id).await?;
    let (new, new_link) = store
        .create_subscription(
            &calendar("Matchs", CalendarOwner::ThisComputer),
            &url("https://example.org/matchs.ics"),
        )
        .await?;
    assert_eq!(new.id, old.id, "identifiant d'agenda repris par SQLite");
    assert_ne!(new_link, old_link);
    assert_eq!(store.forgotten_feed_links().await?, vec![old_link]);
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

/// Objets d'un agenda pour la synchronisation : colonnes bornées ; un
/// objet illisible (JSON abîmé, colonne trop grosse, objet sans
/// événement) est rendu à part, par son `UID` s'il se lit, jamais omis en
/// silence.
#[tokio::test]
async fn unreadable_objects_are_reported_apart_to_the_sync() -> Result<(), CalendarStoreError> {
    use norelly_domain::calendar::event::{MAX_EVENT_UID_CHARS, MAX_OPAQUE_PROPERTIES_BYTES};
    use norelly_domain::ports::CalendarSyncStore;

    let db = database().await?;
    let store = SqliteCalendarStore::new(db.clone());
    let local = store
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer), true)
        .await?;
    for (i, uid) in ["json@", "extra@", "gros@", "vide@", "uid@", "sain@"]
        .into_iter()
        .enumerate()
    {
        let d = u8::try_from(9 + i).unwrap_or(9);
        store
            .create_object(local.id, &single_event(uid, paris(day(2025, 6, d), 10, 0)))
            .await?;
    }
    pad_event_data(&db, "gros@", record::MAX_EVENT_DATA_BYTES + 1).await?;
    let big_extra = i64::try_from(MAX_OPAQUE_PROPERTIES_BYTES + 1).unwrap_or(i64::MAX);
    let big_uid = i64::try_from(4 * MAX_EVENT_UID_CHARS + 1).unwrap_or(i64::MAX);
    db.run(move |c| {
        let of = "(SELECT id FROM calendar_objects WHERE uid = ?1)";
        c.execute(
            &format!("UPDATE calendar_events SET data = '{{' WHERE object_id = {of}"),
            ["json@"],
        )
        .map_err(crate::store_error)?;
        c.execute(
            &format!(
                "UPDATE calendar_events SET extra = printf('%.*c', ?2, 'x') \
                 WHERE object_id = {of}"
            ),
            params!["extra@", big_extra],
        )
        .map_err(crate::store_error)?;
        c.execute(
            &format!("DELETE FROM calendar_events WHERE object_id = {of}"),
            ["vide@"],
        )
        .map_err(crate::store_error)?;
        c.execute(
            "UPDATE calendar_objects SET uid = printf('%.*c', ?2, 'x') WHERE uid = ?1",
            params!["uid@", big_uid],
        )
        .map_err(crate::store_error)?;
        Ok(())
    })
    .await?;

    let found = store.local_objects(local.id).await?;
    assert_eq!(
        found
            .objects
            .iter()
            .map(|l| l.object.uid())
            .collect::<Vec<_>>(),
        ["sain@"]
    );
    assert_eq!(found.unreadable, ["json@", "extra@", "gros@", "vide@"]);
    assert!(found.unnamed, "UID trop gros : objet sans nom");
    Ok(())
}

/// Colonne `data` de l'objet `uid` complétée d'espaces (permis en fin de
/// JSON) jusqu'à `bytes` octets (`length` compte des caractères pour un
/// texte, des octets pour un BLOB).
async fn pad_event_data(db: &Database, uid: &'static str, bytes: usize) -> Result<(), StoreError> {
    let bytes = i64::try_from(bytes).map_err(|e| StoreError(e.to_string()))?;
    db.run(move |c| {
        c.execute(
            "UPDATE calendar_events \
             SET data = data || replace(hex(zeroblob(?1 - length(CAST(data AS BLOB)))), '00', ' ') \
             WHERE object_id = (SELECT id FROM calendar_objects WHERE uid = ?2)",
            params![bytes, uid],
        )
        .map(drop)
        .map_err(crate::store_error)
    })
    .await
}

/// Une ligne plus grosse que tout événement accepté par le domaine est
/// écartée sans être analysée ; à la borne, elle est relue.
#[tokio::test]
async fn an_oversized_event_row_is_skipped() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    let store = SqliteCalendarStore::new(db.clone());
    let local = store
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer), true)
        .await?;
    let big = single_event("gros@", paris(day(2025, 6, 11), 10, 0));
    let limit = single_event("borne@", paris(day(2025, 6, 12), 10, 0));
    store.create_object(local.id, &big).await?;
    store.create_object(local.id, &limit).await?;
    pad_event_data(&db, "gros@", record::MAX_EVENT_DATA_BYTES + 1).await?;
    pad_event_data(&db, "borne@", record::MAX_EVENT_DATA_BYTES).await?;
    let found = store.objects_in(june_week()).await?;
    assert_eq!(
        found.iter().map(|e| e.object.uid()).collect::<Vec<_>>(),
        vec!["borne@"]
    );
    assert_eq!(store.object(local.id, "gros@").await?, None);
    // L'objet écarté se remplace normalement.
    store.replace_object(local.id, &big).await?;
    assert_eq!(store.object(local.id, "gros@").await?, Some(big));
    Ok(())
}

/// Une ligne trop grosse n'est pas lue : sa colonne `data` ne quitte pas
/// SQLite. Preuve : un contenu qui n'est même pas du texte UTF-8 donne
/// le défaut « trop gros », pas celui d'un type de colonne inattendu,
/// que donnerait sa lecture.
#[tokio::test]
async fn an_oversized_event_row_is_not_loaded() -> Result<(), CalendarStoreError> {
    let db = database().await?;
    let store = SqliteCalendarStore::new(db.clone());
    let local = store
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer), true)
        .await?;
    let big = single_event("gros@", paris(day(2025, 6, 11), 10, 0));
    store.create_object(local.id, &big).await?;
    let bytes =
        i64::try_from(record::MAX_EVENT_DATA_BYTES + 1).map_err(|e| StoreError(e.to_string()))?;
    db.run(move |c| {
        c.execute(
            "UPDATE calendar_events SET data = zeroblob(?1) || x'ff'",
            params![bytes - 1],
        )
        .map(drop)
        .map_err(crate::store_error)
    })
    .await?;
    let rows = db.read(move |c| object_rows(c, local.id, "gros@")).await?;
    let [(_, Some(row))] = rows.as_slice() else {
        panic!("ligne non relue : {rows:?}");
    };
    assert_eq!(row.data, Err(record::Defect::TooLarge));
    assert_eq!(store.object(local.id, "gros@").await?, None);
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

/// Événement au maximum de chaque borne du domaine, avec les caractères
/// les plus coûteux en JSON : son JSON tient dans la borne de relecture,
/// et il est relu tel quel.
#[tokio::test]
async fn an_event_at_every_domain_bound_is_read_back() -> Result<(), CalendarStoreError> {
    use norelly_domain::address::EmailAddress;
    use norelly_domain::calendar::event::{
        Event, EventEnd, EventInput, EventTime, MAX_EVENT_COMMENT_CHARS,
        MAX_EVENT_DESCRIPTION_CHARS, MAX_EVENT_EXCEPTIONS, MAX_EVENT_LINK_CHARS,
        MAX_EVENT_LOCATION_CHARS, MAX_EVENT_TITLE_CHARS, Transparency,
    };
    use norelly_domain::calendar::itip::{
        Attendee, AttendeeRole, EventStatus, MAX_ATTENDEES, MAX_PARTICIPANT_NAME_CHARS,
        MAX_PARTICIPANT_PARAMS_BYTES, Organizer, PartStat, ParticipantParams, ReceivedInvitation,
    };
    use norelly_domain::calendar::mail_link::MailLink;
    use norelly_domain::calendar::proposal::SentCounter;
    use norelly_domain::calendar::recurrence::{
        Frequency, MAX_RECURRENCE_INTERVAL, MAX_RULE_PART_VALUES, RecurrenceEnd, RecurrenceRule,
        RecurrenceRuleInput, WeekdayNum,
    };
    use norelly_domain::calendar::reminder::{MAX_REMINDERS_PER_EVENT, Reminder, ReminderTrigger};
    use norelly_domain::calendar::time::{TimeZoneId, Weekday};
    use norelly_domain::compose::draft::MAX_MESSAGE_ID_LEN;

    let first = DateTime::new(day(1, 1, 1), Time::MIDNIGHT);
    let last = DateTime::new(
        day(9999, 12, 31),
        Time::new(23, 59, 59).unwrap_or_else(|e| panic!("{e}")),
    );
    // Identifiant de fuseau le plus long admis (64 octets).
    let zone = TimeZoneId::new(&format!("{}/{}/Cc", "A".repeat(30), "B".repeat(30)))
        .unwrap_or_else(|e| panic!("{e}"));
    let zoned = |local| EventTime::Zoned {
        local,
        zone: zone.clone(),
    };
    // Quatre octets en UTF-8 par caractère.
    let text = |chars: usize| "😀".repeat(chars);

    let mut input = EventInput::new("borne@", zoned(first));
    input.sequence = u32::MAX;
    input.stamp = Some(Instant::MIN);
    input.end = Some(EventEnd::At(zoned(last)));
    input.title = text(MAX_EVENT_TITLE_CHARS);
    input.location = text(MAX_EVENT_LOCATION_CHARS);
    input.description = text(MAX_EVENT_DESCRIPTION_CHARS);
    input.comment = text(MAX_EVENT_COMMENT_CHARS);
    input.conference = text(MAX_EVENT_LINK_CHARS);
    input.url = text(MAX_EVENT_LINK_CHARS);
    input.transparency = Transparency::Free;
    let mut rule = RecurrenceRuleInput::new(Frequency::Yearly);
    rule.interval = MAX_RECURRENCE_INTERVAL;
    rule.end = RecurrenceEnd::Until(EventTime::Utc(first));
    let n = MAX_RULE_PART_VALUES;
    rule.by_second = vec![60; n];
    rule.by_minute = vec![59; n];
    rule.by_hour = vec![23; n];
    rule.by_day = vec![WeekdayNum::every(Weekday::Sunday); n];
    rule.by_month_day = vec![-31; n];
    rule.by_year_day = vec![-366; n];
    rule.by_week_no = vec![-53; n];
    rule.by_month = vec![12; n];
    rule.by_set_pos = vec![-366; n];
    rule.week_start = Weekday::Sunday;
    input.rule = Some(RecurrenceRule::new(rule).unwrap_or_else(|e| panic!("{e}")));
    input.rdates = vec![zoned(first); MAX_EVENT_EXCEPTIONS];
    input.exdates = vec![zoned(first); MAX_EVENT_EXCEPTIONS];
    // Un `"` s'échappe en deux octets.
    input.mail_link = Some(
        MailLink::new(
            AccountId::new(i64::MAX).unwrap_or_else(|e| panic!("{e}")),
            &"\"".repeat(MAX_MESSAGE_ID_LEN),
        )
        .unwrap_or_else(|e| panic!("{e}")),
    );
    let at = Instant::from_utc(first);
    input.reminders = vec![
        Reminder::new(ReminderTrigger::Absolute(at))
            .unwrap_or_else(|e| panic!("{e}"));
        MAX_REMINDERS_PER_EVENT
    ];
    // Participants au maximum : adresse la plus longue, nom et paramètres
    // inconnus au maximum, en caractères coûteux en JSON.
    let longest = |i: usize| {
        let local = format!("{i:0>64}");
        let domain = format!(
            "{}.{}.{}.fr",
            "a".repeat(63),
            "b".repeat(63),
            "c".repeat(57)
        );
        EmailAddress::parse(&format!("{local}@{domain}")).unwrap_or_else(|e| panic!("{e}"))
    };
    let params = || {
        ParticipantParams::new("\"".repeat(MAX_PARTICIPANT_PARAMS_BYTES))
            .unwrap_or_else(|e| panic!("{e}"))
    };
    input.status = Some(EventStatus::Cancelled);
    input.organizer = Some(Organizer {
        address: longest(0),
        name: text(MAX_PARTICIPANT_NAME_CHARS),
        params: params(),
    });
    input.attendees = (0..MAX_ATTENDEES)
        .map(|i| Attendee {
            address: longest(i),
            name: text(MAX_PARTICIPANT_NAME_CHARS),
            role: AttendeeRole::NonParticipant,
            partstat: PartStat::Delegated,
            rsvp: true,
            params: params(),
        })
        .collect();
    let mut invitation = ReceivedInvitation::new(Some(longest(MAX_ATTENDEES - 1)));
    invitation.counter = Some(SentCounter {
        start: zoned(first),
        end: zoned(last),
        declined: true,
    });
    input.invitation = Some(invitation);
    let event = Event::from_stored(input).unwrap_or_else(|e| panic!("{e}"));

    let encoded = record::encode(&event)?;
    assert!(
        encoded.len() <= record::WORST_EVENT_BYTES,
        "{} octets, au-delà de la borne calculée ({})",
        encoded.len(),
        record::WORST_EVENT_BYTES
    );

    let db = database().await?;
    let store = SqliteCalendarStore::new(db);
    let local = store
        .create_calendar(&calendar("Local", CalendarOwner::ThisComputer), true)
        .await?;
    let object = CalendarObject::single(event).unwrap_or_else(|e| panic!("{e}"));
    store.create_object(local.id, &object).await?;
    let read = store.object(local.id, "borne@").await?;
    // Sans `assert_eq!` : le message recopierait 600 ko de texte.
    assert!(
        read == Some(object),
        "événement au maximum des bornes non relu"
    );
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

#[tokio::test]
async fn sqlite_server_scheduling_store_passes_contract()
-> Result<(), norelly_domain::ports::CalendarSyncStoreError> {
    let db = database().await?;
    let (a, _) = accounts(&db).await?;
    norelly_test_support::calendar_scheduling_contracts::server_scheduling_store_contract(
        &SqliteCalendarStore::new(db.clone()),
        a,
    )
    .await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn sqlite_calendar_sync_store_passes_contract()
-> Result<(), norelly_domain::ports::CalendarSyncStoreError> {
    let db = database().await?;
    let (a, _) = accounts(&db).await?;
    norelly_test_support::calendar_sync_contracts::calendar_sync_store_contract(
        &SqliteCalendarStore::new(db.clone()),
        a,
    )
    .await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn sqlite_calendar_share_store_passes_contract()
-> Result<(), norelly_domain::ports::CalendarSyncStoreError> {
    let db = database().await?;
    let (a, _) = accounts(&db).await?;
    norelly_test_support::caldav_sharing::calendar_share_store_contract(
        &SqliteCalendarStore::new(db.clone()),
        a,
    )
    .await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}
