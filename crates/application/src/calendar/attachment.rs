//! Fichier d'agenda joint à un mail (billet, réservation, programme) :
//! lu hors du runtime async, en temps borné, puis jugé par le domaine
//! ([`norelly_domain::calendar::attachment::attached_calendar`]). Ce qu'il
//! propose s'ajoute à l'agenda par l'import ([`super::import`]), avec le
//! fichier lu ([`CalendarAttachment::decoded`]).
//!
//! Le lecteur ([`CalendarAttachmentReader`]) borne le travail qu'un
//! message hostile peut imposer à chaque ouverture :
//! - au plus [`MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE`] fichiers lus par
//!   message ;
//! - le résultat d'une partie (ce qu'elle propose, ou rien) est gardé
//!   ([`CALENDAR_ATTACHMENT_CACHE`] parties) : rouvrir le message, puis
//!   demander l'aperçu de l'import, ne la relit pas ;
//! - une seule lecture à la fois : une lecture qui dépasse le délai
//!   continue hors du runtime (elle ne s'interrompt pas) mais garde la
//!   place ; les suivantes abandonnent au bout du délai au lieu de
//!   s'empiler derrière elle.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use norelly_domain::calendar::attachment::{
    AttachedCalendar, MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE, attached_calendar,
};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::fetch_policy::PartPath;
use norelly_domain::ports::{CalendarCodec, MessageId};
use tokio::sync::Semaphore;

/// Délai maximal de la lecture d'un fichier d'agenda joint (contenu
/// hostile), attente de son tour comprise ; au-delà, rien n'est proposé.
pub const CALENDAR_ATTACHMENT_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// Nombre de parties dont le résultat est gardé (les plus récentes).
pub const CALENDAR_ATTACHMENT_CACHE: usize = 8;

/// Fichier d'agenda joint lu, et ce qu'il propose d'ajouter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarAttachment {
    /// Nom annoncé de la pièce jointe (ou dérivé de son type).
    pub name: Option<String>,
    pub decoded: DecodedCalendar,
    pub offer: AttachedCalendar,
}

/// Partie lue d'un message : nom annoncé et contenu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentContent {
    pub name: Option<String>,
    pub bytes: Vec<u8>,
}

/// Résultat gardé d'une partie.
#[derive(Debug)]
struct Cached {
    message: MessageId,
    part: PartPath,
    read: Option<Arc<CalendarAttachment>>,
}

/// Une lecture terminée, ou abandonnée faute de place.
enum Decoded {
    /// Lue (ou refusée, illisible, trop longue) : résultat à garder.
    Done(Option<CalendarAttachment>),
    /// Une autre lecture occupe la place au-delà du délai : rien n'est
    /// gardé, la partie sera relue plus tard.
    Busy,
}

/// Lecteur des fichiers d'agenda joints aux mails, partagé par toute
/// l'application.
pub struct CalendarAttachmentReader {
    codec: Arc<dyn CalendarCodec>,
    timeout: Duration,
    /// Une seule lecture à la fois ; sa place est rendue quand la lecture
    /// se termine vraiment, même après le délai.
    gate: Arc<Semaphore>,
    cache: Mutex<VecDeque<Cached>>,
}

impl fmt::Debug for CalendarAttachmentReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CalendarAttachmentReader")
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl CalendarAttachmentReader {
    #[must_use]
    pub fn new(codec: Arc<dyn CalendarCodec>, timeout: Duration) -> Self {
        Self {
            codec,
            timeout,
            gate: Arc::new(Semaphore::new(1)),
            cache: Mutex::new(VecDeque::new()),
        }
    }

    /// Le fichier d'agenda joint `part` du message `message`, et ce qu'il
    /// propose ; `None` s'il ne propose rien, ou si le message a déjà
    /// [`MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE`] fichiers lus. `fetch` lit
    /// la partie (`None` : pas un fichier d'agenda lisible) ; il n'est
    /// appelé que si la partie n'est pas déjà lue.
    pub async fn read<E>(
        &self,
        message: MessageId,
        part: &PartPath,
        fetch: impl Future<Output = Result<Option<AttachmentContent>, E>>,
    ) -> Result<Option<Arc<CalendarAttachment>>, E> {
        {
            let cache = self.cache();
            if let Some(found) = cache
                .iter()
                .find(|c| c.message == message && &c.part == part)
            {
                return Ok(found.read.clone());
            }
            let read = cache.iter().filter(|c| c.message == message).count();
            if read >= MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE {
                return Ok(None);
            }
        }
        let read = match fetch.await? {
            None => None,
            Some(content) => match self.read_bytes(content.bytes).await {
                Decoded::Done(read) => read.map(|read| {
                    Arc::new(CalendarAttachment {
                        name: content.name,
                        ..read
                    })
                }),
                Decoded::Busy => return Ok(None),
            },
        };
        let mut cache = self.cache();
        if cache.len() >= CALENDAR_ATTACHMENT_CACHE {
            cache.pop_front();
        }
        cache.push_back(Cached {
            message,
            part: part.clone(),
            read: read.clone(),
        });
        Ok(read)
    }

    /// Le fichier `bytes` lu et ce qu'il propose ; `None` s'il ne propose
    /// rien (invitation, contenu illisible ou démesuré, lecture trop
    /// longue, autre lecture en cours au-delà du délai).
    pub async fn decode(&self, bytes: Vec<u8>) -> Option<CalendarAttachment> {
        match self.read_bytes(bytes).await {
            Decoded::Done(read) => read,
            Decoded::Busy => None,
        }
    }

    async fn read_bytes(&self, bytes: Vec<u8>) -> Decoded {
        let deadline = tokio::time::Instant::now() + self.timeout;
        let Ok(Ok(permit)) =
            tokio::time::timeout_at(deadline, Arc::clone(&self.gate).acquire_owned()).await
        else {
            tracing::warn!("fichier d'agenda joint non lu : une autre lecture est trop longue");
            return Decoded::Busy;
        };
        let codec = Arc::clone(&self.codec);
        let task = tokio::task::spawn_blocking(move || {
            // Place rendue à la fin de la lecture, même abandonnée.
            let _permit = permit;
            codec.decode(&bytes).ok()
        });
        let decoded = match tokio::time::timeout_at(deadline, task).await {
            Ok(Ok(decoded)) => decoded,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "lecture du fichier d'agenda joint interrompue");
                None
            }
            Err(_) => {
                tracing::warn!("lecture du fichier d'agenda joint trop longue : ignorée");
                None
            }
        };
        Decoded::Done(decoded.and_then(|decoded| {
            let offer = attached_calendar(&decoded)?;
            Some(CalendarAttachment {
                name: None,
                decoded,
                offer,
            })
        }))
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, VecDeque<Cached>> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
