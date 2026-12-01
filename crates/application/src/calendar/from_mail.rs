//! Cas d'usage : créer un événement depuis un mail (ADR-018).
//!
//! Le mail est relu localement (message complet, sinon ses en-têtes : la
//! citation reste alors vide), sans téléchargement ; le préremplissage
//! (titre, citation, lien vers le mail) est décidé par le domaine
//! ([`norelly_domain::calendar::mail_link::prefill_from_mail`]).

use norelly_domain::calendar::mail_link::{MailEventPrefill, MailOrigin, prefill_from_mail};
use norelly_domain::ports::{
    BlobStore, MessageComposer, MessageId, MessageLocator, StoreError, StoredBody,
};

/// Échec du préremplissage, sans effet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FromMailFailure {
    /// Message inconnu, ou pas encore téléchargé.
    #[error("message introuvable")]
    NotFound,
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Préremplit le dialogue d'un événement d'après un message.
#[derive(Debug)]
pub struct PrepareEventFromMail<'a, L, B, M> {
    pub locator: &'a L,
    pub blobs: &'a B,
    pub composer: &'a M,
}

impl<L, B, M> PrepareEventFromMail<'_, L, B, M>
where
    L: MessageLocator,
    B: BlobStore,
    M: MessageComposer,
{
    /// `attribution` : en-tête de la citation (« De … le … : »), construit
    /// par l'interface dans la langue de l'utilisateur (ADR-011).
    pub async fn execute(
        &self,
        message: MessageId,
        attribution: &str,
    ) -> Result<MailEventPrefill, FromMailFailure> {
        let location = self
            .locator
            .locate(message)
            .await?
            .ok_or(FromMailFailure::NotFound)?;
        // Message complet, sinon ses en-têtes (corps partiel : la citation
        // reste vide).
        let blob = match &location.body {
            StoredBody::Full(blob) => blob,
            StoredBody::Partial { header, .. } => header,
            StoredBody::Missing => return Err(FromMailFailure::NotFound),
        };
        let raw = self
            .blobs
            .get(location.account, blob)
            .await?
            .ok_or(FromMailFailure::NotFound)?;
        let source = self
            .composer
            .reply_source(&raw)
            .ok_or(FromMailFailure::NotFound)?;
        Ok(prefill_from_mail(
            &MailOrigin {
                account: location.account,
                subject: &source.subject,
                message_id: source.message_id.as_deref(),
                body: &source.body,
            },
            attribution,
        ))
    }
}

#[cfg(test)]
mod tests;
