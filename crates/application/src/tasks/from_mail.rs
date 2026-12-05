//! Cas d'usage : créer une tâche depuis un mail.
//!
//! Le mail est relu localement comme pour un événement créé depuis un mail
//! ([`crate::calendar::from_mail`]) ; le préremplissage (titre, notes, lien
//! vers le mail) est décidé par le domaine
//! ([`norelly_domain::tasks::from_mail::prefill_task_from_mail`]).

use norelly_domain::calendar::mail_link::MailOrigin;
use norelly_domain::ports::{BlobStore, MessageComposer, MessageId, MessageLocator};
use norelly_domain::tasks::from_mail::{MailTaskPrefill, prefill_task_from_mail};

pub use crate::calendar::from_mail::FromMailFailure;
use crate::calendar::from_mail::read_mail;

/// Préremplit la fiche d'une tâche d'après un message.
#[derive(Debug)]
pub struct PrepareTaskFromMail<'a, L, B, M> {
    pub locator: &'a L,
    pub blobs: &'a B,
    pub composer: &'a M,
}

impl<L, B, M> PrepareTaskFromMail<'_, L, B, M>
where
    L: MessageLocator,
    B: BlobStore,
    M: MessageComposer,
{
    /// `attribution` : en-tête des notes (« De … le … : »), construit par
    /// l'interface dans la langue de l'utilisateur (ADR-011).
    pub async fn execute(
        &self,
        message: MessageId,
        attribution: &str,
    ) -> Result<MailTaskPrefill, FromMailFailure> {
        let (account, source) = read_mail(self.locator, self.blobs, self.composer, message).await?;
        Ok(prefill_task_from_mail(
            &MailOrigin {
                account,
                subject: &source.subject,
                message_id: source.message_id.as_deref(),
                body: &source.body,
            },
            attribution,
        ))
    }
}

#[cfg(test)]
mod tests {
    use norelly_domain::account::AccountId;
    use norelly_domain::calendar::mail_link::MailLink;
    use norelly_render::compose::MimeComposer;

    use super::*;
    use crate::calendar::from_mail::tests::{World, world};

    async fn prepare(w: &World, message: MessageId) -> Result<MailTaskPrefill, FromMailFailure> {
        PrepareTaskFromMail {
            locator: &w.mail,
            blobs: &w.blobs,
            composer: &MimeComposer,
        }
        .execute(message, "De Alice, le 2 juin :")
        .await
    }

    #[tokio::test]
    async fn prerempli_d_apres_le_message() {
        let (w, message) = world(Some(true)).await;
        let prefill = prepare(&w, message).await.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(prefill.title, "Déjeuner jeudi");
        assert_eq!(
            prefill.notes,
            "De Alice, le 2 juin :\n> Bonjour,\n>\n> On se retrouve jeudi midi ?"
        );
        let account = AccountId::new(1).unwrap_or_else(|_| panic!("compte"));
        assert_eq!(
            prefill.link,
            Some(MailLink::new(account, "dej.1@example.com").unwrap_or_else(|e| panic!("{e}")))
        );
    }

    #[tokio::test]
    async fn message_absent_ou_pas_encore_telecharge() {
        let (w, message) = world(None).await;
        assert_eq!(prepare(&w, message).await, Err(FromMailFailure::NotFound));
        let unknown = MessageId::new(999).unwrap_or_else(|| panic!("id"));
        assert_eq!(prepare(&w, unknown).await, Err(FromMailFailure::NotFound));
    }
}
