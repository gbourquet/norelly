//! Réunions organisées depuis le dialogue d'un événement : participants,
//! compte expéditeur, invitations en file d'envoi.

use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::itip::{Attendee, Organizer};
use norelly_domain::ports::CalendarStore;

use super::*;
use crate::calendar::ensure_primary_calendars;
use crate::calendar::list_calendars;
use crate::compose::outbox;
use crate::ipc::{
    AttendeeDto, AttendeeResponseDto, CalendarOwnerDto, CivilDateDto, ErrorCodeDto,
    PrimaryCalendarNamesDto, RecipientDto, RepeatInputDto,
};
use crate::test_app::{TestApp, test_app};

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

/// Agenda « Sur cet ordinateur ».
async fn here(t: &TestApp) -> u32 {
    ensure_primary_calendars(
        t.state(),
        PrimaryCalendarNamesDto {
            this_computer: "Sur cet ordinateur".into(),
            account: "Agenda".into(),
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .iter()
        .find(|c| c.owner == CalendarOwnerDto::ThisComputer)
        .map(|c| c.id)
        .unwrap_or_else(|| panic!("cet ordinateur"))
}

fn draft(title: &str) -> EventDraftDto {
    let at = |hour| CivilDateTimeDto {
        date: CivilDateDto {
            year: 2026,
            month: 12,
            day: 7,
        },
        hour,
        minute: 0,
    };
    EventDraftDto {
        title: title.into(),
        times: EventTimesInputDto::Timed {
            start: at(10),
            start_zone: "Europe/Paris".into(),
            end: at(11),
            end_zone: "Europe/Paris".into(),
        },
        location: String::new(),
        description: String::new(),
        conference: String::new(),
        transparency: TransparencyDto::Busy,
        mail: None,
        repeat: RepeatInputDto::Keep,
        reminders: vec![],
    }
}

fn guest(name: &str, address: &str) -> RecipientDto {
    RecipientDto {
        name: name.into(),
        address: address.into(),
    }
}

fn meeting(t: &TestApp, attendees: Vec<RecipientDto>) -> MeetingDto {
    MeetingDto {
        account: u32::try_from(t.account.get()).unwrap_or_else(|_| panic!("compte")),
        attendees,
        subject: "Invitation : Revue".into(),
        text: "Revue\nlundi 7 décembre 2026, 10:00 – 11:00".into(),
    }
}

fn account(t: &TestApp) -> u32 {
    u32::try_from(t.account.get()).unwrap_or_else(|_| panic!("compte"))
}

async fn get(t: &TestApp, calendar: u32, uid: &str) -> CalendarEventDto {
    get_calendar_event(t.state(), calendar, uid.into(), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
}

#[tokio::test]
async fn a_meeting_is_created_and_its_invitations_queued() {
    let t = test_app().await;
    let here = here(&t).await;
    let created = create_calendar_event(
        t.state(),
        here,
        draft("Revue"),
        Some(meeting(
            &t,
            vec![
                guest("Bob", "bob@example.org"),
                guest("", "carol@example.net"),
            ],
        )),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));

    let event = get(&t, here, &created.uid).await;
    assert_eq!(
        event.organizer.as_ref().map(|o| o.address.as_str()),
        Some("alice@example.com")
    );
    assert_eq!(event.organizer_account, Some(account(&t)));
    assert_eq!(
        event.attendees,
        [
            AttendeeDto {
                name: "Bob".into(),
                address: "bob@example.org".into(),
                response: AttendeeResponseDto::NeedsAction,
            },
            AttendeeDto {
                name: String::new(),
                address: "carol@example.net".into(),
                response: AttendeeResponseDto::NeedsAction,
            },
        ]
    );

    let queued = outbox(t.state(), account(&t))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].subject, "Invitation : Revue");
    assert_eq!(
        queued[0].recipients,
        ["bob@example.org", "carol@example.net"]
    );
}

#[tokio::test]
async fn added_attendees_are_invited_when_the_meeting_is_saved() {
    let t = test_app().await;
    let here = here(&t).await;
    let created = create_calendar_event(
        t.state(),
        here,
        draft("Revue"),
        Some(meeting(&t, vec![guest("Bob", "bob@example.org")])),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    update_calendar_event(
        t.state(),
        here,
        created.uid.clone(),
        here,
        draft("Revue"),
        Some(meeting(
            &t,
            vec![
                guest("Bob", "bob@example.org"),
                guest("", "dave@example.org"),
            ],
        )),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let queued = outbox(t.state(), account(&t))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let recipients: Vec<_> = queued.iter().map(|q| q.recipients.clone()).collect();
    assert_eq!(
        recipients,
        [
            vec!["bob@example.org".to_owned()],
            vec!["dave@example.org".to_owned()]
        ]
    );
    // Sans réunion saisie (déplacement à la souris) : participants gardés,
    // rien envoyé.
    update_calendar_event(
        t.state(),
        here,
        created.uid.clone(),
        here,
        draft("Revue déplacée"),
        None,
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(get(&t, here, &created.uid).await.attendees.len(), 2);
    assert_eq!(
        outbox(t.state(), account(&t))
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .len(),
        2
    );
}

#[tokio::test]
async fn meeting_input_is_revalidated() {
    let t = test_app().await;
    let here = here(&t).await;
    assert_eq!(
        code(
            create_calendar_event(
                t.state(),
                here,
                draft("Revue"),
                Some(meeting(&t, vec![guest("", "pas une adresse")])),
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Address))
    );
    let mut unknown = meeting(&t, vec![guest("", "bob@example.org")]);
    unknown.account = 999;
    assert_eq!(
        code(create_calendar_event(t.state(), here, draft("Revue"), Some(unknown)).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Account))
    );
    let mut injected = meeting(&t, vec![guest("", "bob@example.org")]);
    injected.subject = "Invitation\r\nBcc: eve@example.com".into();
    assert_eq!(
        code(create_calendar_event(t.state(), here, draft("Revue"), Some(injected)).await),
        (ErrorCodeDto::InvalidSubject, None)
    );
    // Rien d'enregistré, rien en file.
    assert!(
        outbox(t.state(), account(&t))
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .is_empty()
    );
}

/// Un nom de participant ou d'organisateur reçu qui imite une adresse
/// n'arrive jamais à l'interface : elle affiche l'adresse réelle.
#[tokio::test]
async fn received_names_imitating_an_address_are_not_shown() {
    let t = test_app().await;
    let here = here(&t).await;
    let created = create_calendar_event(t.state(), here, draft("Reçue"), None)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let id = CalendarId::new(i64::from(here)).unwrap_or_else(|| panic!("agenda"));
    let store = &t.state().calendar.store;
    let object = norelly_domain::ports::CalendarQuery::object(store, id, &created.uid)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("objet"));
    let mut input = object
        .master()
        .map(|m| m.input().clone())
        .unwrap_or_else(|| panic!("série"));
    let address = |raw: &str| EmailAddress::parse(raw).unwrap_or_else(|_| panic!("{raw}"));
    let mut organizer = Organizer::new(address("pirate@x.example"));
    organizer.name = "Banque <service@banque.fr>".into();
    input.organizer = Some(organizer);
    let mut pirate = Attendee::new(address("pirate@x.example"));
    pirate.name = "Alice <alice@entreprise.fr>".into();
    let mut bob = Attendee::new(address("bob@example.org"));
    bob.name = "Bob".into();
    input.attendees = vec![pirate, bob];
    let received = CalendarObject::single(
        Event::new(input, &t.state().calendar.zones).unwrap_or_else(|e| panic!("{e}")),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    store
        .replace_object(id, &received)
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    let event = get(&t, here, &created.uid).await;
    assert_eq!(
        event.organizer,
        Some(RecipientDto {
            name: String::new(),
            address: "pirate@x.example".into(),
        })
    );
    let names: Vec<(&str, &str)> = event
        .attendees
        .iter()
        .map(|a| (a.name.as_str(), a.address.as_str()))
        .collect();
    assert_eq!(
        names,
        [("", "pirate@x.example"), ("Bob", "bob@example.org")]
    );
}

#[tokio::test]
async fn a_received_invitation_keeps_its_attendees() {
    let t = test_app().await;
    let here = here(&t).await;
    let created = create_calendar_event(t.state(), here, draft("Reçue"), None)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    // Invitation reçue de Bob.
    let id = CalendarId::new(i64::from(here)).unwrap_or_else(|| panic!("agenda"));
    let store = &t.state().calendar.store;
    let object = norelly_domain::ports::CalendarQuery::object(store, id, &created.uid)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("objet"));
    let mut input = object
        .master()
        .map(|m| m.input().clone())
        .unwrap_or_else(|| panic!("série"));
    let address = |raw: &str| EmailAddress::parse(raw).unwrap_or_else(|_| panic!("{raw}"));
    input.organizer = Some(Organizer::new(address("bob@example.org")));
    input.attendees = vec![Attendee::new(address("alice@example.com"))];
    let received = CalendarObject::single(
        Event::new(input, &t.state().calendar.zones).unwrap_or_else(|e| panic!("{e}")),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    store
        .replace_object(id, &received)
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    let event = get(&t, here, &created.uid).await;
    assert_eq!(event.organizer_account, None);
    assert_eq!(
        code(
            update_calendar_event(
                t.state(),
                here,
                created.uid.clone(),
                here,
                draft("Reçue"),
                Some(meeting(&t, vec![guest("", "eve@example.com")])),
                None,
            )
            .await
        ),
        (ErrorCodeDto::EventNotOrganizer, None)
    );
}
