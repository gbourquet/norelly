//! Heure locale d'un fuseau et instant (ADR-018).
//!
//! Le port [`TimeZones`] dit, pour une heure murale d'un fuseau, si elle
//! existe une fois, pas du tout (trou du passage à l'heure d'été) ou deux
//! fois (retour à l'heure d'hiver). Le choix suit RFC 5545 (§ 3.3.5) :
//! une heure dans un trou est lue avec le décalage d'avant le trou, ce qui
//! la décale de la durée du trou (2 h 30 un soir où l'on passe de 2 h à
//! 3 h donne 3 h 30) ; une heure en double prend sa première occurrence.

use super::time::{CivilTimeError, DateTime, Instant, TimeZoneId, UtcOffset};
use crate::ports::TimeZones;

/// Ce qu'est une heure murale dans un fuseau.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalResolution {
    /// L'heure existe une fois, avec ce décalage.
    Unique(UtcOffset),
    /// L'heure n'existe pas (trou) : décalages avant et après le passage.
    Gap { before: UtcOffset, after: UtcOffset },
    /// L'heure existe deux fois : décalage de la première occurrence
    /// (`earlier`), puis de la seconde (`later`).
    Fold {
        earlier: UtcOffset,
        later: UtcOffset,
    },
}

impl LocalResolution {
    /// Décalage retenu par RFC 5545 (§ 3.3.5) : celui d'avant le trou,
    /// celui de la première occurrence en double.
    #[must_use]
    pub const fn chosen_offset(self) -> UtcOffset {
        match self {
            Self::Unique(offset)
            | Self::Gap { before: offset, .. }
            | Self::Fold {
                earlier: offset, ..
            } => offset,
        }
    }

    /// Instant de l'heure murale `local` selon cette résolution.
    pub fn instant(self, local: DateTime) -> Result<Instant, CivilTimeError> {
        let offset = i64::from(self.chosen_offset().seconds());
        Instant::from_unix_seconds(local.seconds_since_epoch() - offset)
    }
}

/// Heure murale d'un instant dans un fuseau, avec le décalage en vigueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub local: DateTime,
    pub offset: UtcOffset,
}

/// Conversion refusée par le port des fuseaux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TimeZoneError {
    #[error("fuseau inconnu")]
    UnknownZone,
    #[error("instant hors des années 1 à 9999")]
    OutOfRange,
}

impl From<CivilTimeError> for TimeZoneError {
    fn from(_: CivilTimeError) -> Self {
        Self::OutOfRange
    }
}

/// Instant de l'heure murale `local` du fuseau `zone`, selon RFC 5545
/// (§ 3.3.5) pour une heure dans un trou ou en double.
pub fn zoned_instant(
    zones: &impl TimeZones,
    zone: &TimeZoneId,
    local: DateTime,
) -> Result<Instant, TimeZoneError> {
    Ok(zones.resolve(zone, local)?.instant(local)?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;
    use crate::calendar::time::{Date, Time};

    /// Fuseau d'essai à décalage unique, ou réponse imposée.
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct FixedZones(pub(crate) LocalResolution);

    impl TimeZones for FixedZones {
        fn resolve(
            &self,
            zone: &TimeZoneId,
            _local: DateTime,
        ) -> Result<LocalResolution, TimeZoneError> {
            if zone.as_str() == "Mars/Olympus" {
                return Err(TimeZoneError::UnknownZone);
            }
            Ok(self.0)
        }

        fn to_local(
            &self,
            zone: &TimeZoneId,
            instant: Instant,
        ) -> Result<LocalTime, TimeZoneError> {
            let offset = self.0.chosen_offset();
            if zone.as_str() == "Mars/Olympus" {
                return Err(TimeZoneError::UnknownZone);
            }
            let local = instant
                .to_utc()
                .add_seconds(i64::from(offset.seconds()))
                .ok_or(TimeZoneError::OutOfRange)?;
            Ok(LocalTime { local, offset })
        }
    }

    fn offset(hours: i32) -> UtcOffset {
        UtcOffset::from_seconds(hours * 3600).unwrap()
    }

    fn local(h: u8, m: u8) -> DateTime {
        DateTime::new(Date::new(2025, 3, 30).unwrap(), Time::new(h, m, 0).unwrap())
    }

    fn utc(h: u8, m: u8) -> Instant {
        Instant::from_utc(local(h, m))
    }

    #[test]
    fn heure_unique() {
        let r = LocalResolution::Unique(offset(1));
        assert_eq!(r.instant(local(12, 0)).unwrap(), utc(11, 0));
    }

    #[test]
    fn heure_dans_un_trou_decalee_de_la_duree_du_trou() {
        // Europe/Paris, 30 mars 2025 : de 2 h (+1) à 3 h (+2).
        let r = LocalResolution::Gap {
            before: offset(1),
            after: offset(2),
        };
        assert_eq!(r.chosen_offset(), offset(1));
        // 2 h 30 n'existe pas : 1 h 30 UTC, soit 3 h 30 à l'heure d'été.
        assert_eq!(r.instant(local(2, 30)).unwrap(), utc(1, 30));
    }

    #[test]
    fn heure_en_double_premiere_occurrence() {
        // Europe/Paris, 26 octobre : de 3 h (+2) à 2 h (+1).
        let r = LocalResolution::Fold {
            earlier: offset(2),
            later: offset(1),
        };
        assert_eq!(r.chosen_offset(), offset(2));
        assert_eq!(r.instant(local(2, 30)).unwrap(), utc(0, 30));
    }

    #[test]
    fn instant_par_le_port() {
        let paris = TimeZoneId::new("Europe/Paris").unwrap();
        let zones = FixedZones(LocalResolution::Gap {
            before: offset(1),
            after: offset(2),
        });
        assert_eq!(zoned_instant(&zones, &paris, local(2, 30)), Ok(utc(1, 30)));
        let mars = TimeZoneId::new("Mars/Olympus").unwrap();
        assert_eq!(
            zoned_instant(&zones, &mars, local(2, 30)),
            Err(TimeZoneError::UnknownZone)
        );
    }

    #[test]
    fn instant_hors_bornes() {
        let first = DateTime::new(Date::new(1, 1, 1).unwrap(), Time::MIDNIGHT);
        assert_eq!(
            LocalResolution::Unique(offset(1)).instant(first),
            Err(CivilTimeError::OutOfRange)
        );
    }
}
