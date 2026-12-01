//! Proposer un autre horaire pour une invitation reçue (iTIP `COUNTER`,
//! RFC 5546 ; iMIP, RFC 6047), côté participant.
//!
//! [`ProposeNewTime`] part de la carte d'un message : l'invitation de
//! l'agenda du compte reçoit la proposition (règles dans
//! `norelly_domain::calendar::counter`), le message `COUNTER` part à
//! l'organisateur par la file d'envoi du compte ([`SendItip`]), avec un
//! texte lisible pour les clients qui ignorent les contre-propositions
//! (Google), écrit par l'interface (ADR-011). Le refus de la proposition
//! (`DECLINECOUNTER`) est lu à la synchronisation
//! ([`super::invitations::ApplyReceivedInvitations`]).

use norelly_domain::account::AccountId;
use norelly_domain::calendar::edit::DraftTimes;
use norelly_domain::calendar::imip::{ItipMail, itip_recipients};
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::proposal::{ProposalError, propose_new_time};
use norelly_domain::calendar::reply::ReplyComment;
use norelly_domain::compose::draft::Recipient;
use norelly_domain::ports::{
    AccountRepository, AccountStoreError, CalendarCodec, CalendarQuery, CalendarStore,
    CalendarStoreError, InvitationStore, ItipComposer, MessageId, OutboxId, OutboxStore,
    StoreError, TimeZones,
};

use super::imip::{ItipSendFailure, SendItip};

/// Proposition saisie : horaire, commentaire facultatif, sujet et texte
/// lisible du message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterDraft<'a> {
    pub times: DraftTimes,
    pub comment: &'a str,
    pub subject: &'a str,
    pub text: &'a str,
}

/// Proposition envoyée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SentProposal {
    /// Compte qui l'envoie (l'appelant réveille son envoi).
    pub account: AccountId,
    pub outbox: OutboxId,
}

/// Échec d'une proposition, sans effet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProposalFailure {
    /// Le message ne porte pas d'invitation.
    #[error("message sans invitation")]
    NotFound,
    /// L'invitation n'est pas (ou plus) dans l'agenda du compte.
    #[error("invitation absente de l'agenda")]
    NotInCalendar,
    #[error(transparent)]
    Proposal(#[from] ProposalError),
    #[error(transparent)]
    Send(#[from] ItipSendFailure),
    #[error(transparent)]
    Accounts(#[from] AccountStoreError),
    #[error(transparent)]
    Store(#[from] CalendarStoreError),
}

impl From<StoreError> for ProposalFailure {
    fn from(error: StoreError) -> Self {
        Self::Store(error.into())
    }
}

/// Cas d'usage : proposer un autre horaire pour l'invitation d'un message.
#[derive(Debug)]
pub struct ProposeNewTime<'a, I, A, S, Z, C: ?Sized, M, O> {
    pub invitations: &'a I,
    pub accounts: &'a A,
    pub calendars: &'a S,
    pub zones: &'a Z,
    pub sender: SendItip<'a, C, M, O>,
}

impl<I, A, S, Z, C, M, O> ProposeNewTime<'_, I, A, S, Z, C, M, O>
where
    I: InvitationStore,
    A: AccountRepository,
    S: CalendarStore + CalendarQuery,
    Z: TimeZones,
    C: CalendarCodec + ?Sized,
    M: ItipComposer,
    O: OutboxStore,
{
    /// Propose `draft` pour l'invitation du message `message`, à l'instant
    /// `now` (secondes Unix).
    pub async fn execute(
        &self,
        message: MessageId,
        draft: &CounterDraft<'_>,
        now: i64,
    ) -> Result<SentProposal, ProposalFailure> {
        let item = self
            .invitations
            .message_invitation(message)
            .await?
            .ok_or(ProposalFailure::NotFound)?;
        let entry = self
            .calendars
            .account_object(item.account, item.invitation.uid())
            .await?
            .ok_or(ProposalFailure::NotInCalendar)?;
        let comment =
            ReplyComment::new(draft.comment).map_err(|_| ProposalError::InvalidComment)?;
        let proposal = propose_new_time(&entry.object, &draft.times, &comment, self.zones)?;
        let name = self
            .accounts
            .get(item.account)
            .await?
            .map(|account| account.display_name().as_str().to_owned())
            .unwrap_or_default();
        let from = Recipient::new(&name, proposal.from.clone());
        let to = itip_recipients(Method::Counter, &proposal.counter, &proposal.from);
        let mail = ItipMail::new(
            Method::Counter,
            &proposal.counter,
            from,
            to,
            draft.subject,
            draft.text,
        )
        .map_err(ItipSendFailure::from)?;
        let built = self.sender.build(&mail, now)?;
        let outbox = self.sender.queue(item.account, &mail, &built, now).await?;
        self.calendars
            .replace_object(entry.calendar, &proposal.marked)
            .await?;
        Ok(SentProposal {
            account: item.account,
            outbox,
        })
    }
}
