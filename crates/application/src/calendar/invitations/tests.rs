use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName};
use norelly_domain::calendar::event::{EventEnd, EventInput};
use norelly_domain::calendar::itip::{Method, PartStat};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::labels::LabelColor;
use norelly_domain::mailbox::{Correspondent, MailboxId, MailboxRole, Uid};
use norelly_domain::ports::{AccountRepository, MailStore, StoredMessage, SyncBatch};
use norelly_test_support::calendar_contracts::{
    FakeCalendarCodec, FakeRecurrenceExpander, FakeTimeZones, SAMPLE_INVITATION, sample_invitation,
};
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris, single_event};
use norelly_test_support::contracts::{InMemoryAccountRepository, sample_account};
use norelly_test_support::mail_contracts::{InMemoryMailStore, mailbox, sample_message, state};

use super::*;

const UID: &str = "revue@norelly.test";

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn uid(n: u32) -> Uid {
    Uid::new(n).unwrap_or_else(|| panic!("uid"))
}

fn utc(h: u8, mi: u8) -> Instant {
    Instant::from_utc(DateTime::new(
        Date::new(2025, 6, 2).unwrap_or_else(|e| panic!("{e}")),
        Time::new(h, mi, 0).unwrap_or_else(|e| panic!("{e}")),
    ))
}

fn paris_zone() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"))
}

fn codec() -> Arc<dyn CalendarCodec> {
    Arc::new(FakeCalendarCodec::new(
        SAMPLE_INVITATION.as_bytes().to_vec(),
        sample_invitation(),
    ))
}

fn raw_request() -> RawInvitation {
    RawInvitation::new(Method::Request, UID, SAMPLE_INVITATION.as_bytes().to_vec())
        .unwrap_or_else(|e| panic!("{e}"))
}

/// Message `n` de la boîte de réception, envoyé par `from`.
fn message_from(n: u32, from: &str) -> StoredMessage {
    let mut message = sample_message(n, 1_000 + i64::from(n), false);
    message.meta.headers.from = vec![Correspondent::new("", from)];
    message
}

struct World {
    accounts: InMemoryAccountRepository,
    account: AccountId,
    mail: InMemoryMailStore,
    inbox: MailboxId,
    calendars: InMemoryCalendarStore,
}

impl World {
    async fn new() -> Self {
        let accounts = InMemoryAccountRepository::default();
        let account = accounts
            .insert(&sample_account("bob@example.org", false))
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .id();
        let mail = InMemoryMailStore::default();
        let inbox = mail
            .replace_mailboxes(account, &[mailbox("INBOX", MailboxRole::Inbox, true)])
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
                    message_from(1, "alice@example.com"),
                    message_from(2, "mallory@example.net"),
                    message_from(3, "alice@example.com"),
                ],
                state: state(1, 1, 4),
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        Self {
            accounts,
            account,
            mail,
            inbox,
            calendars: InMemoryCalendarStore::default(),
        }
    }

    async fn calendar(&self, primary: bool) -> CalendarId {
        self.calendars
            .create_calendar(
                &Calendar {
                    name: CalendarName::new(if primary { "Agenda" } else { "Travail" })
                        .unwrap_or_else(|e| panic!("{e}")),
                    color: LabelColor::new(0x33, 0x66, 0xcc),
                    visible: true,
                    owner: CalendarOwner::Account(self.account),
                },
                primary,
            )
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .id
    }

    async fn invite(&self, n: u32) {
        assert!(
            self.mail
                .record_invitation(self.inbox, uid(n), &raw_request())
                .await
                .unwrap_or_else(|e| panic!("{e}"))
        );
    }

    async fn apply(&self) -> usize {
        ApplyReceivedInvitations {
            invitations: &self.mail,
            calendars: &self.calendars,
            codec: codec(),
        }
        .execute(self.account, &[address("bob@example.org")])
        .await
        .unwrap_or_else(|e| panic!("{e}"))
    }

    async fn message_id(&self, n: u32) -> MessageId {
        self.mail
            .unapplied_invitations(self.account, 10)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .into_iter()
            .find(|i| i.message_id.as_deref() == Some(&format!("m{n}@example.com")))
            .map(|i| i.message)
            .unwrap_or_else(|| panic!("message {n}"))
    }

    async fn card(&self, message: MessageId) -> Option<InvitationCard> {
        ReadMessageInvitation {
            invitations: &self.mail,
            accounts: &self.accounts,
            query: &self.calendars,
            expander: &FakeRecurrenceExpander::default(),
            codec: codec(),
        }
        .execute(message, &paris_zone())
        .await
        .unwrap_or_else(|e| panic!("{e}"))
    }
}

#[tokio::test]
async fn invitation_recue_ajoutee_en_attente_a_l_agenda_principal() {
    let world = World::new().await;
    let primary = world.calendar(true).await;
    world.invite(1).await;
    assert_eq!(world.apply().await, 1);

    let entry = world
        .calendars
        .account_object(world.account, UID)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("invitation absente de l'agenda"));
    assert_eq!(entry.calendar, primary);
    let event = entry.object.master().unwrap_or_else(|| panic!("série"));
    assert!(event.is_pending_invitation());
    assert_eq!(
        event.input().mail_link.as_ref().map(MailLink::message_id),
        Some("m1@example.com")
    );
    // Appliquée une seule fois.
    assert_eq!(world.apply().await, 0);
    assert!(
        world
            .mail
            .unapplied_invitations(world.account, 10)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}

#[tokio::test]
async fn sans_agenda_principal_l_invitation_attend() {
    let world = World::new().await;
    world.invite(1).await;
    assert_eq!(world.apply().await, 0);
    assert_eq!(
        world
            .mail
            .unapplied_invitations(world.account, 10)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .len(),
        1
    );
    world.calendar(true).await;
    assert_eq!(world.apply().await, 1);
}

#[tokio::test]
async fn invitation_deja_dans_un_agenda_du_compte_pas_dupliquee() {
    let world = World::new().await;
    world.calendar(true).await;
    world.invite(1).await;
    world.invite(3).await;
    // Deux messages de la même invitation : un seul événement.
    assert_eq!(world.apply().await, 1);
}

#[tokio::test]
async fn carte_de_l_invitation_d_un_message() {
    let world = World::new().await;
    let primary = world.calendar(true).await;
    // Un autre événement de 10 h 30 à 11 h 30, heure de Paris : conflit.
    let other = world.calendar(false).await;
    let mut busy = EventInput::new(
        "autre@norelly.test",
        paris(
            Date::new(2025, 6, 2).unwrap_or_else(|e| panic!("{e}")),
            10,
            30,
        ),
    );
    busy.end = Some(EventEnd::At(paris(
        Date::new(2025, 6, 2).unwrap_or_else(|e| panic!("{e}")),
        11,
        30,
    )));
    busy.title = "Dentiste".to_owned();
    let busy =
        CalendarObject::single(Event::new(busy, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}")))
            .unwrap_or_else(|e| panic!("{e}"));
    world
        .calendars
        .create_object(other, &busy)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // Un événement plus tard le même jour : pas de conflit.
    world
        .calendars
        .create_object(
            other,
            &single_event(
                "tard@norelly.test",
                paris(
                    Date::new(2025, 6, 2).unwrap_or_else(|e| panic!("{e}")),
                    18,
                    0,
                ),
            ),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    world.invite(1).await;
    world.invite(2).await;
    let first = world.message_id(1).await;
    let second = world.message_id(2).await;
    world.apply().await;

    let card = world.card(first).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.account, world.account);
    assert_eq!(card.message.method(), Method::Request);
    assert_eq!(card.organizer, OrganizerCheck::Unverified);
    let own = card.own.unwrap_or_else(|| panic!("utilisateur invité"));
    assert_eq!(own.address, address("bob@example.org"));
    assert_eq!(own.partstat, PartStat::NeedsAction);
    assert_eq!(card.in_calendar.map(|e| e.calendar), Some(primary));
    // 10 h à 11 h, heure d'été de Paris.
    assert_eq!(
        card.slot,
        Some(Slot {
            start: utc(8, 0),
            end: utc(9, 0)
        })
    );
    assert_eq!(
        card.conflicts
            .iter()
            .map(|c| (c.title.as_str(), c.entry.calendar))
            .collect::<Vec<_>>(),
        [("Dentiste", other)],
        "l'invitation elle-même n'est pas un conflit"
    );

    // Expéditeur qui n'est pas l'organisateur.
    let doubtful = world.card(second).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(doubtful.organizer, OrganizerCheck::Mismatch);
}

#[tokio::test]
async fn message_sans_invitation_sans_carte() {
    let world = World::new().await;
    let unknown = MessageId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(world.card(unknown).await, None);
}

/// Invitation façon Google : texte et `text/calendar` en alternatives.
fn invitation_mail(ics: &str) -> FetchedBody {
    FetchedBody::Full(
        format!(
            "From: Alice <alice@example.com>\r\n\
Subject: Invitation\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/alternative; boundary=\"alt\"\r\n\
\r\n\
--alt\r\n\
Content-Type: text/plain; charset=UTF-8\r\n\
\r\n\
Vous êtes invité.\r\n\
--alt\r\n\
Content-Type: text/calendar; charset=UTF-8; method=REQUEST\r\n\
\r\n\
{ics}\r\n\
--alt--\r\n"
        )
        .into_bytes(),
    )
}

fn real_reader() -> InvitationReader {
    InvitationReader {
        parts: Arc::new(norelly_render::calendar_part::MimeCalendarExtractor),
        codec: Arc::new(norelly_calendar::ICalendarCodec),
    }
}

#[tokio::test]
async fn lecture_d_une_invitation_dans_un_corps() {
    let found = read_invitation(
        &real_reader(),
        &invitation_mail(SAMPLE_INVITATION),
        None,
        INVITATION_READ_TIMEOUT,
    )
    .await
    .unwrap_or_else(|| panic!("invitation non lue"));
    assert_eq!((found.method(), found.uid()), (Method::Request, UID));
}

#[tokio::test]
async fn fichier_ics_sans_methode_n_est_pas_une_invitation() {
    let plain = SAMPLE_INVITATION.replace("METHOD:REQUEST\r\n", "");
    assert_eq!(
        read_invitation(
            &real_reader(),
            &invitation_mail(&plain),
            None,
            INVITATION_READ_TIMEOUT
        )
        .await,
        None
    );
}
