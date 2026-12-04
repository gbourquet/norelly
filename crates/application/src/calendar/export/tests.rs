use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner, StoredCalendar};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::event::{Event, EventInput, EventTime};
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::calendar::time::Date;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{AccountRepository, CalendarStore};
use norelly_test_support::calendar_contracts::{FakeCalendarCodec, FakeTimeZones, itip_stamp};
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris};
use norelly_test_support::contracts::{InMemoryAccountRepository, sample_account};

use super::*;

fn day(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap_or_else(|e| panic!("{e}"))
}

fn codec() -> FakeCalendarCodec {
    FakeCalendarCodec::new(
        Vec::new(),
        DecodedCalendar {
            tasks: Default::default(),
            method: None,
            objects: Vec::new(),
            skipped: 0,
        },
    )
}

fn meeting(uid: &str, title: &str) -> CalendarObject {
    let mut input = EventInput::new(uid, paris(day(2025, 6, 2), 10, 0));
    input.title = title.to_owned();
    CalendarObject::single(Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}")))
        .unwrap_or_else(|e| panic!("{e}"))
}

/// Événement créé depuis un mail : le lien ne doit jamais sortir.
fn linked(uid: &str, title: &str) -> CalendarObject {
    let mut input = EventInput::new(uid, EventTime::Date(day(2025, 6, 3)));
    input.title = title.to_owned();
    input.mail_link = Some(
        MailLink::new(
            AccountId::new(4).unwrap_or_else(|_| panic!("compte")),
            "origine@mail.example",
        )
        .unwrap_or_else(|e| panic!("{e}")),
    );
    CalendarObject::single(Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}")))
        .unwrap_or_else(|e| panic!("{e}"))
}

async fn calendar(
    store: &InMemoryCalendarStore,
    name: &str,
    owner: CalendarOwner,
    visible: bool,
) -> StoredCalendar {
    store
        .create_calendar(
            &Calendar {
                name: CalendarName::new(name).unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x13, 0x8d, 0x90),
                visible,
                owner,
            },
            false,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
}

fn sorted(mut objects: Vec<CalendarObject>) -> Vec<CalendarObject> {
    objects.sort_by(|a, b| a.uid().cmp(b.uid()));
    objects
}

#[tokio::test]
async fn an_export_writes_the_whole_calendar_even_hidden() -> Result<(), CalendarShareFailure> {
    let store = InMemoryCalendarStore::default();
    let work = calendar(&store, "Travail", CalendarOwner::ThisComputer, false).await;
    let other = calendar(&store, "Autre", CalendarOwner::ThisComputer, true).await;
    let (a, b) = (meeting("a@x", "Réunion"), linked("b@x", "Déjeuner"));
    for object in [&a, &b] {
        store
            .create_object(work.id, object)
            .await
            .unwrap_or_else(|e| panic!("{e}"));
    }
    store
        .create_object(other.id, &meeting("c@x", "Ailleurs"))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let codec = codec();
    let file = ExportCalendar {
        query: &store,
        codec: &codec,
    }
    .execute(work.id, itip_stamp())
    .await?;
    assert_eq!(file.file_name, "Travail.ics");
    assert_eq!(file.events, 2);
    let decoded = codec.decode(&file.bytes).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(decoded.method, None);
    assert_eq!(
        sorted(decoded.objects),
        sorted(vec![a, without_mail_links(&b)]),
        "agenda exporté sans le lien vers le mail"
    );
    Ok(())
}

#[tokio::test]
async fn an_unknown_or_empty_calendar_is_not_exported() {
    let store = InMemoryCalendarStore::default();
    let empty = calendar(&store, "Vide", CalendarOwner::ThisComputer, true).await;
    let codec = codec();
    let export = ExportCalendar {
        query: &store,
        codec: &codec,
    };
    assert_eq!(
        export.execute(empty.id, itip_stamp()).await,
        Err(CalendarShareFailure::Refused(CalendarExportError::Empty))
    );
    let unknown = CalendarId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        export.execute(unknown, itip_stamp()).await,
        Err(CalendarShareFailure::UnknownCalendar)
    );
}

#[tokio::test]
async fn a_calendar_over_the_bound_is_refused() {
    let store = InMemoryCalendarStore::default();
    let big = calendar(&store, "Gros", CalendarOwner::ThisComputer, true).await;
    for i in 0..=MAX_CALENDAR_EXPORT_EVENTS {
        store
            .create_object(big.id, &meeting(&format!("{i}@x"), ""))
            .await
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let codec = codec();
    assert_eq!(
        ExportCalendar {
            query: &store,
            codec: &codec,
        }
        .execute(big.id, itip_stamp())
        .await,
        Err(CalendarShareFailure::Refused(CalendarExportError::TooLarge))
    );
}

#[tokio::test]
async fn an_event_is_published_for_a_mail_from_the_calendar_account()
-> Result<(), CalendarShareFailure> {
    let accounts = InMemoryAccountRepository::default();
    let first = accounts
        .insert(&sample_account("alice@example.com", false))
        .await?
        .id();
    let second = accounts
        .insert(&sample_account("bob@example.com", false))
        .await?
        .id();
    let store = InMemoryCalendarStore::default();
    let theirs = calendar(&store, "Bob", CalendarOwner::Account(second), true).await;
    let local = calendar(&store, "Ici", CalendarOwner::ThisComputer, true).await;
    let event = linked("d@x", "Déjeuner d'équipe");
    for id in [theirs.id, local.id] {
        store
            .create_object(id, &event)
            .await
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let codec = codec();
    let share = EventForMail {
        accounts: &accounts,
        query: &store,
        codec: &codec,
    };

    let mail = share
        .execute(theirs.id, "d@x", Some(first), itip_stamp())
        .await?;
    assert_eq!(mail.account, second, "compte de l'agenda");
    assert_eq!(mail.subject, "Déjeuner d'équipe");
    assert_eq!(mail.file_name, "Déjeuner d'équipe.ics");
    let decoded = codec.decode(&mail.bytes).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(decoded.method, Some(Method::Publish));
    assert_eq!(decoded.objects, vec![without_mail_links(&event)]);
    assert_eq!(codec.stamps(), vec![itip_stamp()]);

    // « Sur cet ordinateur » : le compte affiché, sinon le premier.
    let mail = share
        .execute(local.id, "d@x", Some(second), itip_stamp())
        .await?;
    assert_eq!(mail.account, second);
    let mail = share.execute(local.id, "d@x", None, itip_stamp()).await?;
    assert_eq!(mail.account, first);

    assert_eq!(
        share
            .execute(local.id, "absent@x", None, itip_stamp())
            .await,
        Err(CalendarShareFailure::UnknownEvent)
    );
    let unknown = CalendarId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        share.execute(unknown, "d@x", None, itip_stamp()).await,
        Err(CalendarShareFailure::UnknownCalendar)
    );
    Ok(())
}

#[tokio::test]
async fn an_event_of_this_computer_without_account_cannot_be_mailed() {
    let accounts = InMemoryAccountRepository::default();
    let store = InMemoryCalendarStore::default();
    let local = calendar(&store, "Ici", CalendarOwner::ThisComputer, true).await;
    store
        .create_object(local.id, &meeting("e@x", "Seul"))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let codec = codec();
    assert_eq!(
        EventForMail {
            accounts: &accounts,
            query: &store,
            codec: &codec,
        }
        .execute(local.id, "e@x", None, itip_stamp())
        .await,
        Err(CalendarShareFailure::NoAccount)
    );
}
