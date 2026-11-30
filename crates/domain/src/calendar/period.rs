//! Période affichée par une vue de l'agenda (jour, semaine, et plus tard
//! mois ou planning) : des jours entiers, de minuit à minuit dans le
//! fuseau de l'utilisateur (ADR-018).

use super::expansion::{ExpansionRange, ExpansionRangeError, MAX_EXPANSION_DAYS};
use super::time::{Date, DateTime, Time, TimeZoneId};
use super::zone::{TimeZoneError, zoned_instant};
use crate::ports::TimeZones;

/// Période de jours refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PeriodError {
    #[error("période vide ou à l'envers")]
    Empty,
    #[error("période de plus de {MAX_EXPANSION_DAYS} jours")]
    TooLong,
    #[error("fuseau inconnu")]
    UnknownZone,
    #[error("période hors des années 1 à 9999")]
    OutOfRange,
}

impl From<TimeZoneError> for PeriodError {
    fn from(error: TimeZoneError) -> Self {
        match error {
            TimeZoneError::UnknownZone => Self::UnknownZone,
            TimeZoneError::OutOfRange => Self::OutOfRange,
        }
    }
}

/// Jours de `first` (compris) à `end` (exclu), de minuit à minuit dans le
/// fuseau `zone` : au moins un jour, au plus [`MAX_EXPANSION_DAYS`]. Un
/// minuit dans un trou (changement d'heure à minuit) suit RFC 5545
/// (§ 3.3.5), comme toute heure murale.
pub fn local_days(
    first: Date,
    end: Date,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<ExpansionRange, PeriodError> {
    let days = end.days_since_epoch() - first.days_since_epoch();
    if days <= 0 {
        return Err(PeriodError::Empty);
    }
    if days > MAX_EXPANSION_DAYS {
        return Err(PeriodError::TooLong);
    }
    let midnight = |date: Date| zoned_instant(zones, zone, DateTime::new(date, Time::MIDNIGHT));
    let start = midnight(first)?;
    let end = midnight(end)?;
    ExpansionRange::new(start, end).map_err(|error| match error {
        ExpansionRangeError::Empty => PeriodError::Empty,
        ExpansionRangeError::TooLong => PeriodError::TooLong,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::time::{Instant, UtcOffset};
    use crate::calendar::zone::LocalResolution;
    use crate::calendar::zone::tests::FixedZones;

    fn date(y: i32, m: u8, d: u8) -> Date {
        Date::new(y, m, d).unwrap()
    }

    fn paris() -> TimeZoneId {
        TimeZoneId::new("Europe/Paris").unwrap()
    }

    /// Fuseau d'essai à une heure de l'UTC.
    fn plus_one() -> FixedZones {
        FixedZones(LocalResolution::Unique(
            UtcOffset::from_seconds(3600).unwrap(),
        ))
    }

    fn utc_midnight(d: Date) -> Instant {
        Instant::from_utc(DateTime::new(d, Time::MIDNIGHT))
    }

    #[test]
    fn une_semaine_de_minuit_a_minuit_dans_le_fuseau() {
        let range =
            local_days(date(2026, 11, 30), date(2026, 12, 7), &paris(), &plus_one()).unwrap();
        // Minuit à Paris (+1) : 23 h UTC la veille.
        assert_eq!(
            range.start().unix_seconds(),
            utc_midnight(date(2026, 11, 30)).unix_seconds() - 3600
        );
        assert_eq!(
            range.end().unix_seconds(),
            utc_midnight(date(2026, 12, 7)).unix_seconds() - 3600
        );
    }

    #[test]
    fn un_jour_suffit() {
        let range =
            local_days(date(2026, 12, 1), date(2026, 12, 2), &paris(), &plus_one()).unwrap();
        assert_eq!(
            range.end().unix_seconds() - range.start().unix_seconds(),
            86_400
        );
    }

    #[test]
    fn periode_vide_ou_a_l_envers_refusee() {
        let d = date(2026, 12, 1);
        assert_eq!(
            local_days(d, d, &paris(), &plus_one()),
            Err(PeriodError::Empty)
        );
        assert_eq!(
            local_days(d, date(2026, 11, 1), &paris(), &plus_one()),
            Err(PeriodError::Empty)
        );
    }

    #[test]
    fn periode_trop_longue_refusee() {
        let first = date(2026, 1, 1);
        let longest = first.add_days(MAX_EXPANSION_DAYS).unwrap();
        assert!(local_days(first, longest, &paris(), &plus_one()).is_ok());
        assert_eq!(
            local_days(first, longest.add_days(1).unwrap(), &paris(), &plus_one()),
            Err(PeriodError::TooLong)
        );
    }

    #[test]
    fn fuseau_inconnu_refuse() {
        let mars = TimeZoneId::new("Mars/Olympus").unwrap();
        assert_eq!(
            local_days(date(2026, 12, 1), date(2026, 12, 8), &mars, &plus_one()),
            Err(PeriodError::UnknownZone)
        );
    }

    #[test]
    fn periode_hors_bornes_refusee() {
        // Minuit du 1er janvier de l'an 1 à +1 : avant l'an 1 en UTC.
        assert_eq!(
            local_days(date(1, 1, 1), date(1, 1, 8), &paris(), &plus_one()),
            Err(PeriodError::OutOfRange)
        );
    }
}
