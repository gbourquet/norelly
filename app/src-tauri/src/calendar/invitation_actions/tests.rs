use norelly_domain::calendar::itip::{Method, RawInvitation};
use norelly_domain::mailbox::Uid;
use norelly_domain::ports::{InvitationStore, MessageLocator};

use super::*;
use crate::calendar::events::get_calendar_event;
use crate::calendar::invitations::message_invitation;
use crate::calendar::{ensure_primary_calendars, list_calendars};
use crate::ipc::{
    CalendarOwnerDto, InvitationChangeDto, InvitationProposalDto, InvitationStandingDto,
    PrimaryCalendarNamesDto,
};
use crate::test_app::{TestApp, test_app};

const UID: &str = "reunion@example.com";

/// Invitation de `e1@example.com` (l'expéditeur du message 1) à
/// `alice@example.com` (le compte), de méthode `method`, version
/// `sequence`.
fn invitation(method: &str, sequence: u32) -> String {
    format!(
        "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Example//Agenda//EN\r\n\
METHOD:{method}\r\n\
BEGIN:VEVENT\r\n\
UID:{UID}\r\n\
SEQUENCE:{sequence}\r\n\
DTSTAMP:20261201T120000Z\r\n\
DTSTART;TZID=Europe/Paris:20261210T100000\r\n\
DTEND;TZID=Europe/Paris:20261210T110000\r\n\
SUMMARY:Réunion\r\n\
ORGANIZER:mailto:e1@example.com\r\n\
ATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:alice@example.com\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n"
    )
}

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

/// Agenda principal du compte, créé.
async fn account_calendar(t: &TestApp) -> u32 {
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
        .find(|c| c.owner != CalendarOwnerDto::ThisComputer)
        .map(|c| c.id)
        .unwrap_or_else(|| panic!("agenda du compte"))
}

/// Lie au message `n` de la boîte de réception l'invitation `text` ;
/// l'identifiant local du message.
async fn carrying(t: &TestApp, n: u32, method: Method, text: &str) -> u32 {
    let store = &t.state().mail.store;
    let found = store
        .find_message(t.account, &format!("m{n}@example.com"))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("m{n}"));
    let raw =
        RawInvitation::new(method, UID, text.as_bytes().to_vec()).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        store
            .record_invitation(
                found.mailbox,
                Uid::new(n).unwrap_or_else(|| panic!("uid")),
                &raw
            )
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    );
    id32(found.id.get()).unwrap_or_else(|e| panic!("{e:?}"))
}

#[tokio::test]
async fn invitation_added_then_cancelled_and_removed() {
    let t = test_app().await;
    let calendar = account_calendar(&t).await;
    let message = carrying(&t, 1, Method::Request, &invitation("REQUEST", 0)).await;

    let added = add_invitation_to_calendar(t.state(), message)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(added, calendar);
    let event = get_calendar_event(t.state(), calendar, UID.into(), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(event.title, "Réunion");
    // Déjà dans l'agenda : plus proposé.
    assert_eq!(
        code(add_invitation_to_calendar(t.state(), message).await),
        (ErrorCodeDto::InvitationActionUnavailable, None)
    );
    // Une requête ne se retire pas.
    assert_eq!(
        code(remove_cancelled_event(t.state(), message).await),
        (ErrorCodeDto::InvitationActionUnavailable, None)
    );

    // L'organisateur annule : le retrait est proposé et fait.
    let cancel = carrying(&t, 1, Method::Cancel, &invitation("CANCEL", 1)).await;
    remove_cancelled_event(t.state(), cancel)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(get_calendar_event(t.state(), calendar, UID.into(), "Europe/Paris".into()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Event))
    );
}

async fn review_of(t: &TestApp, message: u32) -> crate::ipc::InvitationReviewDto {
    message_invitation(t.state(), message, "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"))
        .review
}

#[tokio::test]
async fn the_card_shows_the_proposal_and_what_changed() {
    let t = test_app().await;
    account_calendar(&t).await;
    let message = carrying(&t, 1, Method::Request, &invitation("REQUEST", 0)).await;
    let review = review_of(&t, message).await;
    assert_eq!(review.standing, InvitationStandingDto::Absent);
    assert_eq!(review.proposal, InvitationProposalDto::AddToCalendar);
    add_invitation_to_calendar(t.state(), message)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let review = review_of(&t, message).await;
    assert_eq!(review.standing, InvitationStandingDto::Current);
    assert_eq!(review.proposal, InvitationProposalDto::Nothing);

    // Une mise à jour pas encore appliquée : l'horaire d'avant, dans le
    // fuseau de l'utilisateur.
    let moved = invitation("REQUEST", 1)
        .replace("T100000", "T140000")
        .replace("T110000", "T150000");
    let update = carrying(&t, 1, Method::Request, &moved).await;
    let card = message_invitation(t.state(), update, "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("carte"));
    // Y répondre s'appliquerait à la version de l'agenda : réponses
    // retenues, l'interface l'explique.
    assert!(!card.respondable);
    assert!(card.responses_withheld);
    let review = card.review;
    assert_eq!(review.standing, InvitationStandingDto::NotApplied);
    assert!(review.is_update);
    assert_eq!(
        review.changes,
        [InvitationChangeDto::Time {
            previous_start: Some("2026-12-10T10:00:00".into()),
            previous_end: Some("2026-12-10T11:00:00".into()),
            all_day: false,
        }]
    );
}

#[tokio::test]
async fn cancellation_from_another_sender_is_not_removed() {
    let t = test_app().await;
    let calendar = account_calendar(&t).await;
    let message = carrying(&t, 1, Method::Request, &invitation("REQUEST", 0)).await;
    add_invitation_to_calendar(t.state(), message)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    // Le message 2 vient de e2@example.com, pas de l'organisateur.
    let forged = carrying(&t, 2, Method::Cancel, &invitation("CANCEL", 1)).await;
    assert_eq!(
        code(remove_cancelled_event(t.state(), forged).await),
        (ErrorCodeDto::InvitationActionUnavailable, None)
    );
    assert!(
        get_calendar_event(t.state(), calendar, UID.into(), "Europe/Paris".into())
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn unknown_or_invalid_message_is_refused() {
    let t = test_app().await;
    account_calendar(&t).await;
    assert_eq!(
        code(add_invitation_to_calendar(t.state(), 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    // Message sans invitation.
    let plain = id32(t.messages[0].get()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(remove_cancelled_event(t.state(), plain).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Message))
    );
}
