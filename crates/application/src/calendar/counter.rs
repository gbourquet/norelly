//! Proposition d'un autre horaire reçue par l'organisateur d'une réunion
//! (iTIP `COUNTER`, RFC 5546 § 3.2.7) : l'accepter déplace la réunion et
//! envoie la mise à jour (`REQUEST`, `SEQUENCE` incrémentée) à tous les
//! participants, par mail, ou par le serveur de son agenda s'il l'envoie
//! lui-même ; la refuser envoie le refus (`DECLINECOUNTER`) au
//! participant qui l'a faite. La suite donnée est gardée avec le message
//! ([`CounterDecisionStore`]) : une proposition se traite une fois.
//!
//! Les règles (participant connu, organisateur, état de la proposition,
//! réunion déplacée) sont dans `norelly_domain::calendar::counter` ; les
//! messages sortants passent par le compositeur iTIP générique
//! ([`SendItip`]). Le sujet et le texte lisible des messages sont écrits
//! par l'interface, dans la langue de l'utilisateur (ADR-011).

use std::fmt;
use std::sync::Arc;

use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::counter::{
    CounterDecision, CounterError, CounterRefusal, ReceivedCounter, accepted_counter,
    ensure_pending, review_counter,
};
use norelly_domain::calendar::imip::ItipMail;
use norelly_domain::calendar::itip::{Method, main_event};
use norelly_domain::calendar::notices::update_request;
use norelly_domain::calendar::remote::scheduling::{InvitationRoute, invitation_route};
use norelly_domain::compose::draft::Recipient;
use norelly_domain::ports::{
    AccountRepository, CalendarCodec, CalendarEntry, CalendarQuery, CalendarStore,
    CalendarStoreError, CounterDecisionStore, InvitationStore, ItipComposer, MessageId,
    MessageInvitation, OutboxId, OutboxStore, ServerSchedulingStore, StoreError, TimeZones,
};

use super::imip::{ItipSendFailure, SendItip};
use super::invitations::{decode_off_runtime, organized_object};

/// Échec du traitement d'une proposition.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CounterFailure {
    /// Le message ne porte pas de proposition d'horaire lisible.
    #[error("message sans proposition d'horaire")]
    NotFound,
    /// Proposition écartée par le domaine (participant inconnu, réunion
    /// absente ou organisée par quelqu'un d'autre).
    #[error(transparent)]
    Refused(#[from] CounterRefusal),
    /// Proposition qui n'est plus à traiter, ou horaire invalide.
    #[error(transparent)]
    Counter(#[from] CounterError),
    #[error(transparent)]
    Send(#[from] ItipSendFailure),
    #[error(transparent)]
    Store(#[from] CalendarStoreError),
}

impl From<StoreError> for CounterFailure {
    fn from(error: StoreError) -> Self {
        Self::Store(error.into())
    }
}

impl From<norelly_domain::ports::AccountStoreError> for CounterFailure {
    fn from(error: norelly_domain::ports::AccountStoreError) -> Self {
        Self::Store(StoreError(error.to_string()).into())
    }
}

/// Proposition d'un message, vérifiée, avec la réunion qu'elle vise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedCounter {
    pub item: MessageInvitation,
    pub counter: ReceivedCounter,
    /// La réunion dans l'agenda du compte.
    pub meeting: CalendarEntry,
}

/// Proposition portée par le message `message` ; `Ok(None)` s'il ne porte
/// pas de proposition lisible.
pub(crate) async fn load_counter<I, A, Q>(
    invitations: &I,
    accounts: &A,
    query: &Q,
    codec: &Arc<dyn CalendarCodec>,
    message: MessageId,
) -> Result<Option<Result<LoadedCounter, CounterRefusal>>, CounterFailure>
where
    I: InvitationStore + CounterDecisionStore,
    A: AccountRepository,
    Q: CalendarQuery,
{
    let Some(item) = invitations.message_invitation(message).await? else {
        return Ok(None);
    };
    let Some(itip) = decode_off_runtime(codec, &item.invitation).await? else {
        return Ok(None);
    };
    if itip.method() != Method::Counter {
        return Ok(None);
    }
    let own: Vec<EmailAddress> = accounts
        .get(item.account)
        .await?
        .map(|account| vec![account.address().clone()])
        .unwrap_or_default();
    let meeting = organized_object(query, item.account, itip.uid()).await?;
    let decision = invitations.counter_decision(message).await?;
    let reviewed = review_counter(
        &itip,
        meeting.as_ref().map(|m| &m.object),
        &own,
        &item.from,
        item.sender_auth,
        decision,
    );
    Ok(Some(reviewed.and_then(|counter| {
        // `review_counter` n'admet qu'une réunion présente dans l'agenda.
        let meeting = meeting.ok_or(CounterRefusal::NotInCalendar)?;
        Ok(LoadedCounter {
            item,
            counter,
            meeting,
        })
    })))
}

/// L'organisateur de la réunion, expéditeur des messages iTIP.
fn organizer_of(meeting: &CalendarEntry) -> Result<Recipient, CounterFailure> {
    main_event(&meeting.object)
        .and_then(|e| e.input().organizer.as_ref())
        .map(|o| Recipient::new(&o.name, o.address.clone()))
        .ok_or(CounterFailure::Refused(CounterRefusal::NotOrganizer))
}

/// Cas d'usage : accepter ou refuser la proposition d'horaire d'un
/// message.
pub struct AnswerCounter<'a, I, A, S, Z, C, M, O> {
    pub invitations: &'a I,
    pub accounts: &'a A,
    pub calendars: &'a S,
    pub zones: &'a Z,
    pub codec: Arc<dyn CalendarCodec>,
    pub sender: SendItip<'a, C, M, O>,
}

impl<I, A, S, Z, C, M, O> fmt::Debug for AnswerCounter<'_, I, A, S, Z, C, M, O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnswerCounter").finish_non_exhaustive()
    }
}

impl<I, A, S, Z, C, M, O> AnswerCounter<'_, I, A, S, Z, C, M, O>
where
    I: InvitationStore + CounterDecisionStore,
    A: AccountRepository,
    S: CalendarStore + CalendarQuery + ServerSchedulingStore,
    Z: TimeZones,
    C: CalendarCodec,
    M: ItipComposer,
    O: OutboxStore,
{
    /// Accepte la proposition du message `message` : la réunion prend
    /// l'horaire proposé, tous les participants reçoivent la mise à jour
    /// (sujet `subject`, texte `text`), mise en file à `now` (secondes
    /// Unix) ; `None` : le serveur de l'agenda de la réunion la leur
    /// envoie lui-même. Le message est construit avant l'enregistrement :
    /// refusé, rien ne change.
    pub async fn accept(
        &self,
        message: MessageId,
        subject: &str,
        text: &str,
        now: i64,
    ) -> Result<Option<OutboxId>, CounterFailure> {
        let loaded = self.load(message).await?;
        let moved = accepted_counter(&loaded.meeting.object, &loaded.counter, self.zones)?;
        let from = organizer_of(&loaded.meeting)?;
        // Tous les participants, comme une modification prévenue.
        let to = update_request(&moved).map(|n| n.to).unwrap_or_default();
        let mail = ItipMail::new(Method::Request, &moved, from, to, subject, text)
            .map_err(ItipSendFailure::from)?;
        let scheduling = self
            .calendars
            .calendar_scheduling(loaded.meeting.calendar)
            .await?;
        let route = invitation_route(Method::Request, mail.from().address(), scheduling.as_ref());
        let built = match route {
            InvitationRoute::Mail => Some(self.sender.build(&mail, now)?),
            InvitationRoute::Server => None,
        };
        self.calendars
            .replace_object(loaded.meeting.calendar, &moved)
            .await?;
        let queued = match built {
            Some(built) => Some(
                self.sender
                    .queue(loaded.item.account, &mail, &built, now)
                    .await?,
            ),
            None => None,
        };
        self.invitations
            .record_counter_decision(message, CounterDecision::Accepted)
            .await?;
        Ok(queued)
    }

    /// Refuse la proposition du message `message` : le participant reçoit
    /// le refus (sujet `subject`, texte `text`) ; la réunion ne change pas.
    pub async fn decline(
        &self,
        message: MessageId,
        subject: &str,
        text: &str,
        now: i64,
    ) -> Result<OutboxId, CounterFailure> {
        let loaded = self.load(message).await?;
        ensure_pending(&loaded.counter)?;
        let from = organizer_of(&loaded.meeting)?;
        let proposer = &loaded.counter.proposer;
        let to = vec![Recipient::new(&proposer.name, proposer.address.clone())];
        let mail = ItipMail::new(
            Method::DeclineCounter,
            &loaded.meeting.object,
            from,
            to,
            subject,
            text,
        )
        .map_err(ItipSendFailure::from)?;
        let queued = self.sender.execute(loaded.item.account, &mail, now).await?;
        self.invitations
            .record_counter_decision(message, CounterDecision::Declined)
            .await?;
        Ok(queued)
    }

    /// Proposition vérifiée du message `message`.
    async fn load(&self, message: MessageId) -> Result<LoadedCounter, CounterFailure> {
        load_counter(
            self.invitations,
            self.accounts,
            self.calendars,
            &self.codec,
            message,
        )
        .await?
        .ok_or(CounterFailure::NotFound)?
        .map_err(CounterFailure::from)
    }
}

#[cfg(test)]
mod tests;
