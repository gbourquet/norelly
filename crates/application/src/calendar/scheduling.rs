//! Invitations envoyées par le serveur de l'agenda en ligne (RFC 6638,
//! ADR-019).
//!
//! - [`RefreshServerScheduling`] lit ce que le serveur annonce
//!   (`calendar-auto-schedule`, boîtes, adresses du compte) et le
//!   mémorise avec les réglages du compte : les cas d'usage des réunions
//!   en décident la voie d'envoi
//!   (`norelly_domain::calendar::remote::scheduling::invitation_route`) ;
//! - [`ProcessServerInbox`] traite les messages que le serveur dépose dans
//!   la boîte de réception d'agenda comme les invitations reçues par mail
//!   (même chemin du domaine) ; seuls les messages appliqués sont
//!   supprimés du serveur, les autres y restent pour les autres clients
//!   de l'utilisateur et sont sautés tant qu'ils ne changent pas
//!   ([`SeenInboxMessages`]).
//!
//! À lancer avec la synchronisation de l'agenda en ligne du compte.

use std::fmt;
use std::sync::Arc;

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::itip::{ItipMessage, MAX_INVITATION_BYTES};
use norelly_domain::calendar::remote::scheduling::{
    InvitationRoute, SeenInboxMessages, ServerScheduling, in_inbox, inbox_sender, invitation_route,
};
use norelly_domain::calendar::remote::{
    DavCredentials, Href, MAX_MULTIGET_HREFS, RemoteCalendarSettings,
};
use norelly_domain::mailbox::MailboxRole;
use norelly_domain::ports::{
    CalDavClient, CalDavError, CalendarCodec, CalendarQuery, CalendarStore, CalendarSyncStoreError,
    ServerSchedulingStore, StoreError,
};
use norelly_domain::sender_auth::SenderAuth;

use super::CalendarFailure;
use super::invitations::{Applied, Delivery, INVITATION_READ_TIMEOUT, apply_itip};

/// Échec de l'envoi par le serveur ou du traitement de sa boîte, sans
/// effet sur ce qui suit.
#[derive(Debug, thiserror::Error)]
pub enum SchedulingFailure {
    #[error(transparent)]
    Server(#[from] CalDavError),
    #[error(transparent)]
    Store(#[from] CalendarSyncStoreError),
    #[error(transparent)]
    Calendar(#[from] CalendarFailure),
}

/// Cas d'usage : lit et mémorise l'envoi annoncé par le serveur de
/// l'agenda en ligne d'un compte.
pub struct RefreshServerScheduling<'a, C, S> {
    pub client: &'a C,
    pub store: &'a S,
}

impl<C, S> fmt::Debug for RefreshServerScheduling<'_, C, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RefreshServerScheduling")
            .finish_non_exhaustive()
    }
}

impl<C: CalDavClient, S: ServerSchedulingStore> RefreshServerScheduling<'_, C, S> {
    /// Envoi annoncé par le serveur du compte `account` (réglages
    /// `settings`, identifiants `credentials`), mémorisé.
    pub async fn execute(
        &self,
        account: AccountId,
        settings: &RemoteCalendarSettings,
        credentials: &DavCredentials,
    ) -> Result<ServerScheduling, SchedulingFailure> {
        let found = self
            .client
            .scheduling(settings.server(), &settings.origin(), credentials)
            .await?;
        self.store.save_scheduling(account, &found).await?;
        Ok(found)
    }
}

/// Cas d'usage : voie d'envoi des invitations d'une réunion, pour que le
/// dialogue indique qui les envoie.
pub struct MeetingInvitationRoute<'a, S> {
    pub store: &'a S,
}

impl<S> fmt::Debug for MeetingInvitationRoute<'_, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MeetingInvitationRoute")
            .finish_non_exhaustive()
    }
}

impl<S: ServerSchedulingStore> MeetingInvitationRoute<'_, S> {
    /// Voie des invitations d'une réunion de l'agenda `calendar` organisée
    /// sous l'adresse `sender`.
    pub async fn execute(
        &self,
        calendar: CalendarId,
        sender: &EmailAddress,
    ) -> Result<InvitationRoute, StoreError> {
        let scheduling = self.store.calendar_scheduling(calendar).await?;
        Ok(invitation_route(
            Method::Request,
            sender,
            scheduling.as_ref(),
        ))
    }
}

/// Bilan d'un passage dans la boîte de réception d'agenda.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InboxReport {
    /// Événements ajoutés ou modifiés dans l'agenda.
    pub applied: usize,
    /// Messages supprimés du serveur.
    pub removed: usize,
}

/// Cas d'usage : traite la boîte de réception d'agenda du serveur.
pub struct ProcessServerInbox<'a, C, S> {
    pub client: &'a C,
    pub calendars: &'a S,
    pub codec: Arc<dyn CalendarCodec>,
}

impl<C, S> fmt::Debug for ProcessServerInbox<'_, C, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProcessServerInbox").finish_non_exhaustive()
    }
}

impl<C, S> ProcessServerInbox<'_, C, S>
where
    C: CalDavClient,
    S: CalendarStore + CalendarQuery + ServerSchedulingStore,
{
    /// Traite au plus [`norelly_domain::calendar::remote::MAX_MULTIGET_HREFS`]
    /// messages de la boîte du compte `account` (d'adresses `own`), les
    /// suivants attendant le passage d'après ; seulement si son serveur
    /// envoie les invitations (sinon elles arrivent par mail). `seen` :
    /// messages laissés sur le serveur aux passages précédents, sautés
    /// tant que leur ETag ne change pas, et complétée ici.
    pub async fn execute(
        &self,
        account: AccountId,
        own: &[EmailAddress],
        settings: &RemoteCalendarSettings,
        credentials: &DavCredentials,
        seen: &mut SeenInboxMessages,
    ) -> Result<InboxReport, SchedulingFailure> {
        let mut report = InboxReport::default();
        let Some(scheduling) = self
            .calendars
            .scheduling(account)
            .await
            .map_err(CalendarSyncStoreError::from)?
        else {
            return Ok(report);
        };
        // Revalidée contre l'origine du compte avant toute requête : une
        // adresse mémorisée ne reçoit le secret que là.
        let Some(inbox) = scheduling
            .inbox()
            .filter(|inbox| scheduling.auto_schedule() && settings.origin().allows(inbox))
        else {
            return Ok(report);
        };
        let listed = self.client.list(inbox, credentials).await?.entries;
        let hrefs: Vec<Href> = seen.to_read(inbox, listed, MAX_MULTIGET_HREFS);
        if hrefs.is_empty() {
            return Ok(report);
        }
        for item in self.client.fetch(inbox, credentials, &hrefs).await? {
            if !in_inbox(inbox, &item.href) {
                continue;
            }
            let applied = match self.read(item.data.into_bytes()).await? {
                Some(message) => {
                    let from = inbox_sender(&message);
                    let delivery = Delivery {
                        from: &from,
                        // Aucune attestation de l'expéditeur : le serveur a
                        // déposé le message, l'organisateur reste à vérifier
                        // comme pour un mail non authentifié.
                        auth: SenderAuth::Unknown,
                        link: None,
                        mailbox: MailboxRole::Inbox,
                    };
                    apply_itip(self.calendars, account, own, &message, &delivery, &[]).await?
                }
                None => Applied::Unchanged,
            };
            match applied {
                Applied::Changed => report.applied += 1,
                // Refusé ou sans effet : laissé sur le serveur pour les
                // autres clients de l'utilisateur, sauté tant qu'il ne
                // change pas.
                Applied::Unchanged => {
                    seen.remember(item.href, item.etag);
                    continue;
                }
                // Sans agenda principal, le message est revu au passage
                // suivant.
                Applied::NoPrimary => continue,
            }
            match self
                .client
                .delete(inbox, credentials, &item.href, &item.etag)
                .await
            {
                Ok(()) => report.removed += 1,
                // Changé entre-temps : revu au passage suivant.
                Err(CalDavError::PreconditionFailed | CalDavError::NotFound) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(report)
    }

    /// Message iTIP d'un message de la boîte, lu hors du runtime async en
    /// temps borné ; `None` s'il est illisible, démesuré, ou s'il n'est pas
    /// un message iTIP d'un seul événement.
    async fn read(&self, bytes: Vec<u8>) -> Result<Option<ItipMessage>, CalendarFailure> {
        if bytes.len() > MAX_INVITATION_BYTES {
            return Ok(None);
        }
        let codec = Arc::clone(&self.codec);
        let task = tokio::task::spawn_blocking(move || {
            codec
                .decode(&bytes)
                .ok()
                .and_then(|decoded| ItipMessage::new(decoded).ok())
        });
        match tokio::time::timeout(INVITATION_READ_TIMEOUT, task).await {
            Ok(Ok(found)) => Ok(found),
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "lecture d'un message de la boîte d'agenda interrompue");
                Ok(None)
            }
            Err(_) => {
                tracing::warn!("message de la boîte d'agenda trop long à lire : ignoré");
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests;
