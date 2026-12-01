use norelly_domain::calendar::itip::RawInvitation;
use norelly_domain::mailbox::{MailboxName, MailboxRole, RemoteMailbox, Uid};
use norelly_domain::ports::{AccountRepository, InvitationStore, MailStore};
use norelly_test_support::calendar_contracts::SAMPLE_INVITATION;

use super::*;
use crate::calendar::ensure_primary_calendars;
use crate::ipc::{ErrorCodeDto, PrimaryCalendarNamesDto};
use crate::test_app::{TestApp, test_app};

/// Lie l'invitation d'exemple au message d'UID 1 de la boîte de réception
/// et l'applique à l'agenda.
async fn invite(t: &TestApp) {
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
    let raw = RawInvitation::new(
        Method::Request,
        "revue@norelly.test",
        SAMPLE_INVITATION.as_bytes().to_vec(),
    )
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
