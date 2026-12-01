//! Dates civiles de l'agenda, sans dépendance (ADR-018) : date, heure,
//! date et heure, instant en secondes UTC, décalage UTC et identifiant de
//! fuseau IANA validé par sa forme.
//!
//! Le calendrier est le grégorien proleptique, des années 1 à 9999 (celles
//! qu'iCalendar sait écrire). Aucune fonction ne lit l'horloge ni la base
//! des fuseaux : l'heure locale d'un fuseau passe par le port
//! [`crate::ports::TimeZones`].

use std::fmt;

/// Première année représentable.
pub const MIN_YEAR: i32 = 1;
/// Dernière année représentable.
pub const MAX_YEAR: i32 = 9999;

/// Secondes dans un jour civil (sans seconde intercalaire).
pub const SECONDS_PER_DAY: i64 = 86_400;

/// Longueur maximale d'un identifiant de fuseau, en octets.
pub const MAX_TIME_ZONE_ID_LEN: usize = 64;
/// Longueur maximale d'un élément d'identifiant de fuseau (entre deux
/// `/`), en octets.
pub const MAX_TIME_ZONE_PART_LEN: usize = 30;

/// Date, heure ou fuseau refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CivilTimeError {
    #[error("date invalide")]
    InvalidDate,
    #[error("heure invalide")]
    InvalidTime,
    #[error("instant hors des années 1 à 9999")]
    OutOfRange,
    #[error("décalage UTC invalide")]
    InvalidOffset,
    #[error("identifiant de fuseau invalide")]
    InvalidTimeZone,
}

/// Jour de la semaine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    /// Les sept jours, du lundi au dimanche.
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    /// Rang du jour, de 0 (lundi) à 6 (dimanche).
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }
}

/// Est-ce une année bissextile (grégorien proleptique) ?
#[must_use]
pub const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Nombre de jours du mois `month` (1 à 12) de l'année `year` ; 0 pour un
/// mois invalide.
#[must_use]
pub const fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Date civile (journée entière), sans fuseau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Date {
    year: i16,
    month: u8,
    day: u8,
}

impl Date {
    /// Date validée : année de [`MIN_YEAR`] à [`MAX_YEAR`], mois de 1 à
    /// 12, jour existant dans ce mois.
    pub fn new(year: i32, month: u8, day: u8) -> Result<Self, CivilTimeError> {
        if !(MIN_YEAR..=MAX_YEAR).contains(&year) || day == 0 || day > days_in_month(year, month) {
            return Err(CivilTimeError::InvalidDate);
        }
        let year = i16::try_from(year).map_err(|_| CivilTimeError::InvalidDate)?;
        Ok(Self { year, month, day })
    }

    #[must_use]
    pub fn year(self) -> i32 {
        i32::from(self.year)
    }

    #[must_use]
    pub const fn month(self) -> u8 {
        self.month
    }

    #[must_use]
    pub const fn day(self) -> u8 {
        self.day
    }

    /// Nombre de jours depuis le 1er janvier 1970 (négatif avant).
    #[must_use]
    pub fn days_since_epoch(self) -> i64 {
        // Algorithme « days_from_civil » (H. Hinnant) : années commençant
        // en mars, ères de 400 ans.
        let month = i64::from(self.month);
        let year = i64::from(self.year) - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year - era * 400;
        let shifted_month = if month > 2 { month - 3 } else { month + 9 };
        let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(self.day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// Date située `days` jours après le 1er janvier 1970, si elle est
    /// représentable.
    #[must_use]
    pub fn from_days_since_epoch(days: i64) -> Option<Self> {
        // Algorithme « civil_from_days » (H. Hinnant), inverse du précédent.
        let shifted = days.checked_add(719_468)?;
        let era = shifted.div_euclid(146_097);
        let day_of_era = shifted - era * 146_097;
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        Self::new(
            i32::try_from(year).ok()?,
            u8::try_from(month).ok()?,
            u8::try_from(day).ok()?,
        )
        .ok()
    }

    /// Date décalée de `days` jours, si elle est représentable.
    #[must_use]
    pub fn add_days(self, days: i64) -> Option<Self> {
        Self::from_days_since_epoch(self.days_since_epoch().checked_add(days)?)
    }

    /// Jour de la semaine.
    #[must_use]
    pub fn weekday(self) -> Weekday {
        // Le 1er janvier 1970 était un jeudi (rang 3).
        let index = (self.days_since_epoch() + 3).rem_euclid(7);
        Weekday::ALL[usize::try_from(index).unwrap_or(0)]
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Heure civile, à la seconde, sans seconde intercalaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Time {
    hour: u8,
    minute: u8,
    second: u8,
}

impl Time {
    /// Minuit.
    pub const MIDNIGHT: Self = Self {
        hour: 0,
        minute: 0,
        second: 0,
    };

    /// Heure validée : 0 à 23 h, 0 à 59 min, 0 à 59 s.
    pub fn new(hour: u8, minute: u8, second: u8) -> Result<Self, CivilTimeError> {
        if hour > 23 || minute > 59 || second > 59 {
            return Err(CivilTimeError::InvalidTime);
        }
        Ok(Self {
            hour,
            minute,
            second,
        })
    }

    #[must_use]
    pub const fn hour(self) -> u8 {
        self.hour
    }

    #[must_use]
    pub const fn minute(self) -> u8 {
        self.minute
    }

    #[must_use]
    pub const fn second(self) -> u8 {
        self.second
    }

    /// Secondes écoulées depuis minuit.
    #[must_use]
    pub fn seconds_of_day(self) -> i64 {
        i64::from(self.hour) * 3600 + i64::from(self.minute) * 60 + i64::from(self.second)
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
}

/// Date et heure civiles, sans fuseau (heure murale).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DateTime {
    date: Date,
    time: Time,
}

impl DateTime {
    #[must_use]
    pub const fn new(date: Date, time: Time) -> Self {
        Self { date, time }
    }

    #[must_use]
    pub const fn date(self) -> Date {
        self.date
    }

    #[must_use]
    pub const fn time(self) -> Time {
        self.time
    }

    /// Secondes depuis le 1er janvier 1970 à minuit, comme si cette heure
    /// murale était en UTC.
    #[must_use]
    pub fn seconds_since_epoch(self) -> i64 {
        self.date.days_since_epoch() * SECONDS_PER_DAY + self.time.seconds_of_day()
    }

    /// Heure murale située `seconds` secondes après le 1er janvier 1970 à
    /// minuit, si elle est représentable.
    #[must_use]
    pub fn from_seconds_since_epoch(seconds: i64) -> Option<Self> {
        let date = Date::from_days_since_epoch(seconds.div_euclid(SECONDS_PER_DAY))?;
        let of_day = seconds.rem_euclid(SECONDS_PER_DAY);
        let time = Time::new(
            u8::try_from(of_day / 3600).ok()?,
            u8::try_from(of_day % 3600 / 60).ok()?,
            u8::try_from(of_day % 60).ok()?,
        )
        .ok()?;
        Some(Self { date, time })
    }

    /// Heure murale décalée de `seconds` secondes, si elle est
    /// représentable.
    #[must_use]
    pub fn add_seconds(self, seconds: i64) -> Option<Self> {
        Self::from_seconds_since_epoch(self.seconds_since_epoch().checked_add(seconds)?)
    }
}

impl fmt::Display for DateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}T{}", self.date, self.time)
    }
}

/// Instant absolu, en secondes depuis le 1er janvier 1970 à minuit UTC,
/// borné aux années 1 à 9999 (UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Instant(i64);

impl Instant {
    /// Premier instant représentable : 1er janvier de l'an 1 à minuit UTC.
    pub const MIN: Self = Self(-62_135_596_800);
    /// Dernier instant représentable : 31 décembre 9999 à 23:59:59 UTC.
    pub const MAX: Self = Self(253_402_300_799);

    /// Instant `seconds` (secondes Unix) ramené entre [`Self::MIN`] et
    /// [`Self::MAX`].
    #[must_use]
    pub fn saturating_from_unix_seconds(seconds: i64) -> Self {
        Self(seconds.clamp(Self::MIN.0, Self::MAX.0))
    }

    /// Instant reçu en secondes Unix, s'il tombe dans les années 1 à 9999.
    pub fn from_unix_seconds(seconds: i64) -> Result<Self, CivilTimeError> {
        DateTime::from_seconds_since_epoch(seconds)
            .map(|_| Self(seconds))
            .ok_or(CivilTimeError::OutOfRange)
    }

    /// Instant d'une heure murale UTC.
    #[must_use]
    pub fn from_utc(utc: DateTime) -> Self {
        Self(utc.seconds_since_epoch())
    }

    #[must_use]
    pub const fn unix_seconds(self) -> i64 {
        self.0
    }

    /// Heure murale UTC de cet instant.
    #[must_use]
    pub fn to_utc(self) -> DateTime {
        // Un instant est toujours construit dans les années 1 à 9999.
        DateTime::from_seconds_since_epoch(self.0).unwrap_or(DateTime::new(
            Date {
                year: 1970,
                month: 1,
                day: 1,
            },
            Time::MIDNIGHT,
        ))
    }

    /// Instant décalé de `seconds` secondes, s'il reste représentable.
    #[must_use]
    pub fn checked_add(self, seconds: i64) -> Option<Self> {
        Self::from_unix_seconds(self.0.checked_add(seconds)?).ok()
    }
}

/// Décalage UTC d'une heure locale, en secondes (strictement moins d'un
/// jour en valeur absolue) : `heure locale = instant + décalage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UtcOffset(i32);

impl UtcOffset {
    /// Décalage nul (UTC).
    pub const UTC: Self = Self(0);

    /// Décalage validé, strictement compris entre -24 h et +24 h.
    pub fn from_seconds(seconds: i32) -> Result<Self, CivilTimeError> {
        if i64::from(seconds).abs() < SECONDS_PER_DAY {
            Ok(Self(seconds))
        } else {
            Err(CivilTimeError::InvalidOffset)
        }
    }

    #[must_use]
    pub const fn seconds(self) -> i32 {
        self.0
    }
}

/// Identifiant de fuseau IANA (`Europe/Paris`, `America/New_York`,
/// `UTC`), validé par sa forme seulement : son existence est l'affaire du
/// port [`crate::ports::TimeZones`].
///
/// Forme admise : au plus [`MAX_TIME_ZONE_ID_LEN`] octets, éléments
/// séparés par `/`, chacun de 1 à [`MAX_TIME_ZONE_PART_LEN`] caractères
/// ASCII parmi les lettres, chiffres, `_`, `-`, `+` et `.`, ni `.` ni `..`,
/// sans `-` ni `+` en tête.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimeZoneId(String);

impl TimeZoneId {
    pub fn new(raw: &str) -> Result<Self, CivilTimeError> {
        let part_ok = |part: &str| {
            !part.is_empty()
                && part.len() <= MAX_TIME_ZONE_PART_LEN
                && part != "."
                && part != ".."
                && !part.starts_with(['-', '+'])
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'.'))
        };
        if raw.len() <= MAX_TIME_ZONE_ID_LEN && raw.split('/').all(part_ok) {
            Ok(Self(raw.to_owned()))
        } else {
            Err(CivilTimeError::InvalidTimeZone)
        }
    }

    /// Le fuseau `UTC`.
    #[must_use]
    pub fn utc() -> Self {
        Self("UTC".to_owned())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TimeZoneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn date(y: i32, m: u8, d: u8) -> Date {
        Date::new(y, m, d).unwrap()
    }

    fn at(d: Date, h: u8, mi: u8, s: u8) -> DateTime {
        DateTime::new(d, Time::new(h, mi, s).unwrap())
    }

    #[test]
    fn une_date_existe_dans_son_mois() {
        assert!(Date::new(2024, 2, 29).is_ok());
        assert_eq!(Date::new(2025, 2, 29), Err(CivilTimeError::InvalidDate));
        assert_eq!(Date::new(1900, 2, 29), Err(CivilTimeError::InvalidDate));
        assert!(Date::new(2000, 2, 29).is_ok());
        assert_eq!(Date::new(2025, 4, 31), Err(CivilTimeError::InvalidDate));
        assert_eq!(Date::new(2025, 13, 1), Err(CivilTimeError::InvalidDate));
        assert_eq!(Date::new(2025, 0, 1), Err(CivilTimeError::InvalidDate));
        assert_eq!(Date::new(2025, 1, 0), Err(CivilTimeError::InvalidDate));
        assert_eq!(Date::new(0, 1, 1), Err(CivilTimeError::InvalidDate));
        assert_eq!(Date::new(10_000, 1, 1), Err(CivilTimeError::InvalidDate));
        assert!(Date::new(1, 1, 1).is_ok());
        assert!(Date::new(9999, 12, 31).is_ok());
    }

    #[test]
    fn jours_depuis_1970() {
        assert_eq!(date(1970, 1, 1).days_since_epoch(), 0);
        assert_eq!(date(1970, 1, 2).days_since_epoch(), 1);
        assert_eq!(date(1969, 12, 31).days_since_epoch(), -1);
        assert_eq!(date(2000, 3, 1).days_since_epoch(), 11_017);
        assert_eq!(date(2025, 3, 30).days_since_epoch(), 20_177);
        assert_eq!(Date::from_days_since_epoch(20_177), Some(date(2025, 3, 30)));
        assert_eq!(date(2025, 2, 28).add_days(1), Some(date(2025, 3, 1)));
        assert_eq!(date(2024, 2, 28).add_days(1), Some(date(2024, 2, 29)));
        assert_eq!(date(9999, 12, 31).add_days(1), None);
        assert_eq!(date(1, 1, 1).add_days(-1), None);
    }

    #[test]
    fn jour_de_la_semaine() {
        assert_eq!(date(1970, 1, 1).weekday(), Weekday::Thursday);
        assert_eq!(date(2025, 3, 30).weekday(), Weekday::Sunday);
        assert_eq!(date(2025, 12, 1).weekday(), Weekday::Monday);
        assert_eq!(date(1, 1, 1).weekday(), Weekday::Monday);
    }

    #[test]
    fn une_heure_est_bornee() {
        assert!(Time::new(23, 59, 59).is_ok());
        assert_eq!(Time::new(24, 0, 0), Err(CivilTimeError::InvalidTime));
        assert_eq!(Time::new(12, 60, 0), Err(CivilTimeError::InvalidTime));
        assert_eq!(Time::new(12, 0, 60), Err(CivilTimeError::InvalidTime));
        assert_eq!(Time::new(1, 2, 3).unwrap().seconds_of_day(), 3723);
    }

    #[test]
    fn instant_et_heure_utc() {
        let noon = at(date(2025, 3, 30), 1, 0, 0);
        let instant = Instant::from_utc(noon);
        assert_eq!(instant.unix_seconds(), 1_743_296_400);
        assert_eq!(instant.to_utc(), noon);
        assert_eq!(
            Instant::from_unix_seconds(0).unwrap().to_utc(),
            at(date(1970, 1, 1), 0, 0, 0)
        );
        assert_eq!(
            Instant::from_unix_seconds(-1).unwrap().to_utc(),
            at(date(1969, 12, 31), 23, 59, 59)
        );
        let last = Instant::from_utc(at(date(9999, 12, 31), 23, 59, 59));
        assert_eq!(last, Instant::MAX);
        assert_eq!(Instant::MIN, Instant::from_utc(at(date(1, 1, 1), 0, 0, 0)));
        assert_eq!(Instant::saturating_from_unix_seconds(i64::MAX), last);
        assert_eq!(
            Instant::saturating_from_unix_seconds(i64::MIN),
            Instant::MIN
        );
        assert_eq!(
            Instant::saturating_from_unix_seconds(-1),
            Instant::from_unix_seconds(-1).unwrap()
        );
        assert_eq!(last.checked_add(1), None);
        assert_eq!(
            Instant::from_unix_seconds(last.unix_seconds() + 1),
            Err(CivilTimeError::OutOfRange)
        );
        assert_eq!(
            at(date(2025, 3, 30), 23, 0, 0).add_seconds(3600),
            Some(at(date(2025, 3, 31), 0, 0, 0))
        );
    }

    #[test]
    fn decalage_utc_borne() {
        assert_eq!(UtcOffset::from_seconds(7200).unwrap().seconds(), 7200);
        assert!(UtcOffset::from_seconds(-86_399).is_ok());
        assert_eq!(
            UtcOffset::from_seconds(86_400),
            Err(CivilTimeError::InvalidOffset)
        );
        assert_eq!(
            UtcOffset::from_seconds(-86_400),
            Err(CivilTimeError::InvalidOffset)
        );
    }

    #[test]
    fn identifiant_de_fuseau_par_sa_forme() {
        for ok in [
            "UTC",
            "Europe/Paris",
            "America/New_York",
            "America/Argentina/ComodRivadavia",
            "America/Port-au-Prince",
            "Etc/GMT+10",
            "Etc/GMT-14",
            "EST5EDT",
            "GMT+0",
        ] {
            assert_eq!(TimeZoneId::new(ok).unwrap().as_str(), ok, "{ok}");
        }
        for bad in [
            "",
            "/",
            "Europe/",
            "/Europe/Paris",
            "Europe//Paris",
            "Europe/../Paris",
            "./Paris",
            "Europe/Paris ",
            "Europe Paris",
            "Europe/Pàris",
            "-Europe",
            "+0100",
            "Europe/Paris\n",
            "W. Europe Standard Time",
        ] {
            assert_eq!(
                TimeZoneId::new(bad),
                Err(CivilTimeError::InvalidTimeZone),
                "{bad:?}"
            );
        }
        let long_part = "A".repeat(MAX_TIME_ZONE_PART_LEN + 1);
        assert!(TimeZoneId::new(&long_part).is_err());
        let long = ["Abcdefghij"; 7].join("/");
        assert!(long.len() > MAX_TIME_ZONE_ID_LEN);
        assert!(TimeZoneId::new(&long).is_err());
    }

    proptest! {
        #[test]
        fn date_et_jours_aller_retour(days in -719_162_i64..=2_932_896) {
            let d = Date::from_days_since_epoch(days).unwrap();
            prop_assert_eq!(d.days_since_epoch(), days);
            prop_assert!(Date::new(d.year(), d.month(), d.day()).is_ok());
        }

        #[test]
        fn sept_jours_plus_tard_meme_jour(days in -719_162_i64..=2_932_800) {
            let d = Date::from_days_since_epoch(days).unwrap();
            prop_assert_eq!(d.add_days(7).unwrap().weekday(), d.weekday());
            let next = d.add_days(1).unwrap();
            prop_assert_eq!(
                next.weekday().index(),
                (d.weekday().index() + 1) % 7
            );
            prop_assert!(next > d);
        }

        #[test]
        fn instant_aller_retour(seconds in -62_135_596_800_i64..=253_402_300_799) {
            let instant = Instant::from_unix_seconds(seconds).unwrap();
            prop_assert_eq!(Instant::from_utc(instant.to_utc()), instant);
        }
    }
}
