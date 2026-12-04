use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName};
use norelly_domain::calendar::event::{EventEnd, EventInput};
use norelly_domain::calendar::itip::updates::{EventChange, Standing};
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
use crate::calendar::imip::SendItip;
use crate::calendar::proposal::{CounterDraft, ProposalFailure, ProposeNewTime, SentProposal};
use norelly_domain::calendar::edit::DraftTimes;
use norelly_domain::calendar::proposal::ProposalError;
use norelly_domain::ports::OutboxStore;
use norelly_test_support::compose_contracts::InMemoryComposeStore;
use norelly_test_support::imip_contracts::FakeItipComposer;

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
    /// Boîte des indésirables, avec un message d'Alice (`uid` 1).
    junk: MailboxId,
    calendars: InMemoryCalendarStore,
    codec: Arc<dyn CalendarCodec>,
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
        let boxes = mail
            .replace_mailboxes(
                account,
                &[
                    mailbox("INBOX", MailboxRole::Inbox, true),
                    mailbox("Junk", MailboxRole::Junk, true),
                ],
            )
            .await
            .unwrap_or_else(|e| panic!("{e}"));
        let id_of = |role: MailboxRole| {
            boxes
                .iter()
                .find(|b| b.mailbox.role == role)
                .map(|b| b.id)
                .unwrap_or_else(|| panic!("boîte {role:?}"))
        };
        let (inbox, junk) = (id_of(MailboxRole::Inbox), id_of(MailboxRole::Junk));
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
        mail.apply_sync(
            junk,
            &SyncBatch {
                reset: false,
                removed: vec![],
                flag_changes: vec![],
                new: vec![message_from(1, "alice@example.com")],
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
            junk,
            calendars: InMemoryCalendarStore::default(),
            codec: codec(),
        }
    }

    /// Le même monde, invitations lues par le vrai traducteur.
    async fn real() -> Self {
        Self {
            codec: Arc::new(norelly_calendar::ICalendarCodec),
            ..Self::new().await
        }
    }

    /// Lie au message `n` l'invitation `text` de méthode `method`.
    async fn record(&self, n: u32, method: Method, text: &str) -> MessageId {
        let raw = RawInvitation::new(method, UID, text.as_bytes().to_vec())
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            self.mail
                .record_invitation(self.inbox, uid(n), &raw)
                .await
                .unwrap_or_else(|e| panic!("{e}"))
        );
        self.mail
            .uid_invitations(self.account, UID, 10)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .into_iter()
            .find(|i| i.message_id.as_deref() == Some(&format!("m{n}@example.com")))
            .map(|i| i.message)
            .unwrap_or_else(|| panic!("message {n}"))
    }

    async fn entry(&self) -> Option<CalendarEntry> {
        self.calendars
            .account_object(self.account, UID)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// L'événement de l'invitation dans l'agenda.
    async fn event(&self) -> Event {
        self.entry()
            .await
            .and_then(|e| e.object.master().cloned())
            .unwrap_or_else(|| panic!("événement absent de l'agenda"))
    }

    async fn add(&self, message: MessageId) -> Result<CalendarId, InvitationActionFailure> {
        AddInvitationToCalendar {
            invitations: &self.mail,
            accounts: &self.accounts,
            calendars: &self.calendars,
            codec: self.codec.clone(),
        }
        .execute(message)
        .await
    }

    async fn remove(&self, message: MessageId) -> Result<CalendarId, InvitationActionFailure> {
        RemoveCancelledEvent {
            invitations: &self.mail,
            accounts: &self.accounts,
            calendars: &self.calendars,
            codec: self.codec.clone(),
        }
        .execute(message)
        .await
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
            codec: self.codec.clone(),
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
            codec: self.codec.clone(),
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

/// L'invitation reçue n'est pas dans l'agenda, et la carte de son
/// message propose de l'ajouter ; ajoutée sur demande.
async fn proposed_not_added(world: &World, message: MessageId) {
    assert!(
        world.entry().await.is_none(),
        "invitation ajoutée d'elle-même"
    );
    let card = world.card(message).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.review.proposal, Proposal::AddToCalendar);
    world.add(message).await.unwrap_or_else(|e| panic!("{e}"));
    assert!(world.event().await.is_pending_invitation());
}

#[tokio::test]
async fn invitation_d_un_autre_expediteur_pas_ajoutee_d_elle_meme() {
    let world = World::new().await;
    world.calendar(true).await;
    // Message de Mallory, organisateur annoncé Alice.
    world.invite(2).await;
    let message = world.message_id(2).await;
    assert_eq!(world.apply().await, 0);
    proposed_not_added(&world, message).await;
}

#[tokio::test]
async fn invitation_a_l_expediteur_falsifie_pas_ajoutee_d_elle_meme() {
    let world = World::new().await;
    world.calendar(true).await;
    // Message 4 d'Alice, que le serveur du compte dit falsifié.
    let mut forged = message_from(4, "alice@example.com");
    forged.meta.headers.sender_auth = norelly_domain::sender_auth::SenderAuth::Fail;
    world
        .mail
        .apply_sync(
            world.inbox,
            &SyncBatch {
                reset: false,
                removed: vec![],
                flag_changes: vec![],
                new: vec![forged],
                state: state(1, 2, 5),
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    world.invite(4).await;
    let message = world.message_id(4).await;
    assert_eq!(world.apply().await, 0);
    proposed_not_added(&world, message).await;
}

#[tokio::test]
async fn invitation_rangee_dans_les_indesirables_pas_ajoutee_d_elle_meme() {
    let world = World::new().await;
    world.calendar(true).await;
    assert!(
        world
            .mail
            .record_invitation(world.junk, uid(1), &raw_request())
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    );
    let message = world
        .mail
        .unapplied_invitations(world.account, 10)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|i| i.mailbox_role == MailboxRole::Junk)
        .map(|i| i.message)
        .unwrap_or_else(|| panic!("invitation des indésirables"));
    assert_eq!(world.apply().await, 0);
    proposed_not_added(&world, message).await;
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
async fn carte_montre_la_reponse_enregistree_dans_l_agenda() {
    use norelly_domain::calendar::reply::{Response, answer};
    let world = World::new().await;
    let primary = world.calendar(true).await;
    world.invite(1).await;
    let message = world.message_id(1).await;
    world.apply().await;
    let entry = world
        .calendars
        .account_object(world.account, UID)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("dans l'agenda"));
    let declined = answer(&entry.object, Response::Decline).unwrap_or_else(|e| panic!("{e}"));
    world
        .calendars
        .replace_object(primary, &declined)
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    let card = world.card(message).await.unwrap_or_else(|| panic!("carte"));
    let own = card.own.unwrap_or_else(|| panic!("utilisateur invité"));
    assert_eq!(own.partstat, PartStat::Declined);
    assert_eq!(card.in_calendar.map(|e| e.calendar), Some(primary));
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

/// L'invitation d'exemple, version 2 : déplacée à 15 h.
fn moved_request() -> String {
    SAMPLE_INVITATION
        .replace("SEQUENCE:1", "SEQUENCE:2")
        .replace("T100000", "T150000")
        .replace("T110000", "T160000")
}

/// L'annulation de l'invitation d'exemple.
fn cancel() -> String {
    SAMPLE_INVITATION
        .replace("METHOD:REQUEST", "METHOD:CANCEL")
        .replace("SEQUENCE:1", "SEQUENCE:2")
        .replace("STATUS:TENTATIVE", "STATUS:CANCELLED")
}

fn paris_hour(hour: u8) -> norelly_domain::calendar::event::EventTime {
    paris(
        Date::new(2025, 6, 2).unwrap_or_else(|e| panic!("{e}")),
        hour,
        0,
    )
}

#[tokio::test]
async fn mise_a_jour_de_l_organisateur_appliquee_et_montree() {
    let world = World::real().await;
    world.calendar(true).await;
    world.record(1, Method::Request, SAMPLE_INVITATION).await;
    assert_eq!(world.apply().await, 1);
    let update = world.record(3, Method::Request, &moved_request()).await;
    assert_eq!(world.apply().await, 1);
    assert_eq!(world.event().await.start(), &paris_hour(15));

    let card = world.card(update).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.review.standing, Standing::Current);
    assert!(card.review.is_update);
    assert_eq!(
        card.review.changes,
        [EventChange::Time {
            previous_start: paris_hour(10),
            previous_end: Some(EventEnd::At(paris_hour(11))),
        }]
    );
}

#[tokio::test]
async fn mise_a_jour_d_un_autre_expediteur_ou_plus_ancienne_ignoree() {
    let world = World::real().await;
    world.calendar(true).await;
    world.record(1, Method::Request, &moved_request()).await;
    world.apply().await;
    // Une version plus ancienne, puis une plus récente d'un autre
    // expéditeur : l'agenda ne bouge pas.
    let older = world.record(3, Method::Request, SAMPLE_INVITATION).await;
    let other = SAMPLE_INVITATION
        .replace("SEQUENCE:1", "SEQUENCE:5")
        .replace("T100000", "T080000");
    let forged = world.record(2, Method::Request, &other).await;
    assert_eq!(world.apply().await, 0);
    assert_eq!(world.event().await.start(), &paris_hour(15));

    let card = world.card(older).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.review.standing, Standing::Outdated);
    assert_eq!(card.review.proposal, Proposal::Nothing);
    let card = world.card(forged).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.review.standing, Standing::NotApplied);
}

#[tokio::test]
async fn annulation_appliquee_puis_retrait_propose() {
    let world = World::real().await;
    let primary = world.calendar(true).await;
    let request = world.record(1, Method::Request, SAMPLE_INVITATION).await;
    world.apply().await;
    let cancelled = world.record(3, Method::Cancel, &cancel()).await;
    assert_eq!(world.apply().await, 1);
    assert_eq!(
        world.event().await.input().status,
        Some(norelly_domain::calendar::itip::EventStatus::Cancelled)
    );

    let card = world
        .card(cancelled)
        .await
        .unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.review.proposal, Proposal::RemoveFromCalendar);
    // Une requête n'a rien à retirer.
    assert!(matches!(
        world.remove(request).await,
        Err(InvitationActionFailure::NotProposed)
    ));
    assert_eq!(world.remove(cancelled).await.ok(), Some(primary));
    assert_eq!(world.entry().await, None);
    // Déjà retiré : plus proposé.
    assert!(matches!(
        world.remove(cancelled).await,
        Err(InvitationActionFailure::NotProposed)
    ));
}

#[tokio::test]
async fn annulation_d_un_autre_expediteur_ignoree() {
    let world = World::real().await;
    world.calendar(true).await;
    world.record(1, Method::Request, SAMPLE_INVITATION).await;
    world.apply().await;
    let forged = world.record(2, Method::Cancel, &cancel()).await;
    assert_eq!(world.apply().await, 0);
    assert_eq!(
        world.event().await.input().status,
        Some(norelly_domain::calendar::itip::EventStatus::Tentative)
    );
    assert!(matches!(
        world.remove(forged).await,
        Err(InvitationActionFailure::NotProposed)
    ));
    assert!(world.entry().await.is_some());
}

#[tokio::test]
async fn mise_a_jour_d_un_evenement_retire_ajoutee_sur_demande() {
    let world = World::real().await;
    let primary = world.calendar(true).await;
    world.record(1, Method::Request, SAMPLE_INVITATION).await;
    world.apply().await;
    world
        .calendars
        .delete_object(primary, UID)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // La mise à jour d'un événement que l'utilisateur a retiré : pas
    // ajoutée d'office, proposée.
    let update = world.record(3, Method::Request, &moved_request()).await;
    assert_eq!(world.apply().await, 0);
    assert_eq!(world.entry().await, None);
    let card = world.card(update).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.review.proposal, Proposal::AddToCalendar);

    assert!(matches!(world.add(update).await, Ok(id) if id == primary));
    let event = world.event().await;
    assert_eq!(event.start(), &paris_hour(15));
    assert!(event.is_pending_invitation());
    assert_eq!(
        event.input().mail_link.as_ref().map(MailLink::message_id),
        Some("m3@example.com")
    );
    // Déjà ajouté : plus proposé.
    assert!(matches!(
        world.add(update).await,
        Err(InvitationActionFailure::NotProposed)
    ));
}

#[tokio::test]
async fn ajout_sans_agenda_principal_refuse() {
    let world = World::real().await;
    let request = world.record(1, Method::Request, SAMPLE_INVITATION).await;
    assert!(matches!(
        world.add(request).await,
        Err(InvitationActionFailure::NoPrimaryCalendar)
    ));
    let unknown = MessageId::new(999).unwrap_or_else(|| panic!("id"));
    assert!(matches!(
        world.add(unknown).await,
        Err(InvitationActionFailure::NotFound)
    ));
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

// ---------------------------------------------------------------------
// Refus d'une proposition d'horaire (DECLINECOUNTER) reçu
// ---------------------------------------------------------------------

impl World {
    /// L'invitation de l'agenda, après une proposition d'horaire envoyée.
    async fn propose(&self) {
        let entry = self.stored_entry().await;
        let proposal = norelly_domain::calendar::proposal::propose_new_time(
            &entry.object,
            &norelly_domain::calendar::edit::DraftTimes::Timed {
                start: DateTime::new(
                    Date::new(2025, 6, 5).unwrap_or_else(|e| panic!("{e}")),
                    Time::new(14, 0, 0).unwrap_or_else(|e| panic!("{e}")),
                ),
                start_zone: paris_zone(),
                end: DateTime::new(
                    Date::new(2025, 6, 5).unwrap_or_else(|e| panic!("{e}")),
                    Time::new(15, 0, 0).unwrap_or_else(|e| panic!("{e}")),
                ),
                end_zone: paris_zone(),
            },
            &norelly_domain::calendar::reply::ReplyComment::new("")
                .unwrap_or_else(|e| panic!("{e}")),
            &FakeTimeZones,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        self.calendars
            .replace_object(entry.calendar, &proposal.marked)
            .await
            .unwrap_or_else(|e| panic!("{e}"));
    }

    async fn stored_entry(&self) -> CalendarEntry {
        self.calendars
            .account_object(self.account, UID)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("invitation absente de l'agenda"))
    }

    /// Le message `n` porte le refus de la proposition.
    async fn decline_counter(&self, n: u32) {
        let object = sample_invitation().objects.remove(0);
        let bytes = self
            .codec
            .encode_itip(Method::DeclineCounter, &object, utc(9, 0))
            .unwrap_or_else(|e| panic!("{e}"));
        let raw = RawInvitation::new(Method::DeclineCounter, UID, bytes)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            self.mail
                .record_invitation(self.inbox, uid(n), &raw)
                .await
                .unwrap_or_else(|e| panic!("{e}"))
        );
    }

    async fn counter_declined(&self) -> Option<bool> {
        self.stored_entry()
            .await
            .object
            .master()
            .and_then(|e| e.input().invitation.as_ref())
            .and_then(|i| i.counter.as_ref())
            .map(|c| c.declined)
    }
}

#[tokio::test]
async fn refus_de_la_proposition_par_l_organisateur_garde_sur_l_invitation() {
    let world = World::new().await;
    world.calendar(true).await;
    world.invite(1).await;
    world.apply().await;
    world.propose().await;
    assert_eq!(world.counter_declined().await, Some(false));

    world.decline_counter(3).await;
    assert_eq!(world.apply().await, 1, "invitation de l'agenda modifiée");
    assert_eq!(world.counter_declined().await, Some(true));
}

#[tokio::test]
async fn refus_venu_d_un_autre_que_l_organisateur_ignore() {
    let world = World::new().await;
    world.calendar(true).await;
    world.invite(1).await;
    world.apply().await;
    world.propose().await;

    // Message 2 : envoyé par mallory@example.net.
    world.decline_counter(2).await;
    world.apply().await;
    assert_eq!(world.counter_declined().await, Some(false));
}

// ---------------------------------------------------------------------
// Proposer un autre horaire (COUNTER)
// ---------------------------------------------------------------------

const NOW: i64 = 1_796_117_400;

fn june(day: u8, start: u8, end: u8) -> DraftTimes {
    let at = |hour| {
        DateTime::new(
            Date::new(2025, 6, day).unwrap_or_else(|e| panic!("{e}")),
            Time::new(hour, 0, 0).unwrap_or_else(|e| panic!("{e}")),
        )
    };
    DraftTimes::Timed {
        start: at(start),
        start_zone: paris_zone(),
        end: at(end),
        end_zone: paris_zone(),
    }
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

impl World {
    async fn propose_counter(
        &self,
        outbox: &InMemoryComposeStore,
        message: MessageId,
        times: &DraftTimes,
    ) -> Result<SentProposal, ProposalFailure> {
        self.propose_counter_saying(outbox, message, times, "Jeudi m'irait mieux.")
            .await
    }

    async fn propose_counter_saying(
        &self,
        outbox: &InMemoryComposeStore,
        message: MessageId,
        times: &DraftTimes,
        comment: &str,
    ) -> Result<SentProposal, ProposalFailure> {
        ProposeNewTime {
            invitations: &self.mail,
            accounts: &self.accounts,
            calendars: &self.calendars,
            zones: &FakeTimeZones,
            sender: SendItip {
                codec: &*self.codec,
                composer: &FakeItipComposer,
                outbox,
            },
        }
        .execute(
            message,
            &CounterDraft {
                times: times.clone(),
                comment,
                subject: "Nouvel horaire proposé : Revue de projet",
                text: "Bob propose jeudi 5 juin, 14:00.",
            },
            NOW,
        )
        .await
    }
}

#[tokio::test]
async fn proposer_un_autre_horaire_envoie_un_counter_a_l_organisateur() {
    let world = World::new().await;
    world.calendar(true).await;
    world.invite(1).await;
    let message = world.message_id(1).await;
    world.apply().await;
    let outbox = InMemoryComposeStore::default();

    let sent = world
        .propose_counter(&outbox, message, &june(5, 14, 15))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sent.account, world.account);

    let items = outbox
        .outbox(world.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.id, sent.outbox);
    assert_eq!(item.subject, "Nouvel horaire proposé : Revue de projet");
    assert_eq!(item.message.from, "bob@example.org");
    assert_eq!(item.message.recipients, ["alice@example.com"]);

    let written = world
        .codec
        .decode(&calendar_of(&item.message.raw))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(written.method, Some(Method::Counter));
    let counter = written.objects[0]
        .master()
        .unwrap_or_else(|| panic!("série"))
        .input();
    assert_eq!(
        counter.start,
        paris(
            Date::new(2025, 6, 5).unwrap_or_else(|e| panic!("{e}")),
            14,
            0
        )
    );
    assert_eq!(counter.comment, "Jeudi m'irait mieux.");
    assert_eq!(counter.attendees.len(), 1);
    assert_eq!(counter.attendees[0].address, address("bob@example.org"));

    // La proposition reste visible sur l'invitation.
    assert_eq!(world.counter_declined().await, Some(false));
}

#[tokio::test]
async fn proposition_sans_invitation_dans_l_agenda_refusee() {
    let world = World::new().await;
    world.calendar(true).await;
    world.invite(1).await;
    let message = world.message_id(1).await;
    let outbox = InMemoryComposeStore::default();
    assert_eq!(
        world
            .propose_counter(&outbox, message, &june(5, 14, 15))
            .await
            .err(),
        Some(ProposalFailure::NotInCalendar)
    );
    let unknown = MessageId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        world
            .propose_counter(&outbox, unknown, &june(5, 14, 15))
            .await
            .err(),
        Some(ProposalFailure::NotFound)
    );
    assert!(
        outbox
            .outbox(world.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}

#[tokio::test]
async fn proposition_refusee_par_le_domaine_sans_envoi() {
    let world = World::new().await;
    world.calendar(true).await;
    world.invite(1).await;
    let message = world.message_id(1).await;
    world.apply().await;
    let outbox = InMemoryComposeStore::default();
    assert_eq!(
        world
            .propose_counter(&outbox, message, &june(2, 10, 11))
            .await
            .err(),
        Some(ProposalFailure::Proposal(ProposalError::SameTime))
    );
    assert!(
        outbox
            .outbox(world.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
    assert_eq!(world.counter_declined().await, None);
}

#[tokio::test]
async fn commentaire_invalide_refuse_sans_envoi() {
    let world = World::new().await;
    world.calendar(true).await;
    world.invite(1).await;
    let message = world.message_id(1).await;
    world.apply().await;
    let outbox = InMemoryComposeStore::default();
    assert_eq!(
        world
            .propose_counter_saying(&outbox, message, &june(5, 14, 15), "a\u{1b}[31mb")
            .await
            .err(),
        Some(ProposalFailure::Proposal(ProposalError::InvalidComment))
    );
    assert!(
        outbox
            .outbox(world.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}

// ---------------------------------------------------------------------
// Coût borné de l'application des invitations
// ---------------------------------------------------------------------

/// Traducteur qui compte ses lectures, chacune retardée de `delay`.
struct CountingCodec {
    inner: Arc<dyn CalendarCodec>,
    decoded: Arc<std::sync::atomic::AtomicUsize>,
    delay: Duration,
}

impl CountingCodec {
    fn real(delay: Duration) -> (Arc<dyn CalendarCodec>, Arc<std::sync::atomic::AtomicUsize>) {
        let decoded = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let codec = Arc::new(Self {
            inner: Arc::new(norelly_calendar::ICalendarCodec),
            decoded: Arc::clone(&decoded),
            delay,
        });
        (codec, decoded)
    }
}

impl CalendarCodec for CountingCodec {
    fn decode(
        &self,
        bytes: &[u8],
    ) -> Result<
        norelly_domain::calendar::codec::DecodedCalendar,
        norelly_domain::calendar::codec::CalendarCodecError,
    > {
        self.decoded
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(self.delay);
        self.inner.decode(bytes)
    }

    fn encode(
        &self,
        objects: &[CalendarObject],
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode(objects)
    }

    fn encode_calendar(
        &self,
        name: &norelly_domain::calendar::agenda::CalendarName,
        objects: &[CalendarObject],
        stamp: norelly_domain::calendar::time::Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode_calendar(name, objects, stamp)
    }

    fn encode_itip(
        &self,
        method: Method,
        object: &CalendarObject,
        stamp: Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode_itip(method, object, stamp)
    }

    fn encode_resource(
        &self,
        object: &CalendarObject,
        stamp: Instant,
        agent: norelly_domain::calendar::remote::ScheduleAgent,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode_resource(object, stamp, agent)
    }

    fn encode_task(
        &self,
        task: &norelly_domain::tasks::task::Task,
        stamp: Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode_task(task, stamp)
    }

    fn encode_task_list(
        &self,
        name: &norelly_domain::tasks::list::TaskListName,
        tasks: &[norelly_domain::tasks::task::Task],
        stamp: Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode_task_list(name, tasks, stamp)
    }
}

impl World {
    /// Ajoute les messages 4 à `last` de la boîte de réception.
    async fn more_messages(&self, last: u32) {
        self.mail
            .apply_sync(
                self.inbox,
                &SyncBatch {
                    reset: false,
                    removed: vec![],
                    flag_changes: vec![],
                    new: (4..=last)
                        .map(|n| message_from(n, "alice@example.com"))
                        .collect(),
                    state: state(1, 2, last + 1),
                },
            )
            .await
            .unwrap_or_else(|e| panic!("{e}"));
    }

    async fn unapplied(&self) -> usize {
        self.mail
            .unapplied_invitations(self.account, 1_000)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .len()
    }
}

impl World {
    /// Répond `response` à l'invitation du message `message`, sans
    /// prévenir l'organisateur.
    async fn respond(
        &self,
        message: MessageId,
        response: norelly_domain::calendar::reply::Response,
    ) -> Result<crate::calendar::reply::Responded, crate::calendar::reply::RespondFailure> {
        crate::calendar::reply::RespondToInvitation {
            invitations: &self.mail,
            calendars: &self.calendars,
            decoder: self.codec.clone(),
            sender: SendItip {
                codec: &norelly_calendar::ICalendarCodec,
                composer: &FakeItipComposer,
                outbox: &InMemoryComposeStore::default(),
            },
        }
        .execute(message, &[address("bob@example.org")], response, None, 1)
        .await
    }
}

#[tokio::test]
async fn relecture_trop_longue_d_une_invitation_abandonnee() {
    let (codec, decoded) = CountingCodec::real(Duration::from_millis(500));
    let raw = RawInvitation::new(Method::Request, UID, SAMPLE_INVITATION.as_bytes().to_vec())
        .unwrap_or_else(|e| panic!("{e}"));
    let started = std::time::Instant::now();
    let read = decode_within(&codec, &raw, Duration::from_millis(20))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read, None);
    assert!(started.elapsed() < Duration::from_millis(400));
    assert_eq!(decoded.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn annulations_relues_sans_leur_historique() {
    let (codec, decoded) = CountingCodec::real(Duration::ZERO);
    let world = World {
        codec,
        ..World::new().await
    };
    world.calendar(true).await;
    for n in 1..=3 {
        world.record(n, Method::Cancel, &cancel()).await;
    }
    world.apply().await;
    // Une lecture par annulation : l'historique ne sert qu'aux requêtes.
    assert_eq!(decoded.load(std::sync::atomic::Ordering::SeqCst), 3);
    assert_eq!(world.unapplied().await, 0);
}

#[tokio::test]
async fn invitations_appliquees_par_passes_bornees() {
    use norelly_domain::calendar::itip::MAX_INVITATIONS_PER_PASS;
    let world = World::new().await;
    world.calendar(true).await;
    let last = u32::try_from(MAX_INVITATIONS_PER_PASS + 1).unwrap_or_else(|e| panic!("{e}"));
    world.more_messages(last).await;
    for n in 1..=last {
        world.invite(n).await;
    }
    assert_eq!(world.apply().await, 1);
    // Le reste attend la passe suivante.
    assert_eq!(world.unapplied().await, 1);
    assert_eq!(world.apply().await, 0);
    assert_eq!(world.unapplied().await, 0);
}

#[tokio::test]
async fn reunion_refusee_carte_refusee_et_mise_a_jour_pas_remise_dans_l_agenda() {
    use norelly_domain::calendar::reply::Response;
    let world = World::real().await;
    world.calendar(true).await;
    let request = world.record(1, Method::Request, SAMPLE_INVITATION).await;
    world.apply().await;
    world
        .respond(request, Response::Decline)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(world.entry().await, None);
    // La carte montre toujours le refus.
    let card = world.card(request).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.own.map(|a| a.partstat), Some(PartStat::Declined));
    assert_eq!(card.recorded.map(|r| r.response), Some(Response::Decline));
    // On change d'avis en y répondant, pas en l'ajoutant en attente.
    assert_eq!(card.review.proposal, Proposal::Nothing);
    assert!(matches!(
        world.add(request).await,
        Err(InvitationActionFailure::NotProposed)
    ));

    // Une mise à jour de la réunion refusée : pas remise d'office dans
    // l'agenda, la carte propose de l'ajouter.
    let update = world.record(3, Method::Request, &moved_request()).await;
    assert_eq!(world.apply().await, 0);
    assert_eq!(world.entry().await, None);
    let card = world.card(update).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.review.proposal, Proposal::AddToCalendar);
}

#[tokio::test]
async fn pas_de_reponse_a_une_mise_a_jour_non_appliquee() {
    use norelly_domain::calendar::reply::Response;
    let world = World::real().await;
    world.calendar(true).await;
    world.record(1, Method::Request, SAMPLE_INVITATION).await;
    world.apply().await;
    // Une version plus récente envoyée par un autre que l'organisateur :
    // pas appliquée ; y répondre accepterait la version de l'agenda, pas
    // l'horaire montré.
    let forged = world.record(2, Method::Request, &moved_request()).await;
    world.apply().await;
    let card = world.card(forged).await.unwrap_or_else(|| panic!("carte"));
    assert_eq!(card.review.standing, Standing::NotApplied);
    assert_eq!(
        world.respond(forged, Response::Accept).await,
        Err(crate::calendar::reply::RespondFailure::Unavailable)
    );
    assert!(world.event().await.is_pending_invitation());
}
