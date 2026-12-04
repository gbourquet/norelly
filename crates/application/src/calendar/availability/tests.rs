use std::sync::{Arc, Mutex};

use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::event::{EventInput, Transparency};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::{Date, DateTime, Time, TimeZoneId};
use norelly_domain::calendar::zone::zoned_instant;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::CalendarStore;
use norelly_test_support::calendar_contracts::{FakeRecurrenceExpander, FakeTimeZones};
use norelly_test_support::calendar_store_contracts::{
    InMemoryCalendarStore, paris, series, single_event,
};
use norelly_test_support::calendar_sync_contracts::dav_url;
use norelly_test_support::freebusy_contracts::{FakeFreeBusyClient, FreeBusyModel, credentials};

use super::*;

fn zone() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"))
}

fn day(d: u8) -> Date {
    Date::new(2026, 6, d).unwrap_or_else(|e| panic!("{e}"))
}

/// Heure murale de Paris, le `d` juin 2026 (lundi 1er).
fn local(d: u8, h: u8, m: u8) -> Instant {
    let time = Time::new(h, m, 0).unwrap_or_else(|e| panic!("{e}"));
    zoned_instant(&FakeTimeZones, &zone(), DateTime::new(day(d), time))
        .unwrap_or_else(|e| panic!("{e:?}"))
}

fn slot(start: Instant, end: Instant) -> TimeSlot {
    TimeSlot::new(start, end).unwrap_or_else(|| panic!("période"))
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"))
}

async fn store_with(objects: Vec<CalendarObject>) -> InMemoryCalendarStore {
    let store = InMemoryCalendarStore::default();
    let calendar = store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Travail").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            false,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    for object in objects {
        add(&store, calendar, object).await;
    }
    store
}

async fn add(store: &InMemoryCalendarStore, calendar: CalendarId, object: CalendarObject) {
    store
        .create_object(calendar, &object)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
}

fn free_event(uid: &str, d: u8, h: u8) -> CalendarObject {
    let busy = single_event(uid, paris(day(d), h, 0));
    let mut input: EventInput = busy
        .master()
        .unwrap_or_else(|| panic!("événement"))
        .input()
        .clone();
    input.transparency = Transparency::Free;
    CalendarObject::single(
        norelly_domain::calendar::event::Event::new(input, &FakeTimeZones)
            .unwrap_or_else(|e| panic!("{e}")),
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

fn query(attendees: &[&str], remote: Option<RemoteAccess>) -> AvailabilityQuery {
    AvailabilityQuery {
        window: AvailabilityWindow::new(day(1), 2, zone(), &FakeTimeZones)
            .unwrap_or_else(|e| panic!("{e}")),
        length: MeetingLength::new(60).unwrap_or_else(|| panic!("durée")),
        now: local(1, 0, 0),
        organizer: Some(address("moi@exemple.fr")),
        attendees: attendees.iter().map(|a| address(a)).collect(),
        remote,
        request_id: "req-1".to_owned(),
        exclude: None,
    }
}

/// Accès au serveur ; sa boîte d'envoi est celle annoncée pour l'envoi
/// des invitations, s'il en annonce une.
fn access_with(outbox: bool) -> RemoteAccess {
    RemoteAccess {
        credentials: credentials("u", "secret"),
        outbox: outbox.then(|| dav_url("https://dav.exemple.fr/dav/outbox/u/")),
    }
}

fn access() -> RemoteAccess {
    access_with(true)
}

fn server() -> Arc<Mutex<FreeBusyModel>> {
    let mut model = FreeBusyModel::default();
    // Ana est occupée le lundi de 9 h à 12 h et de 13 h à 18 h (Paris,
    // UTC+2 en juin).
    model.set_busy(
        "ana@exemple.fr",
        &[
            "20260601T070000Z/20260601T100000Z",
            "20260601T110000Z/20260601T160000Z",
        ],
    );
    Arc::new(Mutex::new(model))
}

async fn read(
    store: &InMemoryCalendarStore,
    client: &FakeFreeBusyClient,
    request: &AvailabilityQuery,
) -> Availability {
    ReadAvailability {
        query: store,
        expander: &FakeRecurrenceExpander::default(),
        zones: &FakeTimeZones,
        free_busy: client,
    }
    .execute(request)
    .await
    .unwrap_or_else(|e| panic!("{e}"))
}

#[tokio::test]
async fn propres_disponibilites_depuis_l_agenda_local() {
    let store = store_with(vec![
        single_event("reunion", paris(day(1), 9, 0)),
        free_event("libre", 1, 14),
        series(
            "point",
            paris(day(1), 11, 0),
            Frequency::Daily,
            RecurrenceEnd::Count(2),
        ),
    ])
    .await;
    let client = FakeFreeBusyClient::new(server(), "u", "secret");
    let availability = read(&store, &client, &query(&[], None)).await;
    assert_eq!(
        availability.own,
        vec![
            slot(local(1, 9, 0), local(1, 10, 0)),
            slot(local(1, 11, 0), local(1, 12, 0)),
            slot(local(2, 11, 0), local(2, 12, 0)),
        ]
    );
    assert!(!availability.own_incomplete);
    assert_eq!(availability.source, AttendeeSource::NoAttendee);
    assert!(availability.attendees.is_empty());
    assert_eq!(
        availability.free,
        vec![
            slot(local(1, 10, 0), local(1, 11, 0)),
            slot(local(1, 12, 0), local(1, 18, 0)),
            slot(local(2, 9, 0), local(2, 11, 0)),
            slot(local(2, 12, 0), local(2, 18, 0)),
        ]
    );
    assert_eq!(
        availability.suggestions,
        vec![
            slot(local(1, 10, 0), local(1, 11, 0)),
            slot(local(1, 12, 0), local(1, 13, 0)),
            slot(local(2, 9, 0), local(2, 10, 0)),
            slot(local(2, 12, 0), local(2, 13, 0)),
        ]
    );
}

#[tokio::test]
async fn disponibilites_des_participants_par_le_serveur() {
    let store = store_with(vec![single_event("reunion", paris(day(1), 10, 0))]).await;
    let client = FakeFreeBusyClient::new(server(), "u", "secret");
    let availability = read(
        &store,
        &client,
        &query(&["ana@exemple.fr", "zoe@exemple.fr"], Some(access())),
    )
    .await;
    assert_eq!(availability.source, AttendeeSource::Server);
    assert_eq!(
        availability.attendees,
        vec![
            (
                address("ana@exemple.fr"),
                ParticipantBusy::Known(vec![
                    slot(local(1, 9, 0), local(1, 12, 0)),
                    slot(local(1, 13, 0), local(1, 18, 0)),
                ])
            ),
            (address("zoe@exemple.fr"), ParticipantBusy::Unknown),
        ]
    );
    // Lundi : seul 12 h - 13 h est libre pour tous.
    assert_eq!(
        availability.suggestions.first(),
        Some(&slot(local(1, 12, 0), local(1, 13, 0)))
    );
    assert_eq!(
        availability.suggestions.get(1),
        Some(&slot(local(2, 9, 0), local(2, 10, 0)))
    );
}

#[tokio::test]
async fn sans_agenda_en_ligne_seulement_ses_disponibilites() {
    let store = store_with(vec![]).await;
    let client = FakeFreeBusyClient::new(server(), "u", "secret");
    let availability = read(&store, &client, &query(&["ana@exemple.fr"], None)).await;
    assert_eq!(availability.source, AttendeeSource::NotLinked);
    assert_eq!(
        availability.attendees,
        vec![(address("ana@exemple.fr"), ParticipantBusy::Unknown)]
    );
    assert_eq!(
        availability.suggestions.first(),
        Some(&slot(local(1, 9, 0), local(1, 10, 0)))
    );

    let mut anonymous = query(&["ana@exemple.fr"], Some(access()));
    anonymous.organizer = None;
    let availability = read(&store, &client, &anonymous).await;
    assert_eq!(availability.source, AttendeeSource::NotLinked);
}

#[tokio::test]
async fn serveur_injoignable_ou_sans_boite_d_envoi() {
    let store = store_with(vec![]).await;
    let offline = FakeFreeBusyClient::new(server(), "u", "secret");
    offline.set_offline(true);
    let request = query(&["ana@exemple.fr"], Some(access()));
    let availability = read(&store, &offline, &request).await;
    assert_eq!(availability.source, AttendeeSource::Unavailable);
    assert_eq!(
        availability.attendees,
        vec![(address("ana@exemple.fr"), ParticipantBusy::Unknown)]
    );
    assert_eq!(
        availability.suggestions.first(),
        Some(&slot(local(1, 9, 0), local(1, 10, 0)))
    );

    let refused = FakeFreeBusyClient::new(server(), "u", "autre");
    let availability = read(&store, &refused, &request).await;
    assert_eq!(availability.source, AttendeeSource::Unavailable);

    let client = FakeFreeBusyClient::new(server(), "u", "secret");
    let no_outbox = query(&["ana@exemple.fr"], Some(access_with(false)));
    let availability = read(&store, &client, &no_outbox).await;
    assert_eq!(availability.source, AttendeeSource::NotSupported);
}

#[tokio::test]
async fn agenda_illisible_signale() {
    // Une série mensuelle : le faux développement la refuse.
    let store = store_with(vec![series(
        "mensuel",
        paris(day(1), 9, 0),
        Frequency::Monthly,
        RecurrenceEnd::Count(3),
    )])
    .await;
    let client = FakeFreeBusyClient::new(server(), "u", "secret");
    let availability = read(&store, &client, &query(&[], None)).await;
    assert!(availability.own_incomplete);
}

#[tokio::test]
async fn la_reunion_modifiee_n_occupe_pas_son_creneau() {
    let store = store_with(vec![
        single_event("reunion", paris(day(1), 9, 0)),
        single_event("autre", paris(day(1), 14, 0)),
    ])
    .await;
    let client = FakeFreeBusyClient::new(server(), "u", "secret");
    let mut request = query(&[], None);
    request.exclude = Some("reunion".to_owned());
    let availability = read(&store, &client, &request).await;
    assert_eq!(
        availability.own,
        vec![slot(local(1, 14, 0), local(1, 15, 0))]
    );
}
