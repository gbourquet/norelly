use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::imip::{itip_recipients, shared_object};
use norelly_domain::calendar::itip::Attendee;
use norelly_domain::compose::outbox::OutboxState;
use norelly_test_support::calendar_contracts::{FakeCalendarCodec, FakeTimeZones};
use norelly_test_support::compose_contracts::InMemoryComposeStore;
use norelly_test_support::imip_contracts::{FakeItipComposer, sample_meeting};

use super::*;

const NOW: i64 = 1_796_117_400;

fn account() -> AccountId {
    AccountId::new(3).unwrap_or_else(|e| panic!("{e}"))
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn alice() -> Recipient {
    Recipient::new("Alice Martin", address("alice@example.com"))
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

fn request() -> ItipMail {
    let object = sample_meeting();
    let to = itip_recipients(Method::Request, &object, alice().address());
    ItipMail::new(
        Method::Request,
        &object,
        alice(),
        to,
        "Invitation : Revue",
        "Revue",
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

/// Partie iCalendar du message écrit par le faux constructeur : le texte
/// du faux traducteur, entre l'en-tête de la partie et sa fin.
fn calendar_of(raw: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(raw);
    let start = text
        .find("8bit\r\n\r\nagenda factice")
        .map(|i| i + "8bit\r\n\r\n".len())
        .unwrap_or_else(|| panic!("partie iCalendar absente : {text}"));
    let end = start
        + text[start..]
            .find("\r\n")
            .unwrap_or_else(|| panic!("fin de partie"));
    text[start..end].as_bytes().to_vec()
}

#[tokio::test]
async fn message_itip_en_file_d_envoi() {
    let (codec, outbox) = (codec(), InMemoryComposeStore::default());
    let send = SendItip {
        codec: &codec,
        composer: &FakeItipComposer,
        outbox: &outbox,
    };
    let mail = request();
    let id = send
        .execute(account(), &mail, NOW)
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    let items = outbox
        .outbox(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.id, id);
    assert_eq!(item.subject, "Invitation : Revue");
    assert_eq!(item.message.from, "alice@example.com");
    assert_eq!(
        item.message.recipients,
        ["bob@example.org", "carol@example.net"]
    );
    assert_eq!(item.sent_copy, item.message.raw);
    assert!(matches!(item.entry.state, OutboxState::Queued { .. }));

    // L'iCalendar écrit par le traducteur : méthode du message, objet
    // partagé, horodaté de l'envoi.
    let written = codec
        .decode(&calendar_of(&item.message.raw))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(written.method, Some(Method::Request));
    assert_eq!(written.objects, vec![shared_object(mail.object())]);
    assert_eq!(
        codec.stamps(),
        vec![Instant::saturating_from_unix_seconds(NOW)]
    );
}

#[tokio::test]
async fn construction_sans_effet() {
    let (codec, outbox) = (codec(), InMemoryComposeStore::default());
    let send = SendItip {
        codec: &codec,
        composer: &FakeItipComposer,
        outbox: &outbox,
    };
    let built = send
        .build(&request(), NOW)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(built.outgoing.from, "alice@example.com");
    assert!(
        outbox
            .outbox(account())
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}

fn invitations<'a>(
    codec: &'a FakeCalendarCodec,
    outbox: &'a InMemoryComposeStore,
) -> MeetingInvitations<'a, FakeCalendarCodec, FakeItipComposer, InMemoryComposeStore> {
    MeetingInvitations {
        sender: SendItip {
            codec,
            composer: &FakeItipComposer,
            outbox,
        },
        account: account(),
        from: alice(),
        subject: "Invitation : Revue",
        text: "Revue",
        now: NOW,
    }
}

#[tokio::test]
async fn nouvelle_reunion_invite_tous_les_participants() {
    let (codec, outbox) = (codec(), InMemoryComposeStore::default());
    let invite = invitations(&codec, &outbox);
    let prepared = invite
        .prepare(None, &sample_meeting())
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("invitation attendue"));
    assert_eq!(prepared.mail.method(), Method::Request);
    assert_eq!(
        prepared.built.outgoing.recipients,
        ["bob@example.org", "carol@example.net"]
    );
    // Rien en file avant `queue`.
    assert!(
        outbox
            .outbox(account())
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
    invite
        .queue(&prepared)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        outbox
            .outbox(account())
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .len(),
        1
    );
}

#[tokio::test]
async fn seuls_les_participants_ajoutes_sont_invites() {
    let (codec, outbox) = (codec(), InMemoryComposeStore::default());
    let invite = invitations(&codec, &outbox);
    let before = sample_meeting();
    assert_eq!(invite.prepare(Some(&before), &before), Ok(None));

    let master = before.master().unwrap_or_else(|| panic!("série"));
    let mut input = master.input().clone();
    let mut dave = Attendee::new(address("dave@example.org"));
    dave.rsvp = true;
    input.attendees.push(dave);
    let after = CalendarObject::single(
        norelly_domain::calendar::event::Event::new(input, &FakeTimeZones)
            .unwrap_or_else(|e| panic!("{e}")),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let prepared = invite
        .prepare(Some(&before), &after)
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("invitation attendue"));
    assert_eq!(prepared.built.outgoing.recipients, ["dave@example.org"]);
}

#[tokio::test]
async fn invitation_d_un_autre_compte_refusee() {
    let (codec, outbox) = (codec(), InMemoryComposeStore::default());
    let mut invite = invitations(&codec, &outbox);
    invite.from = Recipient::new("Eve", address("eve@example.com"));
    assert_eq!(
        invite.prepare(None, &sample_meeting()),
        Err(ItipSendFailure::Mail(ItipMailError::NotOrganizer))
    );
}
