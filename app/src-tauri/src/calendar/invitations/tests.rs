use norelly_domain::calendar::itip::RawInvitation;
use norelly_domain::mailbox::{MailboxName, MailboxRole, RemoteMailbox, Uid};
use norelly_domain::ports::{AccountRepository, InvitationStore, MailStore, OutboxStore};
use norelly_test_support::calendar_contracts::SAMPLE_INVITATION;

use super::*;
use crate::calendar::ensure_primary_calendars;
use crate::ipc::{
    CivilDateDto, CivilDateTimeDto, CounterProposalDto, CounterStateDto, ErrorCodeDto,
    EventTimesDto, EventTimesInputDto, PrimaryCalendarNamesDto, SentCounterDto,
};
use crate::test_app::{TestApp, test_app};

/// Lie l'invitation `icalendar`, de méthode `method`, au message d'UID 1
/// de la boîte de réception (en remplaçant celle qu'il portait).
async fn record(t: &TestApp, method: Method, icalendar: &str) {
    let store = &t.state().mail.store;
    let inbox = store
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
        .unwrap_or_else(|| panic!("INBOX"));
    let raw = RawInvitation::new(method, "revue@norelly.test", icalendar.as_bytes().to_vec())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        store
            .record_invitation(inbox, Uid::new(1).unwrap_or_else(|| panic!("uid")), &raw)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    );
}

/// Lie l'invitation `icalendar` au message d'UID 1 et l'applique à
/// l'agenda.
async fn invite_with(t: &TestApp, method: Method, icalendar: &str) {
    record(t, method, icalendar).await;
    ensure_primary_calendars(
        t.state(),
        PrimaryCalendarNamesDto {
            this_computer: "Sur cet ordinateur".into(),
            account: "Agenda".into(),
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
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

/// Lie l'invitation d'exemple au message d'UID 1 de la boîte de réception
/// et l'applique à l'agenda.
async fn invite(t: &TestApp) {
    invite_with(t, Method::Request, SAMPLE_INVITATION).await;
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
    invite_with(t, Method::Request, &with_e1).await;
    let proposal = with_e1
        .replace("METHOD:REQUEST", "METHOD:COUNTER")
        .replace("T100000", "T140000")
        .replace("T110000", "T150000")
        .replace("SUMMARY:", "COMMENT:Plutôt l'après-midi\r\nSUMMARY:");
    record(t, Method::Counter, &proposal).await;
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
    invite_with(&t, Method::Request, INVITED).await;
    propose_new_time(t.state(), first(&t), proposal(5, 14, 15))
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

    let card = message_invitation(t.state(), first(&t), "Europe/Paris".into())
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
    invite_with(&t, Method::Request, INVITED).await;
    let code = |r: Result<(), IpcError>| match r {
        Err(e) => (e.code, e.field),
        Ok(()) => panic!("erreur attendue"),
    };
    assert_eq!(
        code(propose_new_time(t.state(), 0, proposal(5, 14, 15)).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    assert_eq!(
        code(propose_new_time(t.state(), first(&t), proposal(2, 10, 11)).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::EventTimes))
    );
    assert_eq!(
        code(propose_new_time(t.state(), first(&t), proposal(5, 15, 14)).await).0,
        ErrorCodeDto::EventEndBeforeStart
    );
    let mut hostile = proposal(5, 14, 15);
    hostile.subject = "Objet\r\nBcc: eve@example.com".into();
    assert_eq!(
        code(propose_new_time(t.state(), first(&t), hostile).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    let mut garbled = proposal(5, 14, 15);
    garbled.comment = "a\u{202E}b".into();
    assert_eq!(
        code(propose_new_time(t.state(), first(&t), garbled).await),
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
