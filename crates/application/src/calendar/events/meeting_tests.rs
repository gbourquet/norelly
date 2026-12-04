//! Réunions : invitations envoyées à l'enregistrement.

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::edit::DraftTimes;
use norelly_domain::calendar::imip::{DraftParticipants, ItipMailError};
use norelly_domain::calendar::time::{Date, DateTime, Time, TimeZoneId};
use norelly_domain::compose::draft::Recipient;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::OutboxStore;
use norelly_test_support::calendar_contracts::{FakeCalendarCodec, FakeTimeZones};
use norelly_test_support::calendar_scheduling_contracts::server_scheduled_calendar;
use norelly_test_support::calendar_store_contracts::InMemoryCalendarStore;
use norelly_test_support::compose_contracts::InMemoryComposeStore;
use norelly_test_support::imip_contracts::FakeItipComposer;

use super::*;
use crate::calendar::imip::{ItipSendFailure, MeetingInvitations, SendItip};

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn account() -> AccountId {
    AccountId::new(1).unwrap_or_else(|e| panic!("{e}"))
}

fn alice() -> Recipient {
    Recipient::new("Alice", address("alice@example.com"))
}

fn draft(title: &str) -> EventDraft {
    let zone = TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"));
    let day = Date::new(2026, 12, 7).unwrap_or_else(|e| panic!("{e}"));
    let at = |h| DateTime::new(day, Time::new(h, 0, 0).unwrap_or_else(|e| panic!("{e}")));
    EventDraft::new(
        title,
        DraftTimes::Timed {
            start: at(10),
            start_zone: zone.clone(),
            end: at(11),
            end_zone: zone,
        },
    )
}

fn meeting(guests: &[&str]) -> EventDraft {
    let mut draft = draft("Revue");
    draft.participants = Some(DraftParticipants {
        organizer: alice(),
        attendees: guests
            .iter()
            .map(|g| Recipient::new("", address(g)))
            .collect(),
    });
    draft
}

struct World {
    store: InMemoryCalendarStore,
    codec: FakeCalendarCodec,
    outbox: InMemoryComposeStore,
    calendar: CalendarId,
}

async fn world() -> World {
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
    World {
        store,
        codec: FakeCalendarCodec::new(
            Vec::new(),
            DecodedCalendar {
                tasks: Default::default(),
                method: None,
                objects: Vec::new(),
                skipped: 0,
            },
        ),
        outbox: InMemoryComposeStore::default(),
        calendar,
    }
}

type Invitations<'a> =
    MeetingInvitations<'a, FakeCalendarCodec, FakeItipComposer, InMemoryComposeStore>;

impl World {
    fn invitations(&self, from: Recipient) -> Invitations<'_> {
        MeetingInvitations {
            sender: SendItip {
                codec: &self.codec,
                composer: &FakeItipComposer,
                outbox: &self.outbox,
            },
            account: account(),
            from,
            subject: "Invitation : Revue",
            text: "Revue",
            now: 1_796_117_400,
        }
    }

    fn create(&self) -> CreateEvent<'_, InMemoryCalendarStore, FakeTimeZones> {
        CreateEvent {
            store: &self.store,
            zones: &FakeTimeZones,
        }
    }

    async fn queued(&self) -> Vec<Vec<String>> {
        self.outbox
            .outbox(account())
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .into_iter()
            .map(|i| i.message.recipients)
            .collect()
    }

    async fn stored(&self, uid: &str) -> Option<CalendarObject> {
        self.store
            .object(self.calendar, uid)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }
}

#[tokio::test]
async fn reunion_creee_et_invitations_en_file() {
    let w = world().await;
    let (object, queued) = w
        .create()
        .execute_inviting(
            w.calendar,
            "r@norelly",
            meeting(&["bob@example.org", "carol@example.net"]),
            &w.invitations(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(queued.is_some());
    assert_eq!(w.stored("r@norelly").await, Some(object));
    assert_eq!(
        w.queued().await,
        [vec![
            "bob@example.org".to_owned(),
            "carol@example.net".to_owned()
        ]]
    );
}

#[tokio::test]
async fn sans_participant_aucune_invitation() {
    let w = world().await;
    let (_, queued) = w
        .create()
        .execute_inviting(
            w.calendar,
            "r@norelly",
            draft("Seul"),
            &w.invitations(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(queued, None);
    assert!(w.stored("r@norelly").await.is_some());
    assert!(w.queued().await.is_empty());
}

#[tokio::test]
async fn invitation_refusee_rien_n_est_enregistre() {
    let w = world().await;
    let eve = Recipient::new("Eve", address("eve@example.com"));
    assert_eq!(
        w.create()
            .execute_inviting(
                w.calendar,
                "r@norelly",
                meeting(&["bob@example.org"]),
                &w.invitations(eve),
            )
            .await,
        Err(EventFailure::Invitation(ItipSendFailure::Mail(
            ItipMailError::NotOrganizer
        )))
    );
    assert_eq!(w.stored("r@norelly").await, None);
    assert!(w.queued().await.is_empty());
}

#[tokio::test]
async fn modification_invite_les_participants_ajoutes() {
    let w = world().await;
    w.create()
        .execute_inviting(
            w.calendar,
            "r@norelly",
            meeting(&["bob@example.org"]),
            &w.invitations(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let (edited, _) = UpdateEvent {
        store: &w.store,
        zones: &FakeTimeZones,
    }
    .execute_inviting(
        (w.calendar, "r@norelly"),
        w.calendar,
        meeting(&["bob@example.org", "dave@example.org"]),
        &w.invitations(alice()),
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(edited.master().map(|m| m.input().attendees.len()), Some(2));
    assert_eq!(w.stored("r@norelly").await, Some(edited));
    assert_eq!(
        w.queued().await,
        [
            vec!["bob@example.org".to_owned()],
            vec!["dave@example.org".to_owned()]
        ]
    );
}

#[tokio::test]
async fn agenda_dont_le_serveur_envoie_les_invitations_aucun_mail() {
    let w = world().await;
    let online = server_scheduled_calendar(&w.store, account(), "alice@example.com").await;
    let (object, queued) = w
        .create()
        .execute_inviting(
            online,
            "r@norelly",
            meeting(&["bob@example.org"]),
            &w.invitations(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(queued, None);
    let (edited, queued) = UpdateEvent {
        store: &w.store,
        zones: &FakeTimeZones,
    }
    .execute_inviting(
        (online, "r@norelly"),
        online,
        meeting(&["bob@example.org", "dave@example.org"]),
        &w.invitations(alice()),
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(queued, None);
    assert_ne!(edited, object);
    assert_eq!(
        w.store
            .object(online, "r@norelly")
            .await
            .unwrap_or_else(|e| panic!("{e}")),
        Some(edited)
    );
    // Le serveur envoie les invitations à l'enregistrement : aucun mail.
    assert!(w.queued().await.is_empty());
}
