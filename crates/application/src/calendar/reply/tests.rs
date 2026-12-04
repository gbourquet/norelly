use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::itip::{Method, PartStat, RawInvitation};
use norelly_domain::calendar::reply::RecordedResponse;
use norelly_domain::labels::LabelColor;
use norelly_domain::mailbox::{Correspondent, MailboxId, MailboxRole, Uid};
use norelly_domain::ports::{AccountRepository, MailStore, StoredMessage, SyncBatch};
use norelly_test_support::calendar_contracts::{
    FakeCalendarCodec, SAMPLE_INVITATION, sample_invitation,
};
use norelly_test_support::calendar_store_contracts::InMemoryCalendarStore;
use norelly_test_support::compose_contracts::InMemoryComposeStore;
use norelly_test_support::contracts::{InMemoryAccountRepository, sample_account};
use norelly_test_support::imip_contracts::FakeItipComposer;
use norelly_test_support::mail_contracts::{InMemoryMailStore, mailbox, sample_message, state};

use super::*;
use crate::calendar::invitations::ApplyReceivedInvitations;

const UID: &str = "revue@norelly.test";
const NOW: i64 = 1_796_117_400;

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn bob() -> Vec<EmailAddress> {
    vec![address("bob@example.org")]
}

fn uid(n: u32) -> Uid {
    Uid::new(n).unwrap_or_else(|| panic!("uid"))
}

fn texts(comment: &str) -> ReplyTexts<'static> {
    ReplyTexts {
        name: "Bob Durand",
        subject: "Accepté : Revue de projet",
        text: "Bob Durand a répondu à l'invitation.",
        comment: ReplyComment::new(comment).unwrap_or_else(|e| panic!("{e}")),
    }
}

/// Partie iCalendar du message écrit par le faux constructeur.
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

struct World {
    account: AccountId,
    mail: InMemoryMailStore,
    inbox: MailboxId,
    calendars: InMemoryCalendarStore,
    outbox: InMemoryComposeStore,
    codec: Arc<FakeCalendarCodec>,
}

impl World {
    async fn new() -> Self {
        Self::receiving(Method::Request).await
    }

    /// Le compte de Bob, dont le message 1 portera une invitation de
    /// méthode `method`.
    async fn receiving(method: Method) -> Self {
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
        let mut message: StoredMessage = sample_message(1, 1_001, false);
        message.meta.headers.from = vec![Correspondent::new("", "alice@example.com")];
        let mut plain: StoredMessage = sample_message(2, 1_002, false);
        plain.meta.headers.from = vec![Correspondent::new("", "alice@example.com")];
        mail.apply_sync(
            inbox,
            &SyncBatch {
                reset: false,
                removed: vec![],
                flag_changes: vec![],
                new: vec![message, plain],
                state: state(1, 1, 3),
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        Self {
            account,
            mail,
            inbox,
            calendars: InMemoryCalendarStore::default(),
            outbox: InMemoryComposeStore::default(),
            codec: Arc::new(FakeCalendarCodec::new(
                SAMPLE_INVITATION.as_bytes().to_vec(),
                DecodedCalendar {
                    tasks: Default::default(),
                    method: Some(method),
                    ..sample_invitation()
                },
            )),
        }
    }

    async fn primary(&self) -> CalendarId {
        self.calendars
            .create_calendar(
                &Calendar {
                    name: CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}")),
                    color: LabelColor::new(0x33, 0x66, 0xcc),
                    visible: true,
                    owner: CalendarOwner::Account(self.account),
                },
                true,
            )
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .id
    }

    /// Le message 1 porte l'invitation de méthode `method`.
    async fn invite(&self, method: Method) -> MessageId {
        let raw = RawInvitation::new(method, UID, SAMPLE_INVITATION.as_bytes().to_vec())
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            self.mail
                .record_invitation(self.inbox, uid(1), &raw)
                .await
                .unwrap_or_else(|e| panic!("{e}"))
        );
        self.mail
            .unapplied_invitations(self.account, 10)
            .await
            .unwrap_or_else(|e| panic!("{e}"))[0]
            .message
    }

    /// Applique les invitations reçues (l'invitation entre « en attente »
    /// dans l'agenda principal).
    async fn apply(&self) {
        ApplyReceivedInvitations {
            invitations: &self.mail,
            calendars: &self.calendars,
            codec: self.codec.clone(),
        }
        .execute(self.account, &bob())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    }

    async fn respond(
        &self,
        message: MessageId,
        response: Response,
        reply: Option<&ReplyTexts<'_>>,
    ) -> Result<Responded, RespondFailure> {
        RespondToInvitation {
            invitations: &self.mail,
            calendars: &self.calendars,
            decoder: self.codec.clone(),
            sender: SendItip {
                codec: &*self.codec,
                composer: &FakeItipComposer,
                outbox: &self.outbox,
            },
        }
        .execute(message, &bob(), response, reply, NOW)
        .await
    }

    async fn in_calendar(&self) -> Option<(CalendarId, CalendarObject)> {
        self.calendars
            .account_object(self.account, UID)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .map(|entry| (entry.calendar, entry.object))
    }

    async fn recorded(&self, message: MessageId) -> Option<RecordedResponse> {
        self.mail
            .invitation_response(message)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }

    async fn sent(&self) -> Vec<norelly_domain::ports::OutboxItem> {
        self.outbox
            .outbox(self.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }
}

use norelly_domain::calendar::object::CalendarObject;

fn own_partstat(object: &CalendarObject) -> Option<PartStat> {
    object.master().and_then(|e| e.invitation_state())
}

#[tokio::test]
async fn accepter_enregistre_la_reponse_et_l_envoie_a_l_organisateur() {
    let world = World::new().await;
    let primary = world.primary().await;
    let message = world.invite(Method::Request).await;
    world.apply().await;

    let responded = world
        .respond(message, Response::Accept, Some(&texts("Avec plaisir")))
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    let (calendar, object) = world
        .in_calendar()
        .await
        .unwrap_or_else(|| panic!("absent"));
    assert_eq!(calendar, primary);
    assert_eq!(own_partstat(&object), Some(PartStat::Accepted));

    let sent = world.sent().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(responded.queued, Some(sent[0].id));
    assert_eq!(sent[0].message.from, "bob@example.org");
    assert_eq!(sent[0].message.recipients, ["alice@example.com"]);
    assert_eq!(sent[0].subject, "Accepté : Revue de projet");
    let written = world
        .codec
        .decode(&calendar_of(&sent[0].message.raw))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(written.method, Some(Method::Reply));
    let event = written.objects[0]
        .master()
        .unwrap_or_else(|| panic!("série"));
    assert_eq!(event.input().attendees.len(), 1);
    assert_eq!(event.input().attendees[0].partstat, PartStat::Accepted);
    assert_eq!(event.input().comment, "Avec plaisir");
    assert_eq!(event.input().sequence, 1);
}

#[tokio::test]
async fn refuser_sans_envoyer_puis_changer_d_avis() {
    let world = World::new().await;
    world.primary().await;
    let message = world.invite(Method::Request).await;
    world.apply().await;

    let responded = world
        .respond(message, Response::Decline, None)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(responded.queued, None);
    assert!(world.sent().await.is_empty());
    // Refusée : l'événement quitte l'agenda, la réponse reste gardée avec
    // le message.
    assert!(world.in_calendar().await.is_none());
    assert_eq!(
        world.recorded(message).await.map(|r| r.response),
        Some(Response::Decline)
    );

    // On change d'avis : l'événement revient dans l'agenda, depuis
    // l'invitation du message.
    world
        .respond(message, Response::Tentative, Some(&texts("Finalement")))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let (_, object) = world
        .in_calendar()
        .await
        .unwrap_or_else(|| panic!("absent"));
    assert_eq!(own_partstat(&object), Some(PartStat::Tentative));
    assert_eq!(world.sent().await.len(), 1);
    assert_eq!(
        world.recorded(message).await,
        Some(RecordedResponse {
            response: Response::Tentative,
            comment: ReplyComment::new("Finalement").unwrap_or_else(|e| panic!("{e}")),
        })
    );
}

#[tokio::test]
async fn refuser_garde_le_commentaire_envoye_sans_agenda_principal() {
    let world = World::new().await;
    let message = world.invite(Method::Request).await;
    // Refuser n'ajoute rien à l'agenda : pas besoin d'agenda principal.
    world
        .respond(message, Response::Decline, Some(&texts("En congés")))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(world.in_calendar().await.is_none());
    assert_eq!(world.sent().await.len(), 1);
    assert_eq!(
        world.recorded(message).await,
        Some(RecordedResponse {
            response: Response::Decline,
            comment: ReplyComment::new("En congés").unwrap_or_else(|e| panic!("{e}")),
        })
    );
}

#[tokio::test]
async fn invitation_pas_encore_dans_l_agenda_ajoutee_a_la_reponse() {
    let world = World::new().await;
    let primary = world.primary().await;
    let message = world.invite(Method::Request).await;

    world
        .respond(message, Response::Accept, None)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let (calendar, object) = world
        .in_calendar()
        .await
        .unwrap_or_else(|| panic!("absent"));
    assert_eq!(calendar, primary);
    assert_eq!(own_partstat(&object), Some(PartStat::Accepted));
}

#[tokio::test]
async fn sans_agenda_principal_rien_n_est_fait() {
    let world = World::new().await;
    let message = world.invite(Method::Request).await;
    assert_eq!(
        world
            .respond(message, Response::Accept, Some(&texts("")))
            .await,
        Err(RespondFailure::NoPrimary)
    );
    assert!(world.sent().await.is_empty());
}

#[tokio::test]
async fn pas_de_reponse_sans_invitation_a_laquelle_repondre() {
    let world = World::receiving(Method::Cancel).await;
    world.primary().await;
    // Une annulation ne se répond pas.
    let message = world.invite(Method::Cancel).await;
    assert_eq!(
        world.respond(message, Response::Accept, None).await,
        Err(RespondFailure::Unavailable)
    );
    // Un message sans invitation.
    let plain = MessageId::new(message.get() + 1).unwrap_or_else(|| panic!("id"));
    assert_eq!(
        world.respond(plain, Response::Accept, None).await,
        Err(RespondFailure::Unavailable)
    );
    assert!(world.in_calendar().await.is_none());
    assert!(world.sent().await.is_empty());
}

#[tokio::test]
async fn l_utilisateur_absent_des_participants_ne_repond_pas() {
    let world = World::new().await;
    world.primary().await;
    let message = world.invite(Method::Request).await;
    let stranger = [address("carol@example.net")];
    let failed = RespondToInvitation {
        invitations: &world.mail,
        calendars: &world.calendars,
        decoder: world.codec.clone(),
        sender: SendItip {
            codec: &*world.codec,
            composer: &FakeItipComposer,
            outbox: &world.outbox,
        },
    }
    .execute(message, &stranger, Response::Accept, Some(&texts("")), NOW)
    .await;
    assert_eq!(failed, Err(RespondFailure::Unavailable));
    assert!(world.sent().await.is_empty());
}

/// Occurrences lues sur la semaine de l'invitation (2 juin 2025), et
/// événements trouvés par la recherche de son titre : ce que lisent les
/// vues, le planning, la recherche et les rappels.
async fn visible(world: &World) -> (usize, usize, usize) {
    use crate::calendar::ReadPeriod;
    use crate::calendar::search::SearchEvents;
    use norelly_domain::calendar::expansion::ExpansionRange;
    use norelly_domain::calendar::search::{EventQuery, EventSearchPageSize, EventSearchStart};
    use norelly_domain::calendar::time::{Instant, TimeZoneId};
    use norelly_test_support::calendar_contracts::FakeRecurrenceExpander;
    let zone = TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"));
    let start = Instant::saturating_from_unix_seconds(1_748_736_000); // 1er juin 2025
    let end = start
        .checked_add(7 * 86_400)
        .unwrap_or_else(|| panic!("fin"));
    let range = ExpansionRange::new(start, end).unwrap_or_else(|e| panic!("{e}"));
    let expander = FakeRecurrenceExpander::default();
    let period = ReadPeriod {
        query: &world.calendars,
        expander: &expander,
    }
    .execute(range, &zone)
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    let found = SearchEvents {
        index: &world.calendars,
        expander: &expander,
    }
    .execute(
        &EventQuery::parse("revue").unwrap_or_else(|e| panic!("{e}")),
        EventSearchStart::First(start),
        EventSearchPageSize::new(50),
        &zone,
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    // Les rappels partent des objets de la période (`objects_in`).
    let objects = world
        .calendars
        .objects_in(range)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    (
        period.occurrences.len(),
        found.period.occurrences.len(),
        objects.len(),
    )
}

#[tokio::test]
async fn refusee_absente_des_vues_de_la_recherche_et_des_rappels_puis_de_retour() {
    let world = World::new().await;
    world.primary().await;
    let message = world.invite(Method::Request).await;
    world.apply().await;
    assert_eq!(visible(&world).await, (1, 1, 1));

    world
        .respond(message, Response::Decline, None)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(visible(&world).await, (0, 0, 0));

    world
        .respond(message, Response::Accept, None)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(visible(&world).await, (1, 1, 1));
}

#[tokio::test]
async fn agenda_dont_le_serveur_envoie_les_reponses_aucun_mail() {
    let world = World::new().await;
    let online = norelly_test_support::calendar_scheduling_contracts::server_scheduled_calendar(
        &world.calendars,
        world.account,
        "bob@example.org",
    )
    .await;
    let message = world.invite(Method::Request).await;
    world.apply().await;

    let responded = world
        .respond(message, Response::Accept, Some(&texts("Avec plaisir")))
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    // La réponse est enregistrée dans l'agenda : le serveur la transmet à
    // l'organisateur, aucun mail ne part.
    let (calendar, object) = world
        .in_calendar()
        .await
        .unwrap_or_else(|| panic!("absent"));
    assert_eq!(calendar, online);
    assert_eq!(own_partstat(&object), Some(PartStat::Accepted));
    assert_eq!(responded.queued, None);
    assert!(world.sent().await.is_empty());
    assert_eq!(
        world.recorded(message).await.map(|r| r.response),
        Some(Response::Accept)
    );
}
