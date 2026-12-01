//! Invitations reçues par mail (iTIP, RFC 5546 ; iMIP, RFC 6047).
//!
//! - à la synchronisation du corps d'un message, sa partie iCalendar est
//!   lue hors du runtime async, en temps borné ([`read_invitation`]), et
//!   liée au message ([`InvitationStore::record_invitation`]) ;
//! - ensuite, [`ApplyReceivedInvitations`] décide de l'effet de chaque
//!   invitation pas encore appliquée sur l'agenda du compte
//!   ([`effect_of`] : une invitation nouvelle y entre « en attente ») ;
//! - à l'ouverture du message, [`ReadMessageInvitation`] prépare sa carte
//!   (événement, vérification de l'organisateur, réponse de l'utilisateur,
//!   état dans l'agenda, conflits).
//!
//! Les règles sont dans `norelly_domain::calendar::itip`. Le traitement
//! d'une autre méthode à la synchronisation (mise à jour, annulation,
//! réponse) s'ajoute dans [`effect_of`] et son application ici.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::CalendarOwner;
use norelly_domain::calendar::event::Event;
use norelly_domain::calendar::expansion::{ExpansionRange, OccurrenceLimit, OccurrenceSource};
use norelly_domain::calendar::itip::{
    Attendee, InvitationEffect, ItipMessage, OrganizerCheck, RawInvitation, Slot, check_organizer,
    conflicts, effect_of, main_event, own_attendee,
};
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::calendar::object::{CalendarObject, SPAN_MARGIN_DAYS};
use norelly_domain::calendar::time::{SECONDS_PER_DAY, TimeZoneId};
use norelly_domain::fetch_policy::MimePart;
use norelly_domain::ports::{
    AccountRepository, CalendarCodec, CalendarEntry, CalendarPartExtractor, CalendarQuery,
    CalendarStore, CalendarStoreError, FetchedBody, InvitationStore, MessageId, RecurrenceExpander,
    StoreError,
};

use super::{CalendarFailure, ReadPeriod, off_runtime};

/// Délai maximal de la lecture de l'invitation d'un corps (message
/// hostile) ; au-delà, le message est gardé comme un mail ordinaire.
pub const INVITATION_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// Invitations appliquées par lot.
const APPLY_BATCH: usize = 50;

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

/// Relit l'invitation hors du runtime async.
async fn decode_off_runtime(
    codec: &Arc<dyn CalendarCodec>,
    raw: &RawInvitation,
) -> Result<Option<ItipMessage>, StoreError> {
    let codec = Arc::clone(codec);
    let raw = raw.clone();
    tokio::task::spawn_blocking(move || InvitationReader::decode(&*codec, &raw))
        .await
        .map_err(|e| StoreError(format!("lecture de l'invitation interrompue : {e}")))
}

/// Cas d'usage : applique à l'agenda du compte les invitations reçues
/// pas encore appliquées (à lancer après chaque synchronisation).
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
    /// Applique les invitations du compte `account`, d'adresses `own` ;
    /// renvoie le nombre d'événements ajoutés à l'agenda. Sans agenda
    /// principal du compte, les invitations restent à appliquer.
    pub async fn execute(
        &self,
        account: AccountId,
        own: &[EmailAddress],
    ) -> Result<usize, CalendarFailure> {
        let mut added = 0;
        loop {
            let pending = self
                .invitations
                .unapplied_invitations(account, APPLY_BATCH)
                .await?;
            if pending.is_empty() {
                return Ok(added);
            }
            for item in pending {
                if let Some(message) = decode_off_runtime(&self.codec, &item.invitation).await? {
                    let existing = self
                        .calendars
                        .account_object(account, message.uid())
                        .await?;
                    let link = item
                        .message_id
                        .as_deref()
                        .and_then(|id| MailLink::new(account, id).ok());
                    let effect = effect_of(
                        &message,
                        existing.as_ref().map(|e| &e.object),
                        own,
                        link.as_ref(),
                    );
                    if let InvitationEffect::Add(object) = effect {
                        let Some(primary) = self.primary(account).await? else {
                            return Ok(added);
                        };
                        match self.calendars.create_object(primary, &object).await {
                            Ok(()) => added += 1,
                            Err(CalendarStoreError::DuplicateUid) => {}
                            Err(e) => return Err(e.into()),
                        }
                    }
                }
                self.invitations
                    .mark_invitation_applied(item.message)
                    .await?;
            }
        }
    }

    async fn primary(
        &self,
        account: AccountId,
    ) -> Result<Option<norelly_domain::calendar::agenda::CalendarId>, StoreError> {
        Ok(self
            .calendars
            .calendars()
            .await?
            .into_iter()
            .find(|s| {
                s.stored.primary && s.stored.calendar.owner == CalendarOwner::Account(account)
            })
            .map(|s| s.stored.id))
    }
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
    /// L'utilisateur parmi les participants, s'il y figure.
    pub own: Option<Attendee>,
    /// L'événement de même `UID` dans l'agenda du compte, s'il y est.
    pub in_calendar: Option<CalendarEntry>,
    /// Créneau de la première occurrence de l'invitation ; `None` si elle
    /// n'a pu être calculée (fuseau inconnu, série refusée).
    pub slot: Option<Slot>,
    /// Autres événements de l'agenda sur ce créneau (au plus
    /// [`MAX_SHOWN_CONFLICTS`]).
    pub conflicts: Vec<InvitationConflict>,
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
    I: InvitationStore,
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
        let own = own_attendee(&main.input().attendees, &own_addresses).cloned();
        let in_calendar = self.query.account_object(item.account, itip.uid()).await?;
        let slot = self.first_slot(itip.object(), floating_zone).await?;
        let conflicts = match slot {
            Some(slot) => self.conflicts(itip.uid(), slot, floating_zone).await?,
            None => Vec::new(),
        };
        Ok(Some(InvitationCard {
            account: item.account,
            message: itip,
            organizer,
            own,
            in_calendar,
            slot,
            conflicts,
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
