use norelly_domain::calendar::agenda::{CalendarId, CalendarOwner};
use norelly_domain::calendar::itip::RawInvitation;
use norelly_domain::mailbox::{
    Correspondent, MailboxId, MailboxName, MailboxRole, RemoteMailbox, Uid, UidValidity,
};
use norelly_domain::ports::{
    AccountRepository, CalendarCodec, CalendarQuery, CalendarStore, InvitationStore, MailStore,
    MessageListQuery, OutboxStore, SyncBatch,
};
use norelly_domain::sync::MailboxSyncState;
use norelly_test_support::calendar_contracts::SAMPLE_INVITATION;
use norelly_test_support::mail_contracts::sample_message;

use super::*;
use crate::calendar::ensure_primary_calendars;
use crate::ipc::{
    CivilDateDto, CivilDateTimeDto, CounterProposalDto, CounterStateDto, ErrorCodeDto,
    EventTimesDto, EventTimesInputDto, PrimaryCalendarNamesDto, SentCounterDto,
};
use crate::test_app::{TestApp, test_app};

/// Boîte de réception de l'application.
async fn inbox(t: &TestApp) -> MailboxId {
    t.state()
        .mail
        .store
        .replace_mailboxes(
            t.account,
            &["INBOX", "Corbeille", "Envoyés"].map(|name| RemoteMailbox {
                name: MailboxName::parse(name).unwrap_or_else(|_| panic!("{name}")),
                delimiter: Some('/'),
                role: match name {
                    "INBOX" => MailboxRole::Inbox,
                    "Corbeille" => MailboxRole::Trash,
                    _ => MailboxRole::Sent,
                },
                selectable: true,
            }),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|m| m.mailbox.name.is_inbox())
        .map(|m| m.id)
        .unwrap_or_else(|| panic!("INBOX"))
}

/// Lie l'invitation `icalendar`, de méthode `method`, au message d'UID
/// `uid` de la boîte de réception (en remplaçant celle qu'il portait).
async fn record_on(t: &TestApp, uid: u32, method: Method, icalendar: &str) {
    let inbox = inbox(t).await;
    let raw = RawInvitation::new(method, "revue@norelly.test", icalendar.as_bytes().to_vec())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        t.state()
            .mail
            .store
            .record_invitation(inbox, Uid::new(uid).unwrap_or_else(|| panic!("uid")), &raw)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    );
}

/// Lie l'invitation `icalendar`, de méthode `method`, au message d'UID 1
/// (de e1@example.com).
async fn record(t: &TestApp, method: Method, icalendar: &str) {
    record_on(t, 1, method, icalendar).await;
}

/// Message d'UID 3 de la boîte de réception, envoyé par `from` ; rend son
/// identifiant.
async fn message_from(t: &TestApp, from: &str) -> u32 {
    let inbox = inbox(t).await;
    let mut message = sample_message(3, 3_000, false);
    message.meta.headers.from = vec![Correspondent::new("", from)];
    let store = &t.state().mail.store;
    store
        .apply_sync(
            inbox,
            &SyncBatch {
                new: vec![message],
                state: MailboxSyncState {
                    uid_validity: UidValidity::new(7),
                    uid_next: Uid::new(4),
                    ..MailboxSyncState::default()
                },
                ..SyncBatch::default()
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let id = store
        .page(inbox, None, 10)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .items
        .iter()
        .find(|i| i.from.as_ref().is_some_and(|f| f.address == from))
        .map(|i| i.id)
        .unwrap_or_else(|| panic!("message de {from}"));
    u32::try_from(id.get()).unwrap_or_else(|_| panic!("id"))
}

/// Agendas principaux créés ; rend celui du compte.
async fn primary(t: &TestApp) -> CalendarId {
    ensure_primary_calendars(
        t.state(),
        PrimaryCalendarNamesDto {
            this_computer: "Sur cet ordinateur".into(),
            account: "Agenda".into(),
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    t.state()
        .calendar
        .store
        .calendars()
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|c| c.stored.primary && c.stored.calendar.owner == CalendarOwner::Account(t.account))
        .map(|c| c.stored.id)
        .unwrap_or_else(|| panic!("agenda principal du compte"))
}

/// Réunion `icalendar` que l'utilisateur (alice@example.com) organise,
/// enregistrée dans l'agenda principal de son compte ; puis le message
/// d'UID 1 (de e1@example.com) en porte une copie.
async fn own_meeting(t: &TestApp, icalendar: &str) {
    let calendar = primary(t).await;
    let object = crate::state::calendar_codec()
        .decode(icalendar.as_bytes())
        .unwrap_or_else(|e| panic!("{e}"))
        .objects
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("réunion"));
    t.state()
        .calendar
        .store
        .create_object(calendar, &object)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    record(t, Method::Request, icalendar).await;
}

/// Lie l'invitation `icalendar` au message d'UID `uid` et l'applique à
/// l'agenda : elle y entre d'elle-même.
async fn invite_with(t: &TestApp, uid: u32, method: Method, icalendar: &str) {
    record_on(t, uid, method, icalendar).await;
    primary(t).await;
    let account = t
        .state()
        .accounts
        .get(t.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("compte"));
    assert_eq!(
        apply_received(&t.state().mail.store, &t.state().calendar.store, &account).await,
        1
    );
}

/// Réunion d'exemple d'Alice (l'utilisateur) dans son agenda, et sa
/// copie sur le message d'UID 1.
async fn invite(t: &TestApp) {
    own_meeting(t, SAMPLE_INVITATION).await;
}

/// Message d'UID 1 (le plus ancien des deux messages de l'application).
fn first(t: &TestApp) -> u32 {
    let id = t.messages.last().unwrap_or_else(|| panic!("message"));
    u32::try_from(id.get()).unwrap_or_else(|_| panic!("id"))
}

#[tokio::test]
async fn the_card_of_an_invitation_is_read_in_the_user_time_zone() {
    let t = test_app().await;
    invite(&t).await;
    let card = message_invitation(t.state(), first(&t), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.method, ItipMethodDto::Request);
    assert_eq!(card.title, "Revue de projet");
    assert_eq!(card.start.as_deref(), Some("2025-06-02T10:00:00"));
    assert_eq!(card.end.as_deref(), Some("2025-06-02T11:00:00"));
    assert_eq!(card.status, Some(EventStatusDto::Tentative));
    // Envoyé par e1@example.com au nom d'alice@example.com.
    assert_eq!(card.organizer_check, OrganizerCheckDto::Mismatch);
    let organizer = card
        .organizer
        .clone()
        .unwrap_or_else(|| panic!("organisateur"));
    assert_eq!(
        (organizer.address.as_str(), organizer.is_self),
        ("alice@example.com", true)
    );
    assert_eq!(
        card.attendees
            .iter()
            .map(|a| (a.address.as_str(), a.partstat, a.is_self))
            .collect::<Vec<_>>(),
        [
            ("alice@example.com", PartStatDto::Accepted, true),
            ("bob@example.org", PartStatDto::NeedsAction, false)
        ]
    );
    assert_eq!(card.own, Some(PartStatDto::Accepted));
    assert!(card.in_calendar.is_some(), "ajoutée à l'agenda");
    assert!(!card.pending, "déjà acceptée par l'utilisateur");
    assert!(card.conflicts.is_empty());
    // L'utilisateur est l'organisateur : il ne se répond pas.
    assert!(!card.respondable);

    // Vue de New York : six heures plus tôt.
    let new_york = message_invitation(t.state(), first(&t), "America/New_York".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    assert_eq!(new_york.start.as_deref(), Some("2025-06-02T04:00:00"));
}

/// Un nom d'organisateur ou de participant reçu qui imite une adresse,
/// ou qui nomme un domaine, n'arrive jamais à la carte : elle affiche
/// l'adresse réelle.
#[tokio::test]
async fn received_names_imitating_an_address_are_not_shown_on_the_card() {
    let t = test_app().await;
    let forged = SAMPLE_INVITATION
        .replace(
            "ORGANIZER;CN=Alice Martin:mailto:alice@example.com",
            "ORGANIZER;CN=\"Banque <service@banque.fr>\":mailto:pirate@x.example",
        )
        .replace(
            "ATTENDEE;ROLE=OPT-PARTICIPANT",
            "ATTENDEE;CN=\"Alice <alice@entreprise.fr>\":mailto:pirate@x.example\r\n\
             ATTENDEE;CN=Service securite.banque.fr:mailto:pirate2@x.example\r\n\
             ATTENDEE;CN=Alice \u{202E}rf.esirpertne:mailto:pirate3@x.example\r\n\
             ATTENDEE;CN=Bob;ROLE=OPT-PARTICIPANT",
        );
    record(&t, Method::Request, &forged).await;
    let card = message_invitation(t.state(), first(&t), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    let organizer = card.organizer.unwrap_or_else(|| panic!("organisateur"));
    assert_eq!(
        (organizer.name.as_str(), organizer.address.as_str()),
        ("", "pirate@x.example")
    );
    assert_eq!(
        card.attendees
            .iter()
            .map(|a| (a.name.as_str(), a.address.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Alice Martin", "alice@example.com"),
            ("", "pirate@x.example"),
            ("", "pirate2@x.example"),
            ("", "pirate3@x.example"),
            ("Bob", "bob@example.org"),
        ]
    );
}

#[tokio::test]
async fn a_message_without_invitation_has_no_card() {
    let t = test_app().await;
    let id = u32::try_from(t.messages[0].get()).unwrap_or_else(|_| panic!("id"));
    assert_eq!(
        message_invitation(t.state(), id, "Europe/Paris".into())
            .await
            .unwrap_or_else(|e| panic!("{e:?}")),
        None
    );
}

#[tokio::test]
async fn the_card_rejects_an_invalid_message_or_zone() {
    let t = test_app().await;
    let code = |r: Result<Option<InvitationDto>, IpcError>| match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    };
    assert_eq!(
        code(message_invitation(t.state(), 0, "Europe/Paris".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    assert_eq!(
        code(message_invitation(t.state(), first(&t), "Mars/Olympus".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
}

/// Réunion d'Alice (le compte) où e1@example.com est invité, dans
/// l'agenda ; puis le message d'UID 1 (de e1@example.com) porte sa
/// proposition : 14 h - 15 h, avec un mot.
async fn counter(t: &TestApp) {
    let with_e1 = SAMPLE_INVITATION.replace(
        "END:VEVENT",
        "ATTENDEE;CN=E1;PARTSTAT=ACCEPTED:mailto:e1@example.com\r\nEND:VEVENT",
    );
    own_meeting(t, &with_e1).await;
    let proposal = with_e1
        .replace("METHOD:REQUEST", "METHOD:COUNTER")
        .replace("T100000", "T140000")
        .replace("T110000", "T150000")
        .replace("SUMMARY:", "COMMENT:Plutôt l'après-midi\r\nSUMMARY:");
    record(t, Method::Counter, &proposal).await;
}

/// Le nom de qui propose un autre horaire est relu comme celui d'un
/// participant : imitant une adresse, il n'est pas montré.
#[tokio::test]
async fn the_name_of_a_proposer_imitating_an_address_is_not_shown() {
    let t = test_app().await;
    let with_e1 = SAMPLE_INVITATION.replace(
        "END:VEVENT",
        "ATTENDEE;CN=\"Bob <bob@example.org>\";PARTSTAT=ACCEPTED:mailto:e1@example.com\r\n\
         END:VEVENT",
    );
    own_meeting(&t, &with_e1).await;
    let proposal = with_e1
        .replace("METHOD:REQUEST", "METHOD:COUNTER")
        .replace("T100000", "T140000")
        .replace("T110000", "T150000");
    record(&t, Method::Counter, &proposal).await;
    let card = message_invitation(t.state(), first(&t), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    let proposer = card
        .counter
        .unwrap_or_else(|| panic!("proposition"))
        .proposer;
    assert_eq!(
        (proposer.name.as_str(), proposer.address.as_str()),
        ("", "e1@example.com")
    );
}

#[tokio::test]
async fn a_time_proposal_shows_both_times_and_is_declined_once() {
    let t = test_app().await;
    counter(&t).await;
    let card = message_invitation(t.state(), first(&t), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.method, ItipMethodDto::Counter);
    assert_eq!(card.start.as_deref(), Some("2025-06-02T14:00:00"));
    let proposal = card.counter.unwrap_or_else(|| panic!("proposition"));
    assert_eq!(proposal.proposer.address, "e1@example.com");
    assert_eq!(proposal.comment, "Plutôt l'après-midi");
    assert_eq!(
        proposal.current_start.as_deref(),
        Some("2025-06-02T10:00:00")
    );
    assert_eq!(proposal.current_end.as_deref(), Some("2025-06-02T11:00:00"));
    assert_eq!(proposal.state, CounterStateDto::Pending);
    assert!(!proposal.authenticated);

    decline_counter(
        t.state(),
        first(&t),
        "Refusé".into(),
        "Horaire maintenu".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let outbox = t
        .state()
        .mail
        .compose
        .outbox(t.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        outbox
            .iter()
            .map(|i| (i.subject.as_str(), i.message.recipients.clone()))
            .collect::<Vec<_>>(),
        [("Refusé", vec!["e1@example.com".to_owned()])]
    );
    let card = message_invitation(t.state(), first(&t), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    assert_eq!(
        card.counter.map(|c| c.state),
        Some(CounterStateDto::Declined)
    );
    let again = accept_counter(t.state(), first(&t), "s".into(), "t".into()).await;
    assert_eq!(
        again.map_err(|e| e.code),
        Err(ErrorCodeDto::CounterNotPending)
    );
}

#[tokio::test]
async fn an_accepted_time_proposal_moves_the_meeting() {
    let t = test_app().await;
    counter(&t).await;
    accept_counter(
        t.state(),
        first(&t),
        "Mis à jour".into(),
        "Nouvel horaire".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let outbox = t
        .state()
        .mail
        .compose
        .outbox(t.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].subject, "Mis à jour");
    assert_eq!(
        outbox[0].message.recipients,
        ["bob@example.org", "e1@example.com"]
    );
    let card = message_invitation(t.state(), first(&t), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    let proposal = card.counter.unwrap_or_else(|| panic!("proposition"));
    assert_eq!(proposal.state, CounterStateDto::Accepted);
    assert_eq!(
        proposal.current_start.as_deref(),
        Some("2025-06-02T14:00:00")
    );
}

#[tokio::test]
async fn answering_a_proposal_rejects_an_invalid_message() {
    let t = test_app().await;
    let code = |r: Result<(), IpcError>| r.map_err(|e| (e.code, e.field));
    assert_eq!(
        code(accept_counter(t.state(), 0, "s".into(), "t".into()).await),
        Err((ErrorCodeDto::InvalidInput, Some(FieldDto::Message)))
    );
    // Message sans proposition.
    assert_eq!(
        code(decline_counter(t.state(), first(&t), "s".into(), "t".into()).await),
        Err((ErrorCodeDto::NotFound, Some(FieldDto::Message)))
    );
}

/// Invitation de Carol, où l'utilisateur (alice@example.com) est invité.
const INVITED: &str = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Norelly//Tests//FR\r\n\
METHOD:REQUEST\r\n\
BEGIN:VEVENT\r\n\
UID:revue@norelly.test\r\n\
SEQUENCE:1\r\n\
DTSTART;TZID=Europe/Paris:20250602T100000\r\n\
DTEND;TZID=Europe/Paris:20250602T110000\r\n\
SUMMARY:Revue de projet\r\n\
ORGANIZER;CN=Carol:mailto:carol@example.net\r\n\
ATTENDEE;PARTSTAT=ACCEPTED:mailto:carol@example.net\r\n\
ATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:alice@example.com\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

fn june(day: u8, hour: u8) -> CivilDateTimeDto {
    CivilDateTimeDto {
        date: CivilDateDto {
            year: 2025,
            month: 6,
            day,
        },
        hour,
        minute: 0,
    }
}

fn proposal(day: u8, start: u8, end: u8) -> CounterProposalDto {
    CounterProposalDto {
        times: EventTimesInputDto::Timed {
            start: june(day, start),
            start_zone: "Europe/Paris".into(),
            end: june(day, end),
            end_zone: "Europe/Paris".into(),
        },
        comment: "Jeudi m'irait mieux.".into(),
        subject: "Nouvel horaire proposé : Revue de projet".into(),
        text: "Alice propose jeudi 5 juin, 14:00.".into(),
    }
}

#[tokio::test]
async fn proposing_a_new_time_queues_a_counter_and_shows_it_on_the_card() {
    let t = test_app().await;
    let carol = message_from(&t, "carol@example.net").await;
    invite_with(&t, 3, Method::Request, INVITED).await;
    propose_new_time(t.state(), carol, proposal(5, 14, 15))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));

    let outbox = t
        .state()
        .mail
        .compose
        .outbox(t.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].message.recipients, ["carol@example.net"]);
    let raw = String::from_utf8_lossy(&outbox[0].message.raw).replace("\r\n ", "");
    assert!(raw.contains("METHOD:COUNTER"), "{raw}");
    assert!(raw.contains("COMMENT:Jeudi m'irait mieux."), "{raw}");

    let card = message_invitation(t.state(), carol, "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    assert_eq!(
        card.sent_counter,
        Some(SentCounterDto {
            times: EventTimesDto::Timed {
                start: "2025-06-05T14:00:00".into(),
                start_zone: "Europe/Paris".into(),
                end: "2025-06-05T15:00:00".into(),
                end_zone: "Europe/Paris".into(),
            },
            declined: false,
        })
    );
}

#[tokio::test]
async fn a_proposal_is_revalidated() {
    let t = test_app().await;
    let carol = message_from(&t, "carol@example.net").await;
    invite_with(&t, 3, Method::Request, INVITED).await;
    let code = |r: Result<(), IpcError>| match r {
        Err(e) => (e.code, e.field),
        Ok(()) => panic!("erreur attendue"),
    };
    assert_eq!(
        code(propose_new_time(t.state(), 0, proposal(5, 14, 15)).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    assert_eq!(
        code(propose_new_time(t.state(), carol, proposal(2, 10, 11)).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventTimes))
    );
    assert_eq!(
        code(propose_new_time(t.state(), carol, proposal(5, 15, 14)).await).0,
        ErrorCodeDto::EventEndBeforeStart
    );
    let mut hostile = proposal(5, 14, 15);
    hostile.subject = "Objet\r\nBcc: eve@example.com".into();
    assert_eq!(
        code(propose_new_time(t.state(), carol, hostile).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    let mut garbled = proposal(5, 14, 15);
    garbled.comment = "a\u{202E}b".into();
    assert_eq!(
        code(propose_new_time(t.state(), carol, garbled).await),
        (
            ErrorCodeDto::InvalidInput,
            Some(FieldDto::InvitationComment)
        )
    );
    assert!(
        t.state()
            .mail
            .compose
            .outbox(t.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}

#[tokio::test]
async fn the_organizer_cannot_propose_a_new_time_to_himself() {
    let t = test_app().await;
    // L'utilisateur organise la réunion d'exemple.
    invite(&t).await;
    let result = propose_new_time(t.state(), first(&t), proposal(5, 14, 15)).await;
    assert!(
        matches!(&result, Err(e) if e.code == ErrorCodeDto::InvalidInput && e.field == Some(FieldDto::Event)),
        "{result:?}"
    );
}
