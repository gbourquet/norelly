//! Occurrences d'une série sur une période, bornées (ADR-018).
//!
//! Le calcul est fait par le port [`crate::ports::RecurrenceExpander`]
//! (dérogation à l'ADR-008) ; le domaine fixe les bornes, la règle de
//! recouvrement d'une période et la troncature signalée. Contre une règle
//! démesurée reçue d'un fichier ou d'un serveur, la période demandée et le
//! nombre d'occurrences par série sont bornés : une série qui dépasse est
//! tronquée et signalée, jamais calculée sans fin. Les valeurs sont
//! provisoires, à fixer par le banc du stockage.

use super::event::EventTime;
use super::time::{Instant, SECONDS_PER_DAY};

/// Durée maximale d'une période développée, en jours (une vue mois, une
/// page du planning, avec de la marge).
pub const MAX_EXPANSION_DAYS: i64 = 400;
/// Occurrences au plus d'une série sur une période.
pub const MAX_OCCURRENCES_PER_SERIES: usize = 1000;

/// Période refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ExpansionRangeError {
    #[error("période vide ou à l'envers")]
    Empty,
    #[error("période de plus de {MAX_EXPANSION_DAYS} jours")]
    TooLong,
}

/// Période développée : de `start` (compris) à `end` (exclu).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpansionRange {
    start: Instant,
    end: Instant,
}

impl ExpansionRange {
    /// Période non vide, d'au plus [`MAX_EXPANSION_DAYS`] jours.
    pub fn new(start: Instant, end: Instant) -> Result<Self, ExpansionRangeError> {
        if end <= start {
            return Err(ExpansionRangeError::Empty);
        }
        if end.unix_seconds() - start.unix_seconds() > MAX_EXPANSION_DAYS * SECONDS_PER_DAY {
            return Err(ExpansionRangeError::TooLong);
        }
        Ok(Self { start, end })
    }

    #[must_use]
    pub const fn start(self) -> Instant {
        self.start
    }

    #[must_use]
    pub const fn end(self) -> Instant {
        self.end
    }

    /// Une occurrence de `start` à `end` recoupe-t-elle la période ? Selon
    /// RFC 4791 (§ 9.9) : elle commence avant la fin de la période et
    /// finit après son début ; une occurrence de durée nulle compte si elle
    /// commence dans la période.
    #[must_use]
    pub fn overlaps(self, start: Instant, end: Instant) -> bool {
        if end <= start {
            self.start <= start && start < self.end
        } else {
            start < self.end && end > self.start
        }
    }
}

/// Nombre maximal d'occurrences demandées pour une série, de 1 à
/// [`MAX_OCCURRENCES_PER_SERIES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OccurrenceLimit(usize);

impl OccurrenceLimit {
    /// La borne la plus haute.
    pub const MAX: Self = Self(MAX_OCCURRENCES_PER_SERIES);

    #[must_use]
    pub fn new(limit: usize) -> Option<Self> {
        (1..=MAX_OCCURRENCES_PER_SERIES)
            .contains(&limit)
            .then_some(Self(limit))
    }

    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// D'où vient une occurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OccurrenceSource {
    /// Engendrée par l'événement principal (ou l'événement seul).
    Master,
    /// Occurrence modifiée, par son rang dans
    /// [`super::object::CalendarObject::overrides`].
    Override(usize),
}

/// Une occurrence d'un événement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    /// Date de l'occurrence dans la série, de la forme du début de la
    /// série (sa clé pour une exception) ; `None` pour un événement qui ne
    /// se répète pas.
    pub recurrence_id: Option<EventTime>,
    pub start: Instant,
    pub end: Instant,
    pub source: OccurrenceSource,
}

/// Occurrences d'un objet sur une période, dans l'ordre de leur début.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expansion {
    pub occurrences: Vec<Occurrence>,
    /// Vrai si d'autres occurrences de la période ont été écartées par la
    /// borne.
    pub truncated: bool,
}

impl Expansion {
    /// Occurrences `occurrences` triées par début, puis bornées à `limit` :
    /// au-delà, les plus tardives sont écartées et la troncature signalée.
    #[must_use]
    pub fn bounded(mut occurrences: Vec<Occurrence>, limit: OccurrenceLimit) -> Self {
        occurrences.sort_by_key(|occurrence| (occurrence.start, occurrence.end));
        let truncated = occurrences.len() > limit.get();
        occurrences.truncate(limit.get());
        Self {
            occurrences,
            truncated,
        }
    }
}

/// Développement refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ExpansionError {
    #[error("fuseau inconnu")]
    UnknownTimeZone,
    #[error("série impossible à développer")]
    InvalidSeries,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Instant {
        Instant::from_unix_seconds(1_750_000_000 + seconds).unwrap()
    }

    fn occurrence(start: i64) -> Occurrence {
        Occurrence {
            recurrence_id: None,
            start: at(start),
            end: at(start + 60),
            source: OccurrenceSource::Master,
        }
    }

    #[test]
    fn periode_bornee() {
        assert_eq!(
            ExpansionRange::new(at(10), at(10)),
            Err(ExpansionRangeError::Empty)
        );
        assert_eq!(
            ExpansionRange::new(at(10), at(0)),
            Err(ExpansionRangeError::Empty)
        );
        let max = MAX_EXPANSION_DAYS * SECONDS_PER_DAY;
        assert!(ExpansionRange::new(at(0), at(max)).is_ok());
        assert_eq!(
            ExpansionRange::new(at(0), at(max + 1)),
            Err(ExpansionRangeError::TooLong)
        );
    }

    #[test]
    fn recouvrement_rfc_4791() {
        let range = ExpansionRange::new(at(100), at(200)).unwrap();
        assert!(range.overlaps(at(150), at(160)));
        // Commence avant, finit dedans.
        assert!(range.overlaps(at(50), at(101)));
        // Finit au début de la période : non.
        assert!(!range.overlaps(at(50), at(100)));
        // Commence à la fin : non.
        assert!(!range.overlaps(at(200), at(260)));
        // Englobe la période.
        assert!(range.overlaps(at(0), at(300)));
        // Durée nulle : au début oui, à la fin non.
        assert!(range.overlaps(at(100), at(100)));
        assert!(!range.overlaps(at(200), at(200)));
        assert!(!range.overlaps(at(99), at(99)));
    }

    #[test]
    fn borne_du_nombre() {
        assert_eq!(OccurrenceLimit::new(0), None);
        assert_eq!(OccurrenceLimit::new(1).unwrap().get(), 1);
        assert_eq!(
            OccurrenceLimit::new(MAX_OCCURRENCES_PER_SERIES),
            Some(OccurrenceLimit::MAX)
        );
        assert_eq!(OccurrenceLimit::new(MAX_OCCURRENCES_PER_SERIES + 1), None);
    }

    #[test]
    fn troncature_signalee() {
        let limit = OccurrenceLimit::new(2).unwrap();
        let exact = Expansion::bounded(vec![occurrence(20), occurrence(10)], limit);
        assert!(!exact.truncated);
        assert_eq!(exact.occurrences, vec![occurrence(10), occurrence(20)]);
        let over = Expansion::bounded(vec![occurrence(30), occurrence(10), occurrence(20)], limit);
        assert!(over.truncated);
        assert_eq!(over.occurrences, vec![occurrence(10), occurrence(20)]);
    }
}
