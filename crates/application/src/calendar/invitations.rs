//! Invitations reçues par mail (iTIP, RFC 5546 ; iMIP, RFC 6047).
//!
//! - à la synchronisation du corps d'un message, sa partie iCalendar est
//!   lue hors du runtime async, en temps borné ([`read_invitation`]), et
//!   liée au message ([`InvitationStore::record_invitation`]) ;
//! - ensuite, [`ApplyReceivedInvitations`] décide de l'effet de chaque
//!   invitation pas encore appliquée sur l'agenda du compte
//!   ([`effect_of`] : une invitation nouvelle y entre « en attente », une
//!   mise à jour ou une annulation de l'organisateur connu y est
//!   appliquée, son refus d'un autre horaire proposé y est retenu) ;
//!   une réponse d'un participant (`REPLY`) met à jour son état dans la
//!   réunion de l'organisateur ([`replied`]) ;
//! - à l'ouverture du message, [`ReadMessageInvitation`] prépare sa carte
//!   (événement, vérification de l'organisateur, réponse de l'utilisateur
//!   enregistrée dans l'agenda, état dans l'agenda, changements, action
//!   proposée, conflits) ;
//! - l'utilisateur suit l'action proposée : [`AddInvitationToCalendar`]
//!   ajoute l'événement absent, [`RemoveCancelledEvent`] retire
//!   l'événement annulé ; il y répond par `reply::RespondToInvitation`.
//!
//! Les règles sont dans `norelly_domain::calendar::itip` (`itip::updates`
//! pour les mises à jour et annulations, `itip::replies` pour les
//! réponses).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{CalendarId, CalendarOwner};
use norelly_domain::calendar::counter::ReceivedCounter;
use norelly_domain::calendar::event::Event;
use norelly_domain::calendar::expansion::{ExpansionRange, OccurrenceLimit, OccurrenceSource};
use norelly_domain::calendar::itip::replies::replied;
use norelly_domain::calendar::itip::updates::{
    InvitationReview, Proposal, Removal, history_to_read, needs_history, removal, review,
};
use norelly_domain::calendar::itip::{
    Attendee, InvitationEffect, ItipMessage, MAX_INVITATIONS_PER_PASS, Method, OrganizerCheck,
    RawInvitation, Reception, Slot, check_organizer, conflicts, effect_of, main_event,
    received_object,
};
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::calendar::object::{CalendarObject, SPAN_MARGIN_DAYS};
use norelly_domain::calendar::reply::{RecordedResponse, own_response, proposal_after_response};
use norelly_domain::calendar::time::{SECONDS_PER_DAY, TimeZoneId};
use norelly_domain::fetch_policy::MimePart;
use norelly_domain::mailbox::{Correspondent, MailboxRole};
use norelly_domain::ports::{
    AccountRepository, CalendarCodec, CalendarEntry, CalendarPartExtractor, CalendarQuery,
    CalendarStore, CalendarStoreError, CounterDecisionStore, FetchedBody, InvitationResponseStore,
    InvitationStore, MessageId, MessageInvitation, RecurrenceExpander, StoreError,
};
use norelly_domain::sender_auth::SenderAuth;

use super::counter::{CounterFailure, load_counter};
use super::{CalendarFailure, ReadPeriod, off_runtime};

/// Délai maximal de la lecture de l'invitation d'un corps (message
/// hostile) ; au-delà, le message est gardé comme un mail ordinaire.
pub const INVITATION_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// Autres invitations d'un même événement lues au plus (versions
/// précédentes, copies) : relues par le traducteur dans la limite de
/// `MAX_HISTORY_BYTES` octets cumulés (`history_to_read`).
const HISTORY_LIMIT: usize = 10;

/// Conflits au plus montrés sur la carte d'une invitation.
pub const MAX_SHOWN_CONFLICTS: usize = 5;

/// Lecture de l'invitation d'un corps : sa partie iCalendar, lue par le
/// traducteur.
#[derive(Clone)]
pub struct InvitationReader {
    pub parts: Arc<dyn CalendarPartExtractor>,
    pub codec: Arc<dyn CalendarCodec>,
}

impl fmt::Debug for InvitationReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InvitationReader")
            .field("parts", &self.parts)
            .finish_non_exhaustive()
    }
}

impl InvitationReader {
    /// Invitation portée par le corps : une partie iCalendar avec une
    /// méthode iTIP et un seul événement ; `None` sinon (simple pièce
    /// jointe `.ics`, contenu illisible ou démesuré). Calcul synchrone.
    #[must_use]
    pub fn read(&self, body: &FetchedBody, structure: Option<&MimePart>) -> Option<RawInvitation> {
        let bytes = self.parts.calendar_part(body, structure)?;
        let message = ItipMessage::new(self.codec.decode(&bytes).ok()?).ok()?;
        RawInvitation::new(message.method(), message.uid(), bytes).ok()
    }

    /// L'invitation `raw` relue en message iTIP ; `None` si elle est
    /// devenue illisible.
    #[must_use]
    pub fn decode(codec: &dyn CalendarCodec, raw: &RawInvitation) -> Option<ItipMessage> {
        ItipMessage::new(codec.decode(raw.icalendar()).ok()?).ok()
    }
}

/// [`InvitationReader::read`] hors du runtime async, en au plus
/// `timeout` (`None` au-delà).
pub async fn read_invitation(
    reader: &InvitationReader,
    body: &FetchedBody,
    structure: Option<&MimePart>,
    timeout: Duration,
) -> Option<RawInvitation> {
    let reader = reader.clone();
    let body = body.clone();
    let structure = structure.cloned();
    let task = tokio::task::spawn_blocking(move || reader.read(&body, structure.as_ref()));
    match tokio::time::timeout(timeout, task).await {
        Ok(Ok(found)) => found,
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "lecture de l'invitation interrompue");
            None
        }
        Err(_) => {
            tracing::warn!("lecture de l'invitation trop longue : message gardé ordinaire");
            None
        }
    }
}

/// Relit l'invitation hors du runtime async, en au plus
/// [`INVITATION_READ_TIMEOUT`] (`None` au-delà, comme une invitation
/// devenue illisible).
pub(crate) async fn decode_off_runtime(
    codec: &Arc<dyn CalendarCodec>,
    raw: &RawInvitation,
) -> Result<Option<ItipMessage>, StoreError> {
    decode_within(codec, raw, INVITATION_READ_TIMEOUT).await
}

/// Relit l'invitation hors du runtime async, en au plus `timeout`.
async fn decode_within(
    codec: &Arc<dyn CalendarCodec>,
    raw: &RawInvitation,
    timeout: Duration,
) -> Result<Option<ItipMessage>, StoreError> {
    let codec = Arc::clone(codec);
    let raw = raw.clone();
    let task = tokio::task::spawn_blocking(move || InvitationReader::decode(&*codec, &raw));
    match tokio::time::timeout(timeout, task).await {
        Ok(read) => {
            read.map_err(|e| StoreError(format!("lecture de l'invitation interrompue : {e}")))
        }
        Err(_) => {
            tracing::warn!("relecture de l'invitation trop longue : ignorée");
            Ok(None)
        }
    }
}

/// Les autres invitations reçues par le compte `account` pour l'événement
/// de `message` (au plus [`HISTORY_LIMIT`]), sauf celle du message
/// `except`, qui comptent pour en décider ([`history_to_read`] : coût
/// borné) ; celles devenues illisibles sont écartées.
async fn history<I: InvitationStore>(
    invitations: &I,
    codec: &Arc<dyn CalendarCodec>,
    account: AccountId,
    message: &ItipMessage,
    except: MessageId,
) -> Result<Vec<ItipMessage>, StoreError> {
    if !needs_history(message.method()) {
        return Ok(Vec::new());
    }
    let others: Vec<RawInvitation> = invitations
        .uid_invitations(account, message.uid(), HISTORY_LIMIT)
        .await?
        .into_iter()
        .filter(|item| item.message != except)
        .map(|item| item.invitation)
        .collect();
    let mut found = Vec::new();
    for raw in history_to_read(message.method(), &others) {
        if let Some(other) = decode_off_runtime(codec, raw).await? {
            found.push(other);
        }
    }
    Ok(found)
}

/// Vérification de l'organisateur de `message`, reçu dans `item`.
fn organizer_check(message: &ItipMessage, item: &MessageInvitation) -> OrganizerCheck {
    check_organizer(
        message
            .main_event()
            .and_then(|e| e.input().organizer.as_ref()),
        &item.from,
        item.sender_auth,
    )
}

/// Cas d'usage : applique à l'agenda du compte les invitations reçues
/// pas encore appliquées (à lancer après chaque synchronisation, hors de
/// la boucle qui relaie ses événements : voir `crate::passes`).
pub struct ApplyReceivedInvitations<'a, I, S> {
    pub invitations: &'a I,
    pub calendars: &'a S,
    pub codec: Arc<dyn CalendarCodec>,
}

impl<I, S> fmt::Debug for ApplyReceivedInvitations<'_, I, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApplyReceivedInvitations")
            .finish_non_exhaustive()
    }
}

impl<I: InvitationStore, S: CalendarStore + CalendarQuery> ApplyReceivedInvitations<'_, I, S> {
    /// Applique au plus [`MAX_INVITATIONS_PER_PASS`] invitations du
    /// compte `account`, d'adresses `own`, les suivantes attendant la
    /// passe d'après ; renvoie le nombre d'événements ajoutés à l'agenda
    /// ou modifiés. Sans agenda principal du compte, les invitations
    /// restent à appliquer.
    pub async fn execute(
        &self,
        account: AccountId,
        own: &[EmailAddress],
    ) -> Result<usize, CalendarFailure> {
        let mut added = 0;
        let pending = self
            .invitations
            .unapplied_invitations(account, MAX_INVITATIONS_PER_PASS)
            .await?;
        for item in pending {
            if let Some(message) = decode_off_runtime(&self.codec, &item.invitation).await? {
                let link = item
                    .message_id
                    .as_deref()
                    .and_then(|id| MailLink::new(account, id).ok());
                let delivery = Delivery {
                    from: &item.from,
                    auth: item.sender_auth,
                    link: link.as_ref(),
                    mailbox: item.mailbox_role,
                };
                let earlier = if message.method() != Method::Reply
                    && self
                        .calendars
                        .account_object(account, message.uid())
                        .await?
                        .is_none()
                {
                    history(
                        self.invitations,
                        &self.codec,
                        account,
                        &message,
                        item.message,
                    )
                    .await?
                } else {
                    Vec::new()
                };
                match apply_itip(self.calendars, account, own, &message, &delivery, &earlier)
                    .await?
                {
                    Applied::Changed => added += 1,
                    Applied::Unchanged => {}
                    // Sans agenda principal, l'invitation reste à appliquer.
                    Applied::NoPrimary => return Ok(added),
                }
            }
            self.invitations
                .mark_invitation_applied(item.message)
                .await?;
        }
        Ok(added)
    }
}

/// Conditions de réception d'un message iTIP : expéditeurs et leur
/// authentification, mail d'origine, rôle de la boîte où il est rangé.
#[derive(Debug, Clone, Copy)]
pub(super) struct Delivery<'a> {
    pub from: &'a [Correspondent],
    pub auth: SenderAuth,
    pub link: Option<&'a MailLink>,
    pub mailbox: MailboxRole,
}

/// Effet d'un message iTIP appliqué à l'agenda du compte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Applied {
    /// Un événement a été ajouté ou modifié.
    Changed,
    /// Rien à faire.
    Unchanged,
    /// L'événement serait ajouté, mais le compte n'a pas d'agenda
    /// principal : le message reste à appliquer.
    NoPrimary,
}

/// Applique le message iTIP `message` reçu par le compte `account`,
/// d'adresses `own`, dans les conditions `delivery` (`history` : autres
/// versions reçues de l'événement) : une réponse d'un participant met à
/// jour la réunion que le compte organise ([`replied`]) ; une invitation,
/// une mise à jour ou une annulation, l'agenda du compte ([`effect_of`]).
/// Même chemin pour une invitation reçue par mail et pour un message
/// déposé par le serveur de l'agenda en ligne.
pub(super) async fn apply_itip<S: CalendarStore + CalendarQuery>(
    calendars: &S,
    account: AccountId,
    own: &[EmailAddress],
    message: &ItipMessage,
    delivery: &Delivery<'_>,
    history: &[ItipMessage],
) -> Result<Applied, CalendarFailure> {
    if message.method() == Method::Reply {
        // Réunion organisée par le compte, où qu'elle soit rangée.
        let existing = organized_object(calendars, account, message.uid()).await?;
        if let Some(entry) = existing
            && let Some(updated) =
                replied(&entry.object, message, own, delivery.from, delivery.auth)
        {
            return replace(calendars, entry.calendar, &updated).await;
        }
        return Ok(Applied::Unchanged);
    }
    let existing = calendars.account_object(account, message.uid()).await?;
    let organizer = check_organizer(
        message
            .main_event()
            .and_then(|e| e.input().organizer.as_ref()),
        delivery.from,
        delivery.auth,
    );
    let effect = effect_of(
        message,
        existing.as_ref().map(|e| &e.object),
        &Reception {
            own,
            link: delivery.link,
            mailbox: delivery.mailbox,
            organizer,
            history,
        },
    );
    match (effect, existing) {
        (InvitationEffect::Add(object), _) => {
            let Some(primary) = primary_calendar(calendars, account).await? else {
                return Ok(Applied::NoPrimary);
            };
            match calendars.create_object(primary, &object).await {
                Ok(()) => Ok(Applied::Changed),
                Err(CalendarStoreError::DuplicateUid) => Ok(Applied::Unchanged),
                Err(e) => Err(e.into()),
            }
        }
        (InvitationEffect::Replace(object), Some(entry)) => {
            replace(calendars, entry.calendar, &object).await
        }
        _ => Ok(Applied::Unchanged),
    }
}

/// Remplace l'objet de `calendar` ; retiré de l'agenda entre-temps : rien.
async fn replace<S: CalendarStore>(
    calendars: &S,
    calendar: CalendarId,
    object: &CalendarObject,
) -> Result<Applied, CalendarFailure> {
    match calendars.replace_object(calendar, object).await {
        Ok(()) => Ok(Applied::Changed),
        Err(CalendarStoreError::UnknownObject) => Ok(Applied::Unchanged),
        Err(e) => Err(e.into()),
    }
}

/// Réunion `uid` dont le compte `account` peut être l'organisateur : dans
/// ses agendas d'abord ([`CalendarQuery::account_object`]), sinon dans
/// ceux de cet ordinateur, d'où ses invitations partent aussi (le compte
/// qui les envoie est alors choisi dans le dialogue). Que le compte
/// organise vraiment la réunion est vérifié par le domaine ensuite
/// (`replied`, `review_counter`).
pub(super) async fn organized_object<Q: CalendarQuery>(
    calendars: &Q,
    account: AccountId,
    uid: &str,
) -> Result<Option<CalendarEntry>, StoreError> {
    if let Some(entry) = calendars.account_object(account, uid).await? {
        return Ok(Some(entry));
    }
    let local: Vec<CalendarId> = calendars
        .calendars()
        .await?
        .into_iter()
        .filter(|summary| summary.stored.calendar.owner == CalendarOwner::ThisComputer)
        .map(|summary| summary.stored.id)
        .collect();
    for calendar in local {
        if let Some(object) = calendars.object(calendar, uid).await? {
            return Ok(Some(CalendarEntry { calendar, object }));
        }
    }
    Ok(None)
}

/// L'agenda principal du compte `account`, s'il en a un.
pub(super) async fn primary_calendar<Q: CalendarQuery>(
    calendars: &Q,
    account: AccountId,
) -> Result<Option<CalendarId>, StoreError> {
    Ok(calendars
        .calendars()
        .await?
        .into_iter()
        .find(|s| s.stored.primary && s.stored.calendar.owner == CalendarOwner::Account(account))
        .map(|s| s.stored.id))
}

/// Un événement de l'agenda en conflit avec l'invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationConflict {
    pub entry: CalendarEntry,
    /// Titre de l'occurrence en conflit.
    pub title: String,
    pub slot: Slot,
}

/// Carte de l'invitation d'un message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationCard {
    pub account: AccountId,
    pub message: ItipMessage,
    /// Confiance dans l'organisateur, d'après l'expéditeur du message.
    pub organizer: OrganizerCheck,
    /// L'utilisateur parmi les participants, s'il y figure, avec sa
    /// réponse ([`own_response`] : celle de l'agenda, sinon celle gardée
    /// avec le message, sinon celle de l'invitation).
    pub own: Option<Attendee>,
    /// Réponse de l'utilisateur gardée avec le message, et commentaire
    /// envoyé avec elle.
    pub recorded: Option<RecordedResponse>,
    /// L'événement de même `UID` dans l'agenda du compte, s'il y est.
    pub in_calendar: Option<CalendarEntry>,
    /// Créneau de la première occurrence de l'invitation ; `None` si elle
    /// n'a pu être calculée (fuseau inconnu, série refusée).
    pub slot: Option<Slot>,
    /// Autres événements de l'agenda sur ce créneau (au plus
    /// [`MAX_SHOWN_CONFLICTS`]).
    pub conflicts: Vec<InvitationConflict>,
    /// L'invitation au regard de l'agenda : version, changements depuis
    /// la précédente, action proposée.
    pub review: InvitationReview,
    /// Proposition d'un autre horaire reçue par l'organisateur, d'un
    /// participant connu (méthode `COUNTER`) ; l'horaire proposé est
    /// `slot`.
    pub counter: Option<CounterView>,
}

/// Proposition d'horaire d'une carte, avec l'horaire actuel de la réunion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterView {
    pub counter: ReceivedCounter,
    /// Créneau actuel de la réunion ; `None` s'il n'a pu être calculé.
    pub current: Option<Slot>,
}

/// Cas d'usage : carte de l'invitation portée par un message.
pub struct ReadMessageInvitation<'a, I, A, Q, X> {
    pub invitations: &'a I,
    pub accounts: &'a A,
    pub query: &'a Q,
    pub expander: &'a X,
    pub codec: Arc<dyn CalendarCodec>,
}

impl<I, A, Q, X> fmt::Debug for ReadMessageInvitation<'_, I, A, Q, X> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadMessageInvitation")
            .finish_non_exhaustive()
    }
}

impl<I, A, Q, X> ReadMessageInvitation<'_, I, A, Q, X>
where
    I: InvitationStore + CounterDecisionStore + InvitationResponseStore,
    A: AccountRepository,
    Q: CalendarQuery,
    X: RecurrenceExpander + Clone + 'static,
{
    /// Carte de l'invitation du message `message` ; `None` s'il n'en porte
    /// pas (ou si elle est devenue illisible). Une date seule et une heure
    /// flottante sont lues dans `floating_zone` (le fuseau de
    /// l'utilisateur).
    pub async fn execute(
        &self,
        message: MessageId,
        floating_zone: &TimeZoneId,
    ) -> Result<Option<InvitationCard>, CalendarFailure> {
        let Some(item) = self.invitations.message_invitation(message).await? else {
            return Ok(None);
        };
        let Some(itip) = decode_off_runtime(&self.codec, &item.invitation).await? else {
            return Ok(None);
        };
        let own_addresses: Vec<EmailAddress> = self
            .accounts
            .get(item.account)
            .await?
            .map(|account| vec![account.address().clone()])
            .unwrap_or_default();
        let Some(main) = itip.main_event() else {
            return Ok(None);
        };
        let organizer = check_organizer(
            main.input().organizer.as_ref(),
            &item.from,
            item.sender_auth,
        );
        let in_calendar = self.query.account_object(item.account, itip.uid()).await?;
        let others = history(
            self.invitations,
            &self.codec,
            item.account,
            &itip,
            item.message,
        )
        .await?;
        let recorded = self.invitations.invitation_response(message).await?;
        let mut review = review(
            &itip,
            in_calendar.as_ref().map(|e| &e.object),
            organizer,
            &others,
            &own_addresses,
        );
        review.proposal =
            proposal_after_response(review.proposal, recorded.as_ref().map(|r| r.response));
        let own = own_response(
            itip.object(),
            in_calendar.as_ref().map(|e| &e.object),
            recorded.as_ref().map(|r| r.response),
            &own_addresses,
        );
        let slot = self.first_slot(itip.object(), floating_zone).await?;
        let conflicts = match slot {
            Some(slot) => self.conflicts(itip.uid(), slot, floating_zone).await?,
            None => Vec::new(),
        };
        let counter = self.counter(message, floating_zone).await?;
        Ok(Some(InvitationCard {
            account: item.account,
            message: itip,
            organizer,
            own,
            recorded,
            in_calendar,
            slot,
            conflicts,
            review,
            counter,
        }))
    }

    /// Proposition d'horaire du message, d'un participant connu d'une
    /// réunion que le compte organise, avec l'horaire actuel de celle-ci.
    async fn counter(
        &self,
        message: MessageId,
        floating_zone: &TimeZoneId,
    ) -> Result<Option<CounterView>, CalendarFailure> {
        let loaded = load_counter(
            self.invitations,
            self.accounts,
            self.query,
            &self.codec,
            message,
        )
        .await
        .map_err(|e| match e {
            CounterFailure::Store(e) => CalendarFailure::Store(e),
            other => CalendarFailure::Store(StoreError(other.to_string()).into()),
        })?;
        let Some(Ok(loaded)) = loaded else {
            return Ok(None);
        };
        let current = self
            .first_slot(&loaded.meeting.object, floating_zone)
            .await?;
        Ok(Some(CounterView {
            counter: loaded.counter,
            current,
        }))
    }

    /// Créneau de la première occurrence de `object`.
    async fn first_slot(
        &self,
        object: &CalendarObject,
        floating_zone: &TimeZoneId,
    ) -> Result<Option<Slot>, StoreError> {
        // La plage possible commence au plus tôt SPAN_MARGIN_DAYS jours
        // avant le premier début (heures murales lues en UTC) : la
        // première occurrence tombe dans la semaine qui suit.
        let span = object.span();
        let Some(end) = span
            .start
            .checked_add((2 * SPAN_MARGIN_DAYS + 1) * SECONDS_PER_DAY)
        else {
            return Ok(None);
        };
        let Ok(range) = ExpansionRange::new(span.start, end) else {
            return Ok(None);
        };
        let object = object.clone();
        let zone = floating_zone.clone();
        let expansion = off_runtime(self.expander, move |expander| {
            expander
                .expand(&object, range, OccurrenceLimit::new(1)?, &zone)
                .ok()
        })
        .await?;
        Ok(expansion
            .and_then(|e| e.occurrences.into_iter().next())
            .map(|o| Slot {
                start: o.start,
                end: o.end,
            }))
    }

    /// Occurrences des agendas affichés qui occupent le créneau `slot`.
    async fn conflicts(
        &self,
        uid: &str,
        slot: Slot,
        floating_zone: &TimeZoneId,
    ) -> Result<Vec<InvitationConflict>, StoreError> {
        let end = if slot.end > slot.start {
            slot.end
        } else {
            match slot.start.checked_add(60) {
                Some(end) => end,
                None => return Ok(Vec::new()),
            }
        };
        let Ok(range) = ExpansionRange::new(slot.start, end) else {
            return Ok(Vec::new());
        };
        let period = ReadPeriod {
            query: self.query,
            expander: self.expander,
        }
        .execute(range, floating_zone)
        .await?;
        let mut found = Vec::new();
        for item in &period.occurrences {
            let Some(entry) = period.objects.get(item.object) else {
                continue;
            };
            let Some(event) = event_of(&entry.object, item.occurrence.source) else {
                continue;
            };
            let other = Slot {
                start: item.occurrence.start,
                end: item.occurrence.end,
            };
            if conflicts(uid, slot, event, other) {
                found.push(InvitationConflict {
                    entry: entry.clone(),
                    title: event.input().title.clone(),
                    slot: other,
                });
                if found.len() == MAX_SHOWN_CONFLICTS {
                    break;
                }
            }
        }
        Ok(found)
    }
}

/// Échec d'une action proposée sur la carte d'une invitation, sans effet.
#[derive(Debug, thiserror::Error)]
pub enum InvitationActionFailure {
    /// Le message ne porte pas (ou plus) d'invitation lisible.
    #[error("invitation inconnue")]
    NotFound,
    /// L'action n'est pas (ou plus) proposée pour cette invitation.
    #[error("action non proposée")]
    NotProposed,
    /// Le compte n'a pas d'agenda principal.
    #[error("agenda principal absent")]
    NoPrimaryCalendar,
    #[error(transparent)]
    Calendar(#[from] CalendarFailure),
}

impl From<StoreError> for InvitationActionFailure {
    fn from(error: StoreError) -> Self {
        Self::Calendar(error.into())
    }
}

impl From<CalendarStoreError> for InvitationActionFailure {
    fn from(error: CalendarStoreError) -> Self {
        Self::Calendar(error.into())
    }
}

/// Invitation d'un message relue au regard de l'agenda, pour décider
/// d'une action.
struct Situation {
    item: MessageInvitation,
    message: ItipMessage,
    own: Vec<EmailAddress>,
    existing: Option<CalendarEntry>,
    review: InvitationReview,
}

/// L'invitation du message `message` au regard de l'agenda de son
/// compte (`NotFound` s'il n'en porte pas de lisible).
async fn situation<I, A, Q>(
    invitations: &I,
    accounts: &A,
    query: &Q,
    codec: &Arc<dyn CalendarCodec>,
    message: MessageId,
) -> Result<Situation, InvitationActionFailure>
where
    I: InvitationStore + InvitationResponseStore,
    A: AccountRepository,
    Q: CalendarQuery,
{
    let item = invitations
        .message_invitation(message)
        .await?
        .ok_or(InvitationActionFailure::NotFound)?;
    let itip = decode_off_runtime(codec, &item.invitation)
        .await?
        .ok_or(InvitationActionFailure::NotFound)?;
    let own: Vec<EmailAddress> = accounts
        .get(item.account)
        .await
        .map_err(CalendarFailure::from)?
        .map(|account| vec![account.address().clone()])
        .unwrap_or_default();
    let existing = query.account_object(item.account, itip.uid()).await?;
    let others = history(invitations, codec, item.account, &itip, item.message).await?;
    let recorded = invitations.invitation_response(message).await?;
    let mut review = review(
        &itip,
        existing.as_ref().map(|e| &e.object),
        organizer_check(&itip, &item),
        &others,
        &own,
    );
    review.proposal =
        proposal_after_response(review.proposal, recorded.as_ref().map(|r| r.response));
    Ok(Situation {
        item,
        message: itip,
        own,
        existing,
        review,
    })
}

/// Cas d'usage : ajoute à l'agenda principal du compte l'événement d'une
/// invitation qui n'y est pas (ou plus), quand la carte le propose.
pub struct AddInvitationToCalendar<'a, I, A, S> {
    pub invitations: &'a I,
    pub accounts: &'a A,
    pub calendars: &'a S,
    pub codec: Arc<dyn CalendarCodec>,
}

impl<I, A, S> fmt::Debug for AddInvitationToCalendar<'_, I, A, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AddInvitationToCalendar")
            .finish_non_exhaustive()
    }
}

impl<I, A, S> AddInvitationToCalendar<'_, I, A, S>
where
    I: InvitationStore + InvitationResponseStore,
    A: AccountRepository,
    S: CalendarStore + CalendarQuery,
{
    /// Ajoute l'événement de l'invitation du message `message`, en
    /// attente de réponse et lié au message ; rend l'agenda où il entre.
    pub async fn execute(&self, message: MessageId) -> Result<CalendarId, InvitationActionFailure> {
        let found = situation(
            self.invitations,
            self.accounts,
            self.calendars,
            &self.codec,
            message,
        )
        .await?;
        if found.review.proposal != Proposal::AddToCalendar {
            return Err(InvitationActionFailure::NotProposed);
        }
        let account = found.item.account;
        let link = found
            .item
            .message_id
            .as_deref()
            .and_then(|id| MailLink::new(account, id).ok());
        let object = received_object(found.message.object(), &found.own, link.as_ref())
            .ok_or(InvitationActionFailure::NotProposed)?;
        let primary = primary_calendar(self.calendars, account)
            .await?
            .ok_or(InvitationActionFailure::NoPrimaryCalendar)?;
        match self.calendars.create_object(primary, &object).await {
            Ok(()) => Ok(primary),
            Err(CalendarStoreError::DuplicateUid) => Err(InvitationActionFailure::NotProposed),
            Err(e) => Err(e.into()),
        }
    }
}

/// Cas d'usage : retire de l'agenda l'événement (ou les occurrences)
/// qu'annule une invitation, quand la carte le propose.
pub struct RemoveCancelledEvent<'a, I, A, S> {
    pub invitations: &'a I,
    pub accounts: &'a A,
    pub calendars: &'a S,
    pub codec: Arc<dyn CalendarCodec>,
}

impl<I, A, S> fmt::Debug for RemoveCancelledEvent<'_, I, A, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoveCancelledEvent")
            .finish_non_exhaustive()
    }
}

impl<I, A, S> RemoveCancelledEvent<'_, I, A, S>
where
    I: InvitationStore + InvitationResponseStore,
    A: AccountRepository,
    S: CalendarStore + CalendarQuery,
{
    /// Retire ce qu'annule l'invitation du message `message` ; renvoie
    /// l'agenda modifié.
    pub async fn execute(&self, message: MessageId) -> Result<CalendarId, InvitationActionFailure> {
        let found = situation(
            self.invitations,
            self.accounts,
            self.calendars,
            &self.codec,
            message,
        )
        .await?;
        let (Proposal::RemoveFromCalendar, Some(entry)) = (found.review.proposal, found.existing)
        else {
            return Err(InvitationActionFailure::NotProposed);
        };
        match removal(&entry.object, &found.message) {
            Removal::Delete => {
                if !self
                    .calendars
                    .delete_object(entry.calendar, found.message.uid())
                    .await?
                {
                    return Err(InvitationActionFailure::NotProposed);
                }
            }
            Removal::Replace(rest) => self.calendars.replace_object(entry.calendar, &rest).await?,
            Removal::Nothing => return Err(InvitationActionFailure::NotProposed),
        }
        Ok(entry.calendar)
    }
}

/// Événement qui porte une occurrence : la série, ou l'occurrence
/// modifiée qui la remplace.
fn event_of(object: &CalendarObject, source: OccurrenceSource) -> Option<&Event> {
    match source {
        OccurrenceSource::Master => object.master(),
        OccurrenceSource::Override(rank) => object.overrides().get(rank),
    }
    .or_else(|| main_event(object))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod reply_tests;
