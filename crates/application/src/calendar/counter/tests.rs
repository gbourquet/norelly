use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::counter::CounterState;
use norelly_domain::calendar::event::{Event, EventEnd};
use norelly_domain::calendar::itip::{Attendee, PartStat, RawInvitation};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::time::Date;
use norelly_domain::labels::LabelColor;
use norelly_domain::mailbox::{Correspondent, MailboxId, MailboxRole, Uid};
use norelly_domain::ports::{MailStore, StoredMessage, SyncBatch};
use norelly_test_support::calendar_contracts::{
    FakeCalendarCodec, FakeTimeZones, sample_invitation,
};
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris};
use norelly_test_support::compose_contracts::InMemoryComposeStore;
use norelly_test_support::contracts::{InMemoryAccountRepository, sample_account};
use norelly_test_support::imip_contracts::FakeItipComposer;
use norelly_test_support::mail_contracts::{InMemoryMailStore, mailbox, sample_message, state};

use super::*;

const UID: &str = "revue@norelly.test";
const COUNTER: &[u8] = b"COUNTER de Bob";
const NOW: i64 = 1_796_117_400;

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn uid(n: u32) -> Uid {
    Uid::new(n).unwrap_or_else(|| panic!("uid"))
}

fn day() -> Date {
    Date::new(2025, 6, 2).unwrap_or_else(|e| panic!("{e}"))
}

/// La réunion d'Alice (le compte) : celle de l'invitation d'essai, Bob
/// invité.
fn meeting() -> CalendarObject {
    sample_invitation().objects.remove(0)
}

/// Proposition de Bob : 14 h - 15 h, avec un mot.
fn counter_calendar() -> DecodedCalendar {
    let mut input = meeting()
        .master()
        .unwrap_or_else(|| panic!("réunion"))
        .input()
        .clone();
    input.start = paris(day(), 14, 0);
    input.end = Some(EventEnd::At(paris(day(), 15, 0)));
    input.attendees = vec![Attendee::new(address("bob@example.org"))];
    input.comment = "Plutôt l'après-midi".to_owned();
    let event = Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"));
    DecodedCalendar {
        tasks: Default::default(),
        method: Some(Method::Counter),
        objects: vec![CalendarObject::single(event).unwrap_or_else(|e| panic!("{e}"))],
        skipped: 0,
    }
}

fn message_from(n: u32, from: &str) -> StoredMessage {
    let mut message = sample_message(n, 1_000 + i64::from(n), false);
    message.meta.headers.from = vec![Correspondent::new("Bob", from)];
    message
}

struct World {
    accounts: InMemoryAccountRepository,
    account: AccountId,
    mail: InMemoryMailStore,
    inbox: MailboxId,
    calendars: InMemoryCalendarStore,
    calendar: CalendarId,
    codec: Arc<FakeCalendarCodec>,
    outbox: InMemoryComposeStore,
}

impl World {
    /// Alice organise la réunion ; message 1 : proposition de Bob ;
    /// message 2 : la même, envoyée par un inconnu.
    async fn new() -> Self {
        Self::with_meeting_on(false).await
    }

    /// La réunion rangée dans l'agenda du compte, ou dans celui de cet
    /// ordinateur (`local`).
    async fn with_meeting_on(local: bool) -> Self {
        let accounts = InMemoryAccountRepository::default();
        let account = accounts
            .insert(&sample_account("alice@example.com", false))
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
                    message_from(1, "bob@example.org"),
                    message_from(2, "mallory@example.net"),
                ],
                state: state(1, 1, 4),
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        let raw = RawInvitation::new(Method::Counter, UID, COUNTER.to_vec())
            .unwrap_or_else(|e| panic!("{e}"));
        for n in 1..=2 {
            assert!(
                mail.record_invitation(inbox, uid(n), &raw)
                    .await
                    .unwrap_or_else(|e| panic!("{e}"))
            );
        }
        let calendars = InMemoryCalendarStore::default();
        let calendar = calendars
            .create_calendar(
                &Calendar {
                    name: CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}")),
                    color: LabelColor::new(0x33, 0x66, 0xcc),
                    visible: true,
                    owner: if local {
                        CalendarOwner::ThisComputer
                    } else {
                        CalendarOwner::Account(account)
                    },
                },
                true,
            )
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .id;
        calendars
            .create_object(calendar, &meeting())
            .await
            .unwrap_or_else(|e| panic!("{e}"));
        Self {
            accounts,
            account,
            mail,
            inbox,
            calendars,
            calendar,
            codec: Arc::new(FakeCalendarCodec::new(COUNTER.to_vec(), counter_calendar())),
            outbox: InMemoryComposeStore::default(),
        }
    }

    async fn message(&self, n: u32) -> MessageId {
        self.mail
            .unapplied_invitations(self.account, 10)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .iter()
            .map(|i| i.message)
            .nth(n as usize - 1)
            .unwrap_or_else(|| panic!("message {n}"))
    }

    fn answer(
        &self,
    ) -> AnswerCounter<
        '_,
        InMemoryMailStore,
        InMemoryAccountRepository,
        InMemoryCalendarStore,
        FakeTimeZones,
        FakeCalendarCodec,
        FakeItipComposer,
        InMemoryComposeStore,
    > {
        AnswerCounter {
            invitations: &self.mail,
            accounts: &self.accounts,
            calendars: &self.calendars,
            zones: &FakeTimeZones,
            codec: Arc::clone(&self.codec) as Arc<dyn CalendarCodec>,
            sender: SendItip {
                codec: &*self.codec,
                composer: &FakeItipComposer,
                outbox: &self.outbox,
            },
        }
    }

    async fn stored(&self) -> CalendarObject {
        self.calendars
            .object(self.calendar, UID)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("réunion"))
    }

    async fn queued(&self) -> Vec<(String, Vec<String>)> {
        self.outbox
            .outbox(self.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .iter()
            .map(|i| (i.subject.clone(), i.message.recipients.clone()))
            .collect()
    }

    async fn decision(&self, message: MessageId) -> Option<CounterDecision> {
        self.mail
            .counter_decision(message)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }
}

#[tokio::test]
async fn proposition_lue_avec_la_reunion() {
    let world = World::new().await;
    let loaded = load_counter(
        &world.mail,
        &world.accounts,
        &world.calendars,
        &(Arc::clone(&world.codec) as Arc<dyn CalendarCodec>),
        world.message(1).await,
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"))
    .unwrap_or_else(|| panic!("proposition"))
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(loaded.counter.proposer.address, address("bob@example.org"));
    assert_eq!(loaded.counter.comment, "Plutôt l'après-midi");
    assert_eq!(loaded.counter.state, CounterState::Pending);
    assert_eq!(loaded.meeting.calendar, world.calendar);
    assert_eq!(loaded.meeting.object, meeting());

    let stranger = load_counter(
        &world.mail,
        &world.accounts,
        &world.calendars,
        &(Arc::clone(&world.codec) as Arc<dyn CalendarCodec>),
        world.message(2).await,
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(stranger, Some(Err(CounterRefusal::UnknownSender)));
}

#[tokio::test]
async fn acceptee_la_reunion_est_deplacee_et_tous_prevenus() {
    let world = World::new().await;
    let message = world.message(1).await;
    world
        .answer()
        .accept(
            message,
            "Mis à jour : Revue de projet",
            "Nouvel horaire",
            NOW,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    let stored = world.stored().await;
    let input = stored.master().unwrap_or_else(|| panic!("réunion")).input();
    assert_eq!(input.start, paris(day(), 14, 0));
    assert_eq!(input.end, Some(EventEnd::At(paris(day(), 15, 0))));
    assert_eq!(input.sequence, 2);
    assert_eq!(input.attendees[1].partstat, PartStat::NeedsAction);
    assert_eq!(
        world.queued().await,
        [(
            "Mis à jour : Revue de projet".to_owned(),
            vec!["bob@example.org".to_owned()]
        )]
    );
    assert_eq!(
        world.decision(message).await,
        Some(CounterDecision::Accepted)
    );

    // Une seule fois.
    assert_eq!(
        world.answer().accept(message, "s", "t", NOW).await,
        Err(CounterFailure::Counter(CounterError::NotPending))
    );
    assert_eq!(
        world.answer().decline(message, "s", "t", NOW).await,
        Err(CounterFailure::Counter(CounterError::NotPending))
    );
    assert_eq!(world.queued().await.len(), 1);
}

#[tokio::test]
async fn refusee_le_participant_est_prevenu_et_la_reunion_reste() {
    let world = World::new().await;
    let message = world.message(1).await;
    world
        .answer()
        .decline(message, "Refusé : Revue de projet", "Horaire maintenu", NOW)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(world.stored().await, meeting());
    assert_eq!(
        world.queued().await,
        [(
            "Refusé : Revue de projet".to_owned(),
            vec!["bob@example.org".to_owned()]
        )]
    );
    assert_eq!(
        world.decision(message).await,
        Some(CounterDecision::Declined)
    );
}

#[tokio::test]
async fn acceptee_pour_une_reunion_rangee_sur_cet_ordinateur() {
    // Réunion d'un agenda « Sur cet ordinateur », organisée par le compte
    // (invitations envoyées depuis lui) : agenda proposé par défaut.
    let world = World::with_meeting_on(true).await;
    let message = world.message(1).await;
    world
        .answer()
        .accept(
            message,
            "Mis à jour : Revue de projet",
            "Nouvel horaire",
            NOW,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let stored = world.stored().await;
    let input = stored.master().unwrap_or_else(|| panic!("réunion")).input();
    assert_eq!(input.start, paris(day(), 14, 0));
    assert_eq!(world.queued().await.len(), 1);
}

#[tokio::test]
async fn proposition_d_un_inconnu_sans_effet() {
    let world = World::new().await;
    let message = world.message(2).await;
    assert_eq!(
        world.answer().accept(message, "s", "t", NOW).await,
        Err(CounterFailure::Refused(CounterRefusal::UnknownSender))
    );
    assert_eq!(
        world.answer().decline(message, "s", "t", NOW).await,
        Err(CounterFailure::Refused(CounterRefusal::UnknownSender))
    );
    assert_eq!(world.stored().await, meeting());
    assert!(world.queued().await.is_empty());
    assert_eq!(world.decision(message).await, None);
}

#[tokio::test]
async fn message_invalide_sans_effet() {
    let world = World::new().await;
    let message = world.message(1).await;
    // Sujet sur deux lignes : refusé avant tout enregistrement.
    assert!(matches!(
        world
            .answer()
            .accept(message, "a\r\nBcc: x", "t", NOW)
            .await,
        Err(CounterFailure::Send(_))
    ));
    assert_eq!(world.stored().await, meeting());
    assert!(world.queued().await.is_empty());
    assert_eq!(world.decision(message).await, None);
    let _ = world.inbox;
}

async fn read_card(
    world: &World,
    message: MessageId,
    zone: &norelly_domain::calendar::time::TimeZoneId,
) -> crate::calendar::invitations::InvitationCard {
    crate::calendar::invitations::ReadMessageInvitation {
        invitations: &world.mail,
        accounts: &world.accounts,
        query: &world.calendars,
        expander: &norelly_test_support::calendar_contracts::FakeRecurrenceExpander::default(),
        codec: Arc::clone(&world.codec) as Arc<dyn CalendarCodec>,
    }
    .execute(message, zone)
    .await
    .unwrap_or_else(|e| panic!("{e}"))
    .unwrap_or_else(|| panic!("carte"))
}

#[tokio::test]
async fn carte_de_la_proposition_avec_l_horaire_actuel() {
    use norelly_domain::calendar::time::{DateTime, Instant, Time, TimeZoneId};

    let world = World::new().await;
    let utc = |h: u8| {
        Instant::from_utc(DateTime::new(
            day(),
            Time::new(h, 0, 0).unwrap_or_else(|e| panic!("{e}")),
        ))
    };
    let zone = TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"));
    let card = read_card(&world, world.message(1).await, &zone).await;
    let view = card.counter.unwrap_or_else(|| panic!("proposition"));
    assert_eq!(view.counter.proposer.address, address("bob@example.org"));
    assert_eq!(view.counter.state, CounterState::Pending);
    assert_eq!(
        view.current.map(|s| (s.start, s.end)),
        Some((utc(8), utc(9)))
    );
    assert_eq!(
        card.slot.map(|s| (s.start, s.end)),
        Some((utc(12), utc(13)))
    );

    // Après refus : l'état suit.
    let first = world.message(1).await;
    world
        .answer()
        .decline(first, "s", "t", NOW)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let card = read_card(&world, first, &zone).await;
    assert_eq!(
        card.counter.map(|v| v.counter.state),
        Some(CounterState::Declined)
    );

    // D'un inconnu : pas de proposition.
    assert_eq!(
        read_card(&world, world.message(2).await, &zone)
            .await
            .counter,
        None
    );
}

#[tokio::test]
async fn acceptee_dans_un_agenda_dont_le_serveur_previent_aucun_mail() {
    let world = World::new().await;
    norelly_test_support::calendar_scheduling_contracts::server_scheduled_calendar(
        &world.calendars,
        world.account,
        "alice@example.com",
    )
    .await;
    let message = world.message(1).await;
    world
        .answer()
        .accept(
            message,
            "Mis à jour : Revue de projet",
            "Nouvel horaire",
            NOW,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // La réunion déplacée est enregistrée : le serveur prévient les
    // participants, aucun mail ne part.
    let stored = world.stored().await;
    let input = stored.master().unwrap_or_else(|| panic!("réunion")).input();
    assert_eq!(input.start, paris(day(), 14, 0));
    assert!(world.queued().await.is_empty());
    assert_eq!(
        world.decision(message).await,
        Some(CounterDecision::Accepted)
    );
}
