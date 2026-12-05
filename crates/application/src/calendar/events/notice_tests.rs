//! Réunions modifiées ou supprimées : participants prévenus.

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::edit::DraftTimes;
use norelly_domain::calendar::imip::{DraftParticipants, ItipMailError};
use norelly_domain::calendar::itip::{Attendee, Organizer, PartStat};
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::{Date, DateTime, Time, TimeZoneId};
use norelly_domain::compose::draft::Recipient;
use norelly_domain::labels::LabelColor;
use norelly_test_support::calendar_contracts::{
    FakeCalendarCodec, FakeRecurrenceExpander, FakeTimeZones,
};
use norelly_test_support::calendar_scheduling_contracts::server_scheduled_calendar;
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris, series};
use norelly_test_support::compose_contracts::InMemoryComposeStore;
use norelly_test_support::imip_contracts::FakeItipComposer;

use super::*;
use crate::calendar::imip::SendItip;
use crate::calendar::notices::NoticeTexts;

const UID: &str = "hebdo";
const UPDATE: &str = "Mise à jour : Revue";
const CANCEL: &str = "Annulé : Revue";

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn account() -> AccountId {
    AccountId::new(1).unwrap_or_else(|e| panic!("{e}"))
}

fn alice() -> Recipient {
    Recipient::new("Alice", address("alice@example.com"))
}

fn paris_zone() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"))
}

fn day(n: i64) -> Date {
    Date::new(2025, 6, 2)
        .unwrap_or_else(|e| panic!("{e}"))
        .add_days(7 * n)
        .unwrap_or_else(|| panic!("date"))
}

/// Le lundi `n` (0 : le 2 juin 2025) à 10 h, à Paris.
fn monday(n: i64) -> EventTime {
    paris(day(n), 10, 0)
}

/// Brouillon du lundi `n`, de 10 h à 11 h.
fn monday_draft(title: &str, n: i64) -> EventDraft {
    monday_draft_at(title, n, 10)
}

/// Brouillon du lundi `n`, d'une heure à partir de `hour` h.
fn monday_draft_at(title: &str, n: i64, hour: u8) -> EventDraft {
    let at = |h| DateTime::new(day(n), Time::new(h, 0, 0).unwrap_or_else(|e| panic!("{e}")));
    EventDraft::new(
        title,
        DraftTimes::Timed {
            start: at(hour),
            start_zone: paris_zone(),
            end: at(hour + 1),
            end_zone: paris_zone(),
        },
    )
}

/// Réponses des participants de l'événement.
fn partstats(event: Option<&Event>) -> Vec<(PartStat, bool)> {
    event
        .map(|e| {
            e.input()
                .attendees
                .iter()
                .map(|a| (a.partstat, a.rsvp))
                .collect()
        })
        .unwrap_or_default()
}

const ACCEPTED: [(PartStat, bool); 2] = [(PartStat::Accepted, false), (PartStat::Accepted, false)];
const AWAITING: [(PartStat, bool); 2] =
    [(PartStat::NeedsAction, true), (PartStat::NeedsAction, true)];

/// Réunion hebdomadaire d'Alice, quatre fois, avec Bob et Carol.
fn meeting() -> CalendarObject {
    let weekly = series(UID, monday(0), Frequency::Weekly, RecurrenceEnd::Count(4));
    let mut input = weekly
        .master()
        .unwrap_or_else(|| panic!("série"))
        .input()
        .clone();
    input.title = "Revue".to_owned();
    input.organizer = Some(Organizer::new(address("alice@example.com")));
    input.attendees = ["bob@example.org", "carol@example.net"]
        .into_iter()
        .map(|a| {
            let mut attendee = Attendee::new(address(a));
            attendee.partstat = PartStat::Accepted;
            attendee
        })
        .collect();
    CalendarObject::single(Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}")))
        .unwrap_or_else(|e| panic!("{e}"))
}

struct World {
    store: InMemoryCalendarStore,
    codec: FakeCalendarCodec,
    outbox: InMemoryComposeStore,
    expander: FakeRecurrenceExpander,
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
    store
        .create_object(calendar, &meeting())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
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
        expander: FakeRecurrenceExpander::default(),
        calendar,
    }
}

type Notices<'a> = AttendeeNotices<'a, FakeCalendarCodec, FakeItipComposer, InMemoryComposeStore>;

impl World {
    fn notices(&self, from: Recipient) -> Notices<'_> {
        AttendeeNotices {
            sender: SendItip {
                codec: &self.codec,
                composer: &FakeItipComposer,
                outbox: &self.outbox,
            },
            account: account(),
            from,
            update: NoticeTexts {
                subject: UPDATE,
                text: "Revue modifiée",
            },
            cancel: NoticeTexts {
                subject: CANCEL,
                text: "Revue annulée",
            },
            now: 1_796_117_400,
        }
    }

    fn update(&self) -> UpdateEvent<'_, InMemoryCalendarStore, FakeTimeZones> {
        UpdateEvent {
            store: &self.store,
            zones: &FakeTimeZones,
        }
    }

    fn occurrences(
        &self,
    ) -> UpdateOccurrence<'_, InMemoryCalendarStore, FakeTimeZones, FakeRecurrenceExpander> {
        UpdateOccurrence {
            store: &self.store,
            zones: &FakeTimeZones,
            expander: &self.expander,
        }
    }

    fn delete_occurrences(
        &self,
    ) -> DeleteOccurrence<'_, InMemoryCalendarStore, FakeTimeZones, FakeRecurrenceExpander> {
        DeleteOccurrence {
            store: &self.store,
            zones: &FakeTimeZones,
            expander: &self.expander,
        }
    }

    /// Sujet et destinataires des messages en file, dans l'ordre.
    async fn queued(&self) -> Vec<(String, Vec<String>)> {
        self.outbox
            .outbox(account())
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .into_iter()
            .map(|i| (i.subject, i.message.recipients))
            .collect()
    }

    async fn stored(&self, uid: &str) -> Option<CalendarObject> {
        self.store
            .object(self.calendar, uid)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }
}

fn sent(subject: &str, to: &[&str]) -> (String, Vec<String>) {
    (
        subject.to_owned(),
        to.iter().map(|a| (*a).to_owned()).collect(),
    )
}

const BOB_CAROL: [&str; 2] = ["bob@example.org", "carol@example.net"];

#[tokio::test]
async fn modification_envoyee_a_tous_les_participants() {
    let w = world().await;
    let (edited, queued) = w
        .update()
        .execute_notifying(
            (w.calendar, UID),
            w.calendar,
            monday_draft("Revue budget", 0),
            &w.notices(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(queued.len(), 1);
    assert_eq!(edited.master().map(|m| m.input().sequence), Some(1));
    assert_eq!(partstats(edited.master()), ACCEPTED);
    assert_eq!(w.stored(UID).await, Some(edited));
    assert_eq!(w.queued().await, [sent(UPDATE, &BOB_CAROL)]);
}

#[tokio::test]
async fn changement_d_horaire_prevenu_redemande_une_reponse() {
    let w = world().await;
    let (edited, queued) = w
        .update()
        .execute_notifying(
            (w.calendar, UID),
            w.calendar,
            monday_draft_at("Revue", 0, 14),
            &w.notices(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(queued.len(), 1);
    assert_eq!(partstats(edited.master()), AWAITING);
    assert_eq!(w.stored(UID).await, Some(edited));
}

#[tokio::test]
async fn occurrence_deplacee_redemande_une_reponse_pour_elle_seule() {
    let w = world().await;
    let (change, _) = w
        .occurrences()
        .execute_notifying(
            w.calendar,
            UID,
            OccurrenceUpdate {
                key: &monday(1),
                scope: EditScope::This,
                target: w.calendar,
                draft: monday_draft_at("Revue", 1, 14),
                split_uid: "suite",
                user_zone: &paris_zone(),
            },
            &w.notices(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let stored = w.stored(UID).await.unwrap_or_else(|| panic!("série"));
    assert_eq!(stored, change.object);
    assert_eq!(partstats(stored.master()), ACCEPTED);
    assert_eq!(partstats(stored.overrides().first()), AWAITING);
}

#[tokio::test]
async fn participant_retire_recoit_l_annulation() {
    let w = world().await;
    let mut draft = monday_draft("Revue", 0);
    draft.participants = Some(DraftParticipants {
        organizer: alice(),
        attendees: vec![Recipient::new("", address("bob@example.org"))],
    });
    w.update()
        .execute_notifying((w.calendar, UID), w.calendar, draft, &w.notices(alice()))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        w.queued().await,
        [
            sent(UPDATE, &["bob@example.org"]),
            sent(CANCEL, &["carol@example.net"])
        ]
    );
}

#[tokio::test]
async fn message_refuse_rien_n_est_enregistre() {
    let w = world().await;
    let eve = Recipient::new("Eve", address("eve@example.com"));
    assert_eq!(
        w.update()
            .execute_notifying(
                (w.calendar, UID),
                w.calendar,
                monday_draft("Revue budget", 0),
                &w.notices(eve.clone()),
            )
            .await,
        Err(EventFailure::Invitation(ItipSendFailure::Mail(
            ItipMailError::NotOrganizer
        )))
    );
    assert_eq!(w.stored(UID).await, Some(meeting()));
    assert_eq!(
        DeleteEvent { store: &w.store }
            .execute_notifying(w.calendar, UID, &w.notices(eve))
            .await,
        Err(EventFailure::Invitation(ItipSendFailure::Mail(
            ItipMailError::NotOrganizer
        )))
    );
    assert_eq!(w.stored(UID).await, Some(meeting()));
    assert!(w.queued().await.is_empty());
}

#[tokio::test]
async fn suppression_annule_la_reunion() {
    let w = world().await;
    let queued = DeleteEvent { store: &w.store }
        .execute_notifying(w.calendar, UID, &w.notices(alice()))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(queued.len(), 1);
    assert_eq!(w.stored(UID).await, None);
    assert_eq!(w.queued().await, [sent(CANCEL, &BOB_CAROL)]);
}

#[tokio::test]
async fn suppression_d_une_occurrence_l_annule_seule() {
    let w = world().await;
    w.delete_occurrences()
        .execute_notifying(
            (w.calendar, UID),
            &monday(1),
            EditScope::This,
            &w.notices(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let rest = w.stored(UID).await.unwrap_or_else(|| panic!("série"));
    assert_eq!(
        rest.master().map(|m| m.input().exdates.clone()),
        Some(vec![monday(1)])
    );
    assert_eq!(w.queued().await, [sent(CANCEL, &BOB_CAROL)]);
}

#[tokio::test]
async fn suppression_des_suivantes_envoie_la_serie_ecourtee() {
    let w = world().await;
    w.delete_occurrences()
        .execute_notifying(
            (w.calendar, UID),
            &monday(2),
            EditScope::Following,
            &w.notices(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(w.stored(UID).await.is_some());
    assert_eq!(w.queued().await, [sent(UPDATE, &BOB_CAROL)]);
}

#[tokio::test]
async fn decoupage_la_nouvelle_serie_est_envoyee_aussi() {
    let w = world().await;
    let (change, queued) = w
        .occurrences()
        .execute_notifying(
            w.calendar,
            UID,
            OccurrenceUpdate {
                key: &monday(2),
                scope: EditScope::Following,
                target: w.calendar,
                draft: monday_draft("Revue courte", 2),
                split_uid: "suite",
                user_zone: &paris_zone(),
            },
            &w.notices(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(queued.len(), 2);
    let split = change.split.unwrap_or_else(|| panic!("nouvelle série"));
    assert_eq!(partstats(split.master()), ACCEPTED);
    assert_eq!(w.stored("suite").await, Some(split));
    assert_eq!(
        w.queued().await,
        [sent(UPDATE, &BOB_CAROL), sent(UPDATE, &BOB_CAROL)]
    );
}

#[tokio::test]
async fn agenda_dont_le_serveur_envoie_les_invitations_aucun_mail() {
    let w = world().await;
    let online = server_scheduled_calendar(&w.store, account(), "alice@example.com").await;
    w.store
        .create_object(online, &meeting())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let (_, queued) = w
        .update()
        .execute_notifying(
            (online, UID),
            online,
            monday_draft("Revue budget", 0),
            &w.notices(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(queued.is_empty());
    let (_, queued) = w
        .occurrences()
        .execute_notifying(
            online,
            UID,
            OccurrenceUpdate {
                key: &monday(1),
                scope: EditScope::This,
                target: online,
                draft: monday_draft_at("Revue", 1, 14),
                split_uid: "hebdo-suite",
                user_zone: &paris_zone(),
            },
            &w.notices(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(queued.is_empty());
    let queued = w
        .delete_occurrences()
        .execute_notifying(
            (online, UID),
            &monday(2),
            EditScope::This,
            &w.notices(alice()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(queued.is_empty());
    let queued = DeleteEvent { store: &w.store }
        .execute_notifying(online, UID, &w.notices(alice()))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(queued.is_empty());
    assert_eq!(
        w.store
            .object(online, UID)
            .await
            .unwrap_or_else(|e| panic!("{e}")),
        None
    );
    // Le serveur prévient les participants à l'enregistrement : aucun mail.
    assert!(w.queued().await.is_empty());
}
