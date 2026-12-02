//! Réponse à une invitation reçue : Accepter, Peut-être ou Refuser
//! (iTIP `REPLY`, RFC 5546 ; iMIP, RFC 6047).
//!
//! [`RespondToInvitation`] relit l'invitation du message désigné par
//! l'interface (jamais un objet fourni par elle), enregistre la réponse
//! de l'utilisateur dans l'agenda du compte (Accepter, Peut-être :
//! l'événement y est ajouté s'il n'y est pas ; Refuser : il en est
//! retiré), la garde avec le message et, sauf réponse silencieuse, met
//! le message de réponse à l'organisateur dans la file d'envoi du compte
//! qui a reçu l'invitation.
//! Les règles sont dans `norelly_domain::calendar::reply`.

use std::fmt;
use std::sync::Arc;

use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::itip::received_object;
use norelly_domain::calendar::itip::updates::standing;
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::calendar::reply::{
    RecordedResponse, ReplyComment, ReplyError, Response, answer, reply_mail, respondable,
};
use norelly_domain::ports::{
    CalendarCodec, CalendarQuery, CalendarStore, CalendarStoreError, InvitationResponseStore,
    InvitationStore, ItipComposer, MessageId, OutboxId, OutboxStore, StoreError,
};

use super::imip::{ItipSendFailure, SendItip};
use super::invitations::{decode_off_runtime, primary_calendar};

/// Textes du message de réponse, écrits par l'interface dans la langue
/// de l'utilisateur (ADR-011), et commentaire facultatif.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyTexts<'a> {
    /// Nom de l'expéditeur (celui du compte).
    pub name: &'a str,
    pub subject: &'a str,
    pub text: &'a str,
    pub comment: ReplyComment,
}

/// Réponse refusée.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RespondFailure {
    /// Le message ne porte pas (ou plus) d'invitation à laquelle
    /// l'utilisateur peut répondre : pas d'invitation, autre méthode que
    /// `REQUEST`, l'utilisateur n'est pas parmi les participants, ou
    /// version plus récente que l'agenda mais pas appliquée.
    #[error("aucune invitation à laquelle répondre")]
    Unavailable,
    /// L'invitation acceptée n'est pas dans l'agenda et le compte n'a pas
    /// d'agenda principal où l'ajouter.
    #[error("compte sans agenda principal")]
    NoPrimary,
    #[error(transparent)]
    Reply(#[from] ReplyError),
    #[error(transparent)]
    Send(#[from] ItipSendFailure),
    #[error(transparent)]
    Store(#[from] CalendarStoreError),
}

impl From<StoreError> for RespondFailure {
    fn from(error: StoreError) -> Self {
        Self::Store(error.into())
    }
}

/// Réponse enregistrée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Responded {
    /// Message de réponse en file d'envoi ; `None` : réponse silencieuse.
    pub queued: Option<OutboxId>,
}

/// Cas d'usage : répondre à l'invitation portée par un message.
pub struct RespondToInvitation<'a, I, S, C, M, O> {
    pub invitations: &'a I,
    pub calendars: &'a S,
    /// Relecture de l'invitation reçue.
    pub decoder: Arc<dyn CalendarCodec>,
    pub sender: SendItip<'a, C, M, O>,
}

impl<I, S, C, M, O> fmt::Debug for RespondToInvitation<'_, I, S, C, M, O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RespondToInvitation")
            .finish_non_exhaustive()
    }
}

impl<I, S, C, M, O> RespondToInvitation<'_, I, S, C, M, O>
where
    I: InvitationStore + InvitationResponseStore,
    S: CalendarStore + CalendarQuery,
    C: CalendarCodec,
    M: ItipComposer,
    O: OutboxStore,
{
    /// Répond `response` à l'invitation du message `message`, reçue par
    /// le compte d'adresses `own`, à l'instant `now` (secondes Unix) ;
    /// envoie la réponse à l'organisateur avec les textes `reply`, ou
    /// l'enregistre sans rien envoyer (`None`). L'appelant réveille
    /// l'envoi.
    pub async fn execute(
        &self,
        message: MessageId,
        own: &[EmailAddress],
        response: Response,
        reply: Option<&ReplyTexts<'_>>,
        now: i64,
    ) -> Result<Responded, RespondFailure> {
        let Some(item) = self.invitations.message_invitation(message).await? else {
            return Err(RespondFailure::Unavailable);
        };
        let Some(itip) = decode_off_runtime(&self.decoder, &item.invitation).await? else {
            return Err(RespondFailure::Unavailable);
        };
        let existing = self
            .calendars
            .account_object(item.account, itip.uid())
            .await?;
        let standing = standing(&itip, existing.as_ref().map(|e| &e.object));
        if !respondable(itip.method(), itip.object(), own, standing) {
            return Err(RespondFailure::Unavailable);
        }
        // L'événement de l'agenda (la dernière version reçue) ; sinon
        // l'invitation du message (refusée auparavant, ou pas encore
        // ajoutée).
        let (calendar, object) = match existing {
            Some(entry) => (Some(entry.calendar), entry.object),
            None => {
                let link = item
                    .message_id
                    .as_deref()
                    .and_then(|id| MailLink::new(item.account, id).ok());
                let Some(object) = received_object(itip.object(), own, link.as_ref()) else {
                    return Err(RespondFailure::Unavailable);
                };
                (None, object)
            }
        };
        let answered = answer(&object, response).map_err(|_| RespondFailure::Unavailable)?;
        let prepared = match reply {
            Some(texts) => {
                let mail = reply_mail(
                    &answered,
                    texts.name,
                    texts.subject,
                    texts.text,
                    &texts.comment,
                )?;
                let built = self.sender.build(&mail, now)?;
                Some((mail, built))
            }
            None => None,
        };
        match (response, calendar) {
            // Refusée : l'événement quitte l'agenda.
            (Response::Decline, Some(calendar)) => {
                self.calendars.delete_object(calendar, itip.uid()).await?;
            }
            (Response::Decline, None) => {}
            (_, Some(calendar)) => self.calendars.replace_object(calendar, &answered).await?,
            (_, None) => {
                let Some(primary) = primary_calendar(self.calendars, item.account).await? else {
                    return Err(RespondFailure::NoPrimary);
                };
                self.calendars.create_object(primary, &answered).await?;
            }
        }
        let recorded = RecordedResponse {
            response,
            comment: reply.map(|texts| texts.comment.clone()).unwrap_or_default(),
        };
        self.invitations
            .record_invitation_response(message, &recorded)
            .await?;
        let queued = match prepared {
            Some((mail, built)) => Some(self.sender.queue(item.account, &mail, &built, now).await?),
            None => None,
        };
        Ok(Responded { queued })
    }
}

#[cfg(test)]
mod tests;
