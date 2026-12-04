//! Prévenir les participants d'une réunion modifiée ou supprimée par son
//! organisateur : les messages décidés par le domaine
//! (`norelly_domain::calendar::notices`) sont validés, construits avant
//! l'enregistrement (un refus n'enregistre rien) et mis en file d'envoi
//! après, par [`SendItip`] ; ceux que le serveur de l'agenda envoie
//! lui-même ne partent pas par mail ([`invitation_route`]).

use norelly_domain::account::AccountId;
use norelly_domain::calendar::imip::ItipMail;
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::notices::Notice;
use norelly_domain::calendar::remote::scheduling::{
    InvitationRoute, ServerScheduling, invitation_route,
};
use norelly_domain::compose::draft::Recipient;
use norelly_domain::ports::{CalendarCodec, ItipComposer, OutboxId, OutboxStore};

use super::imip::{ItipSendFailure, PreparedInvitation, SendItip};

/// Sujet et texte lisible d'un message, écrits par l'interface dans la
/// langue de l'utilisateur (ADR-011).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoticeTexts<'a> {
    pub subject: &'a str,
    pub text: &'a str,
}

/// Messages aux participants, envoyés par le compte `account`
/// d'identité `from` (l'organisateur) : textes `update` pour une
/// mise à jour (`REQUEST`), `cancel` pour une annulation (`CANCEL`).
#[derive(Debug)]
pub struct AttendeeNotices<'a, C, M, O> {
    pub sender: SendItip<'a, C, M, O>,
    pub account: AccountId,
    pub from: Recipient,
    pub update: NoticeTexts<'a>,
    pub cancel: NoticeTexts<'a>,
    /// Secondes Unix.
    pub now: i64,
}

impl<C: CalendarCodec, M: ItipComposer, O: OutboxStore> AttendeeNotices<'_, C, M, O> {
    /// Messages `notices` validés et construits, sans effet.
    pub fn prepare(
        &self,
        notices: Vec<Notice>,
    ) -> Result<Vec<PreparedInvitation>, ItipSendFailure> {
        self.prepare_for(notices, None)
    }

    /// Comme [`Self::prepare`], pour une réunion rangée dans un agenda
    /// dont le serveur annonce `scheduling` : les messages qu'il envoie
    /// lui-même sont écartés ([`invitation_route`]).
    pub fn prepare_for(
        &self,
        notices: Vec<Notice>,
        scheduling: Option<&ServerScheduling>,
    ) -> Result<Vec<PreparedInvitation>, ItipSendFailure> {
        notices
            .into_iter()
            .filter(|notice| {
                invitation_route(notice.method, self.from.address(), scheduling)
                    == InvitationRoute::Mail
            })
            .map(|notice| {
                let texts = match notice.method {
                    Method::Cancel => self.cancel,
                    _ => self.update,
                };
                let mail = ItipMail::new(
                    notice.method,
                    &notice.object,
                    self.from.clone(),
                    notice.to,
                    texts.subject,
                    texts.text,
                )?;
                let built = self.sender.build(&mail, self.now)?;
                Ok(PreparedInvitation { mail, built })
            })
            .collect()
    }

    /// Met les messages préparés en file d'envoi.
    pub async fn queue(
        &self,
        prepared: &[PreparedInvitation],
    ) -> Result<Vec<OutboxId>, ItipSendFailure> {
        let mut queued = Vec::with_capacity(prepared.len());
        for item in prepared {
            queued.push(
                self.sender
                    .queue(self.account, &item.mail, &item.built, self.now)
                    .await?,
            );
        }
        Ok(queued)
    }
}
