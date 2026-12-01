use norelly_domain::calendar::itip::{Method, RawInvitation};
use norelly_domain::mailbox::{MailboxName, MailboxRole, RemoteMailbox, Uid};
use norelly_domain::ports::{CalendarQuery, MailStore, OutboxStore};
use norelly_test_support::calendar_contracts::SAMPLE_INVITATION;

use super::*;
use crate::calendar::ensure_primary_calendars;
use crate::calendar::invitations::message_invitation;
use crate::ipc::{PartStatDto, PrimaryCalendarNamesDto};
use crate::test_app::{TestApp, test_app};

const UID: &str = "point@norelly.test";

/// Invitation de Carol au compte de l'application (alice@example.com).
const FROM_CAROL: &str = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Norelly//Tests//FR\r\n\
METHOD:REQUEST\r\n\
BEGIN:VEVENT\r\n\
UID:point@norelly.test\r\n\
SEQUENCE:3\r\n\
DTSTART;TZID=Europe/Paris:20250602T100000\r\n\
DTEND;TZID=Europe/Paris:20250602T110000\r\n\
SUMMARY:Point hebdomadaire\r\n\
ORGANIZER;CN=Carol:mailto:carol@example.net\r\n\
ATTENDEE;ROLE=CHAIR;PARTSTAT=ACCEPTED:mailto:carol@example.net\r\n\
ATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:alice@example.com\r\n\
ATTENDEE;PARTSTAT=TENTATIVE:mailto:dave@example.org\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

/// Lie l'invitation `ics` (d'UID `uid`) au message d'UID 1 de la boîte de
/// réception, crée les agendas principaux ; renvoie l'identifiant du
/// message.
async fn invite(t: &TestApp, uid: &str, ics: &str) -> u32 {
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
    let raw = RawInvitation::new(Method::Request, uid, ics.as_bytes().to_vec())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        store
            .record_invitation(inbox, Uid::new(1).unwrap_or_else(|| panic!("uid")), &raw)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    );
    ensure_primary_calendars(
        t.state(),
        PrimaryCalendarNamesDto {
            this_computer: "Sur cet ordinateur".into(),
            account: "Agenda".into(),
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let id = t.messages.last().unwrap_or_else(|| panic!("message"));
    u32::try_from(id.get()).unwrap_or_else(|_| panic!("id"))
}

fn reply(comment: &str) -> InvitationReplyDto {
    InvitationReplyDto {
        subject: "Accepté : Point hebdomadaire".into(),
        text: "Alice a accepté l'invitation.".into(),
        comment: comment.into(),
    }
}

async fn own_response(t: &TestApp, message: u32) -> Option<PartStatDto> {
    message_invitation(t.state(), message, "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"))
        .own
}

#[tokio::test]
async fn accepting_records_the_answer_and_queues_the_reply() {
    let t = test_app().await;
    let message = invite(&t, UID, FROM_CAROL).await;
    let card = message_invitation(t.state(), message, "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    assert!(card.respondable);

    respond_to_invitation(
        t.state(),
        message,
        InvitationResponseDto::Accept,
        Some(reply("Avec plaisir")),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));

    let card = message_invitation(t.state(), message, "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.own, Some(PartStatDto::Accepted));
    assert!(card.in_calendar.is_some());
    assert!(!card.pending);
    // L'utilisateur, dans la liste des participants, avec sa réponse.
    assert_eq!(
        card.attendees
            .iter()
            .find(|a| a.is_self)
            .map(|a| a.partstat),
        Some(PartStatDto::Accepted)
    );

    let queued = t
        .state()
        .mail
        .compose
        .outbox(t.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].message.from, "alice@example.com");
    assert_eq!(queued[0].message.recipients, ["carol@example.net"]);
    let raw = String::from_utf8_lossy(&queued[0].message.raw);
    assert!(raw.contains("METHOD:REPLY"), "{raw}");
    // Partie en quoted-printable : « = » s'écrit « =3D ».
    assert!(raw.contains("PARTSTAT=3DACCEPTED"), "{raw}");
    assert!(raw.contains("COMMENT:Avec plaisir"), "{raw}");
    assert!(!raw.contains("dave@example.org"), "{raw}");
}

#[tokio::test]
async fn declining_silently_keeps_the_answer_without_sending() {
    let t = test_app().await;
    let message = invite(&t, UID, FROM_CAROL).await;
    respond_to_invitation(t.state(), message, InvitationResponseDto::Decline, None)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(own_response(&t, message).await, Some(PartStatDto::Declined));
    assert!(
        t.state()
            .mail
            .compose
            .outbox(t.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
    // Gardée, mais absente des vues de l'agenda.
    let entry = t
        .state()
        .calendar
        .store
        .account_object(t.account, UID)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(entry.is_some());

    // La réponse se change.
    respond_to_invitation(t.state(), message, InvitationResponseDto::Tentative, None)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        own_response(&t, message).await,
        Some(PartStatDto::Tentative)
    );
}

#[tokio::test]
async fn refusals_become_codes() {
    let t = test_app().await;
    let code = |r: Result<(), IpcError>| match r {
        Err(e) => (e.code, e.field),
        Ok(()) => panic!("erreur attendue"),
    };
    assert_eq!(
        code(respond_to_invitation(t.state(), 0, InvitationResponseDto::Accept, None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    // Message sans invitation.
    let plain = u32::try_from(t.messages[0].get()).unwrap_or_else(|_| panic!("id"));
    assert_eq!(
        code(respond_to_invitation(t.state(), plain, InvitationResponseDto::Accept, None).await),
        (ErrorCodeDto::InvitationActionUnavailable, None)
    );
    // L'utilisateur organise la réunion : il ne se répond pas.
    let own = invite(&t, "revue@norelly.test", SAMPLE_INVITATION).await;
    assert_eq!(
        code(respond_to_invitation(t.state(), own, InvitationResponseDto::Accept, None).await),
        (ErrorCodeDto::InvitationActionUnavailable, None)
    );
}

#[tokio::test]
async fn an_invalid_comment_is_refused_before_anything_changes() {
    let t = test_app().await;
    let message = invite(&t, UID, FROM_CAROL).await;
    let refused = respond_to_invitation(
        t.state(),
        message,
        InvitationResponseDto::Accept,
        Some(reply("a\u{202E}b")),
    )
    .await;
    assert_eq!(
        refused.map_err(|e| (e.code, e.field)),
        Err((
            ErrorCodeDto::InvalidInput,
            Some(FieldDto::InvitationComment)
        ))
    );
    assert_eq!(
        own_response(&t, message).await,
        Some(PartStatDto::NeedsAction)
    );
}
