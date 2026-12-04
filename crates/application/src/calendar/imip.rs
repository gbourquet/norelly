//! Envoi d'un message iTIP par mail (iMIP, RFC 6047), quelle que soit sa
//! méthode : invitation (`REQUEST`), réponse (`REPLY`), annulation
//! (`CANCEL`), contre-proposition (`COUNTER`) et son refus
//! (`DECLINECOUNTER`).
//!
//! Le message ([`ItipMail`]) est validé par le domaine
//! (`norelly_domain::calendar::imip`) ; [`SendItip`] l'écrit en
//! iCalendar (horodaté de l'envoi), le construit en MIME et le met dans la
//! file d'envoi du compte : il part comme un mail rédigé (nouvelles
//! tentatives, copie dans Envoyés).
//!
//! [`MeetingInvitations`] envoie l'invitation aux participants ajoutés
//! par l'enregistrement d'une réunion ([`invited_attendees`]), sauf si le
//! serveur de son agenda l'envoie lui-même ([`invitation_route`]).

use norelly_domain::account::AccountId;
use norelly_domain::calendar::codec::CalendarCodecError;
use norelly_domain::calendar::imip::{ItipMail, ItipMailError, invited_attendees};
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::remote::scheduling::{
    InvitationRoute, ServerScheduling, invitation_route,
};
use norelly_domain::calendar::time::Instant;
use norelly_domain::compose::draft::Recipient;
use norelly_domain::ports::{
    CalendarCodec, ComposeBuildError, ComposedMessage, ItipComposer, ItipComposition, OutboxId,
    OutboxStore, StoreError,
};

/// Échec de l'envoi d'un message iTIP.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ItipSendFailure {
    /// Message refusé par le domaine.
    #[error(transparent)]
    Mail(#[from] ItipMailError),
    #[error(transparent)]
    Codec(#[from] CalendarCodecError),
    #[error(transparent)]
    Build(#[from] ComposeBuildError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Cas d'usage : envoyer un message iTIP, par la file d'envoi d'un compte.
#[derive(Debug)]
pub struct SendItip<'a, C: ?Sized, M, O> {
    pub codec: &'a C,
    pub composer: &'a M,
    pub outbox: &'a O,
}

impl<C: CalendarCodec + ?Sized, M: ItipComposer, O: OutboxStore> SendItip<'_, C, M, O> {
    /// Message construit, sans effet : iCalendar de la méthode du
    /// message, horodaté `now` (secondes Unix), puis MIME.
    pub fn build(&self, mail: &ItipMail, now: i64) -> Result<ComposedMessage, ItipSendFailure> {
        let icalendar = self.codec.encode_itip(
            mail.method(),
            mail.object(),
            Instant::saturating_from_unix_seconds(now),
        )?;
        Ok(self.composer.compose_itip(&ItipComposition {
            mail: mail.clone(),
            icalendar,
            date: now,
        })?)
    }

    /// Met le message construit `built` dans la file d'envoi du compte
    /// `account`.
    pub async fn queue(
        &self,
        account: AccountId,
        mail: &ItipMail,
        built: &ComposedMessage,
        now: i64,
    ) -> Result<OutboxId, ItipSendFailure> {
        Ok(self
            .outbox
            .enqueue(
                account,
                &built.outgoing,
                &built.local_copy,
                mail.subject(),
                None,
                now,
            )
            .await?)
    }

    /// Construit le message et le met dans la file d'envoi du compte
    /// `account` (l'appelant réveille l'envoi).
    pub async fn execute(
        &self,
        account: AccountId,
        mail: &ItipMail,
        now: i64,
    ) -> Result<OutboxId, ItipSendFailure> {
        let built = self.build(mail, now)?;
        self.queue(account, mail, &built, now).await
    }
}

/// Invitations envoyées à l'enregistrement d'une réunion : par le compte
/// `account`, d'identité `from` (l'organisateur), de sujet `subject` et
/// de texte lisible `text` (écrits par l'interface, ADR-011).
#[derive(Debug)]
pub struct MeetingInvitations<'a, C, M, O> {
    pub sender: SendItip<'a, C, M, O>,
    pub account: AccountId,
    pub from: Recipient,
    pub subject: &'a str,
    pub text: &'a str,
    /// Secondes Unix.
    pub now: i64,
}

/// Invitation prête à partir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedInvitation {
    pub mail: ItipMail,
    pub built: ComposedMessage,
}

impl<C: CalendarCodec, M: ItipComposer, O: OutboxStore> MeetingInvitations<'_, C, M, O> {
    /// Invitation (`REQUEST`) des participants ajoutés par
    /// l'enregistrement de `after` (`before` modifié, ou nouveau),
    /// construite sans effet ; `None` si personne n'est ajouté.
    pub fn prepare(
        &self,
        before: Option<&CalendarObject>,
        after: &CalendarObject,
    ) -> Result<Option<PreparedInvitation>, ItipSendFailure> {
        self.prepare_for(before, after, None)
    }

    /// Comme [`Self::prepare`], pour une réunion rangée dans un agenda
    /// dont le serveur annonce `scheduling` : `None` aussi quand il envoie
    /// lui-même l'invitation ([`invitation_route`]).
    pub fn prepare_for(
        &self,
        before: Option<&CalendarObject>,
        after: &CalendarObject,
        scheduling: Option<&ServerScheduling>,
    ) -> Result<Option<PreparedInvitation>, ItipSendFailure> {
        if invitation_route(Method::Request, self.from.address(), scheduling)
            == InvitationRoute::Server
        {
            return Ok(None);
        }
        let to = invited_attendees(before, after);
        if to.is_empty() {
            return Ok(None);
        }
        let mail = ItipMail::new(
            Method::Request,
            after,
            self.from.clone(),
            to,
            self.subject,
            self.text,
        )?;
        let built = self.sender.build(&mail, self.now)?;
        Ok(Some(PreparedInvitation { mail, built }))
    }

    /// Met l'invitation préparée en file d'envoi.
    pub async fn queue(&self, prepared: &PreparedInvitation) -> Result<OutboxId, ItipSendFailure> {
        self.sender
            .queue(self.account, &prepared.mail, &prepared.built, self.now)
            .await
    }
}

#[cfg(test)]
mod tests;
