//! Fichier d'agenda joint à un mail (billet, réservation, programme) :
//! lu hors du runtime async, en temps borné, puis jugé par le domaine
//! ([`norelly_domain::calendar::attachment::attached_calendar`]). Ce qu'il
//! propose s'ajoute à l'agenda par l'import ([`super::import`]), avec le
//! fichier lu ([`CalendarAttachment::decoded`]).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use norelly_domain::calendar::attachment::{AttachedCalendar, attached_calendar};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::ports::CalendarCodec;

/// Délai maximal de la lecture d'un fichier d'agenda joint (contenu
/// hostile) ; au-delà, rien n'est proposé.
pub const CALENDAR_ATTACHMENT_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// Fichier d'agenda joint lu, et ce qu'il propose d'ajouter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarAttachment {
    pub decoded: DecodedCalendar,
    pub offer: AttachedCalendar,
}

/// Cas d'usage : lit le fichier d'agenda joint à un mail.
#[derive(Clone)]
pub struct ReadCalendarAttachment {
    pub codec: Arc<dyn CalendarCodec>,
    pub timeout: Duration,
}

impl fmt::Debug for ReadCalendarAttachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadCalendarAttachment")
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl ReadCalendarAttachment {
    /// Le fichier `bytes` lu et ce qu'il propose ; `None` s'il ne propose
    /// rien (invitation, contenu illisible ou démesuré, lecture trop
    /// longue).
    pub async fn execute(&self, bytes: Vec<u8>) -> Option<CalendarAttachment> {
        let codec = Arc::clone(&self.codec);
        let task = tokio::task::spawn_blocking(move || codec.decode(&bytes).ok());
        let decoded = match tokio::time::timeout(self.timeout, task).await {
            Ok(Ok(decoded)) => decoded?,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "lecture du fichier d'agenda joint interrompue");
                return None;
            }
            Err(_) => {
                tracing::warn!("lecture du fichier d'agenda joint trop longue : ignorée");
                return None;
            }
        };
        let offer = attached_calendar(&decoded)?;
        Some(CalendarAttachment { decoded, offer })
    }
}

#[cfg(test)]
mod tests;
