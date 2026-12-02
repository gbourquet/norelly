//! Réponses des participants reçues par l'organisateur.

use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::itip::{Method, PartStat};
use norelly_domain::labels::LabelColor;
use norelly_domain::mailbox::{Correspondent, MailboxId, MailboxRole, Uid};
use norelly_domain::ports::{MailStore, StoredMessage, SyncBatch};
use norelly_test_support::calendar_contracts::{
    FakeCalendarCodec, FakeTimeZones, sample_invitation,
};
use norelly_test_support::calendar_store_contracts::InMemoryCalendarStore;
use norelly_test_support::mail_contracts::{InMemoryMailStore, mailbox, sample_message, state};

use super::*;

const UID: &str = "revue@norelly.test";
const REPLY: &[u8] = b"BEGIN:VCALENDAR\r\nMETHOD:REPLY\r\nEND:VCALENDAR\r\n";

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn uid(n: u32) -> Uid {
    Uid::new(n).unwrap_or_else(|| panic!("uid"))
}

fn account() -> AccountId {
    AccountId::new(1).unwrap_or_else(|e| panic!("{e}"))
}

/// La réunion d'Alice telle que son agenda la garde (Bob sans réponse).
fn organized() -> CalendarObject {
    sample_invitation()
        .objects
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("objet"))
}

/// Réponse `partstat` de Bob, lue par le traducteur.
fn reply(partstat: PartStat) -> DecodedCalendar {
    let mut decoded = sample_invitation();
    decoded.method = Some(Method::Reply);
    let object = organized();
    let mut input = object
        .master()
        .unwrap_or_else(|| panic!("série"))
        .input()
        .clone();
    input
        .attendees
        .retain(|a| a.address == address("bob@example.org"));
    input.attendees[0].partstat = partstat;
    decoded.objects = vec![
        CalendarObject::single(Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}")))
            .unwrap_or_else(|e| panic!("{e}")),
    ];
    decoded
}

fn message_from(n: u32, from: &str) -> StoredMessage {
    let mut message = sample_message(n, 1_000 + i64::from(n), false);
    message.meta.headers.from = vec![Correspondent::new("", from)];
    message
}

struct Organizer {
    mail: InMemoryMailStore,
    inbox: MailboxId,
    calendars: InMemoryCalendarStore,
    calendar: CalendarId,
}

impl Organizer {
    async fn new() -> Self {
        Self::in_calendar_of(CalendarOwner::Account(account())).await
    }

    /// La réunion rangée dans un agenda de `owner`.
    async fn in_calendar_of(owner: CalendarOwner) -> Self {
        let mail = InMemoryMailStore::default();
        let inbox = mail
            .replace_mailboxes(account(), &[mailbox("INBOX", MailboxRole::Inbox, true)])
            .await
            .unwrap_or_else(|e| panic!("{e}"))[0]
            .id;
        mail.apply_sync(
            inbox,
            &SyncBatch {
                reset: false,
                removed: vec![],
                flag_changes: vec![],
                new: vec![
                    message_from(1, "bob@example.org"),
                    message_from(2, "mallory@example.net"),
                ],
                state: state(1, 1, 3),
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        let calendars = InMemoryCalendarStore::default();
        let calendar = calendars
            .create_calendar(
                &Calendar {
                    name: CalendarName::new("Travail").unwrap_or_else(|e| panic!("{e}")),
                    color: LabelColor::new(0x33, 0x66, 0xcc),
                    visible: true,
                    owner,
                },
                false,
            )
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .id;
        calendars
            .create_object(calendar, &organized())
            .await
            .unwrap_or_else(|e| panic!("{e}"));
        Self {
            mail,
            inbox,
            calendars,
            calendar,
        }
    }

    async fn receive(&self, n: u32, partstat: PartStat) -> usize {
        let raw = RawInvitation::new(Method::Reply, UID, REPLY.to_vec())
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            self.mail
                .record_invitation(self.inbox, uid(n), &raw)
                .await
                .unwrap_or_else(|e| panic!("{e}"))
        );
        ApplyReceivedInvitations {
            invitations: &self.mail,
            calendars: &self.calendars,
            codec: Arc::new(FakeCalendarCodec::new(REPLY.to_vec(), reply(partstat))),
        }
        .execute(account(), &[address("alice@example.com")])
        .await
        .unwrap_or_else(|e| panic!("{e}"))
    }

    async fn bob(&self) -> PartStat {
        let object = self
            .calendars
            .object(self.calendar, UID)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("réunion absente"));
        object
            .master()
            .unwrap_or_else(|| panic!("série"))
            .input()
            .attendees
            .iter()
            .find(|a| a.address == address("bob@example.org"))
            .map(|a| a.partstat)
            .unwrap_or_else(|| panic!("Bob absent"))
    }
}

#[tokio::test]
async fn la_reponse_d_un_participant_met_a_jour_la_reunion() {
    let world = Organizer::new().await;
    assert_eq!(world.bob().await, PartStat::NeedsAction);
    assert_eq!(world.receive(1, PartStat::Accepted).await, 1);
    assert_eq!(world.bob().await, PartStat::Accepted);
    // Appliquée une seule fois.
    assert!(
        world
            .mail
            .unapplied_invitations(account(), 10)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}

#[tokio::test]
async fn la_reponse_met_a_jour_une_reunion_rangee_sur_cet_ordinateur() {
    // Réunion d'un agenda « Sur cet ordinateur », organisée par le compte
    // (invitations envoyées depuis lui) : agenda proposé par défaut.
    let world = Organizer::in_calendar_of(CalendarOwner::ThisComputer).await;
    assert_eq!(world.receive(1, PartStat::Accepted).await, 1);
    assert_eq!(world.bob().await, PartStat::Accepted);
}

#[tokio::test]
async fn une_reponse_d_un_autre_expediteur_est_ecartee() {
    let world = Organizer::new().await;
    assert_eq!(world.receive(2, PartStat::Declined).await, 0);
    assert_eq!(world.bob().await, PartStat::NeedsAction);
}
