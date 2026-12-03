//! Fichier d'agenda joint à un mail (billet, réservation, programme) :
//! lu hors du runtime async, en temps borné, puis jugé par le domaine
//! ([`norelly_domain::calendar::attachment::attached_calendar`]). Ce qu'il
//! propose s'ajoute à l'agenda par l'import ([`super::import`]), avec le
//! fichier lu ([`CalendarAttachment::decoded`]).
//!
//! Le lecteur ([`CalendarAttachmentReader`]) borne le travail qu'un
//! message hostile peut imposer à chaque ouverture :
//! - au plus [`MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE`] parties distinctes
//!   lues par message, comptées avant leur lecture (deux ouvertures
//!   simultanées ne dépassent pas le quota) ; ce compte est gardé à part
//!   du cache, pour les [`CALENDAR_ATTACHMENT_QUOTA_MESSAGES`] derniers
//!   messages lus : lire d'autres messages ne le rouvre pas, et une
//!   partie déjà comptée se relit sans compter de nouveau ;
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

/// Nombre de messages dont les parties lues sont comptées (les plus
/// récemment lus) : au plus autant de fois
/// [`MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE`] chemins de partie en mémoire.
pub const CALENDAR_ATTACHMENT_QUOTA_MESSAGES: usize = 1024;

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

/// Parties d'un message comptées dans son quota.
#[derive(Debug)]
struct Counted {
    message: MessageId,
    parts: Vec<PartPath>,
}

/// Résultats gardés et quotas, sous un même verrou.
#[derive(Debug, Default)]
struct Memory {
    cache: VecDeque<Cached>,
    quota: VecDeque<Counted>,
}

/// Ce que [`Memory::admit`] décide d'une partie.
enum Admission {
    /// Déjà lue : son résultat gardé.
    Cached(Option<Arc<CalendarAttachment>>),
    /// Au-delà du quota du message : non lue.
    Refused,
    /// Comptée (ou déjà comptée) : à lire.
    Read,
}

impl Memory {
    /// Décide de la partie `part` du message `message` et, s'il faut la
    /// lire, la compte dans le quota du message avant la lecture.
    fn admit(&mut self, message: MessageId, part: &PartPath) -> Admission {
        if let Some(found) = self
            .cache
            .iter()
            .find(|c| c.message == message && &c.part == part)
        {
            return Admission::Cached(found.read.clone());
        }
        let counted = match self.quota.iter().position(|c| c.message == message) {
            // Le message le plus récemment lu passe en fin de file.
            Some(at) => self.quota.remove(at),
            None => None,
        };
        let mut counted = counted.unwrap_or(Counted {
            message,
            parts: Vec::new(),
        });
        let admission = if counted.parts.contains(part) {
            Admission::Read
        } else if counted.parts.len() >= MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE {
            Admission::Refused
        } else {
            counted.parts.push(part.clone());
            Admission::Read
        };
        if self.quota.len() >= CALENDAR_ATTACHMENT_QUOTA_MESSAGES {
            self.quota.pop_front();
        }
        self.quota.push_back(counted);
        admission
    }

    /// Garde le résultat `read` de la partie `part` du message `message`.
    fn keep(&mut self, message: MessageId, part: &PartPath, read: Option<Arc<CalendarAttachment>>) {
        if self.cache.len() >= CALENDAR_ATTACHMENT_CACHE {
            self.cache.pop_front();
        }
        self.cache.push_back(Cached {
            message,
            part: part.clone(),
            read,
        });
    }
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
    memory: Mutex<Memory>,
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
            memory: Mutex::new(Memory::default()),
        }
    }

    /// Le fichier d'agenda joint `part` du message `message`, et ce qu'il
    /// propose ; `None` s'il ne propose rien, ou si le message a déjà
    /// [`MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE`] autres parties comptées.
    /// `fetch` lit la partie (`None` : pas un fichier d'agenda lisible) ;
    /// il n'est appelé que si la partie n'est pas déjà lue. Une partie
    /// comptée le reste, même si sa lecture échoue.
    pub async fn read<E>(
        &self,
        message: MessageId,
        part: &PartPath,
        fetch: impl Future<Output = Result<Option<AttachmentContent>, E>>,
    ) -> Result<Option<Arc<CalendarAttachment>>, E> {
        match self.memory().admit(message, part) {
            Admission::Cached(read) => return Ok(read),
            Admission::Refused => return Ok(None),
            Admission::Read => {}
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
        self.memory().keep(message, part, read.clone());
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

    fn memory(&self) -> std::sync::MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
