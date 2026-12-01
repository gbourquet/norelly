//! Règle de récurrence validée (`RRULE`, RFC 5545 § 3.3.10).
//!
//! Le domaine valide la règle (bornes de chaque partie, parties admises
//! selon la fréquence) ; le calcul des occurrences est fait par le port
//! [`crate::ports::RecurrenceExpander`] (dérogation à l'ADR-008, ADR-018).
//! La cohérence de la règle avec le début de l'événement (journée
//! entière, forme de `UNTIL`) est vérifiée par [`super::event::Event`].

use super::event::EventTime;
use super::time::Weekday;

/// Intervalle maximal d'une règle (`INTERVAL`).
pub const MAX_RECURRENCE_INTERVAL: u32 = 1000;
/// Nombre maximal d'occurrences d'une série comptée (`COUNT`) : son
/// calcul part toujours du début de la série (provisoire, à fixer par le
/// banc du stockage).
pub const MAX_RECURRENCE_COUNT: u32 = 10_000;
/// Valeurs au plus dans une partie `BYxxx` (366 jours de l'année et
/// quelques doublons).
pub const MAX_RULE_PART_VALUES: usize = 400;
/// Occurrences possibles au plus dans une période de la règle (une année
/// pour une règle annuelle, un mois, une semaine, un jour, une heure…) :
/// le calcul les parcourt toutes, même hors de la période demandée. Au
/// moins une heure de secondes (3600), pour qu'aucune règle plus fine
/// que le jour ne soit refusée.
pub const MAX_RULE_CANDIDATES_PER_PERIOD: u64 = 5_000;

/// Fréquence d'une règle (`FREQ`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Frequency {
    Secondly,
    Minutely,
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Frequency {
    /// Fréquence plus fine que le jour (seconde, minute, heure).
    #[must_use]
    pub const fn is_sub_daily(self) -> bool {
        matches!(self, Self::Secondly | Self::Minutely | Self::Hourly)
    }
}

/// Jour de la semaine d'une partie `BYDAY`, avec son rang éventuel dans le
/// mois ou l'année (`-1MO` : le dernier lundi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WeekdayNum {
    pub ordinal: Option<i8>,
    pub weekday: Weekday,
}

impl WeekdayNum {
    /// Chaque `weekday` de la période.
    #[must_use]
    pub const fn every(weekday: Weekday) -> Self {
        Self {
            ordinal: None,
            weekday,
        }
    }

    /// Le `ordinal`-ième `weekday` de la période (négatif : depuis la fin).
    #[must_use]
    pub const fn nth(ordinal: i8, weekday: Weekday) -> Self {
        Self {
            ordinal: Some(ordinal),
            weekday,
        }
    }
}

/// Fin d'une série.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecurrenceEnd {
    /// Sans fin.
    Forever,
    /// Après ce nombre d'occurrences (`COUNT`), début compris.
    Count(u32),
    /// Jusqu'à cette date ou cet instant compris (`UNTIL`) : une date pour
    /// une journée entière, une heure flottante pour un début flottant,
    /// une heure UTC sinon.
    Until(EventTime),
}

/// Partie d'une règle, pour situer une erreur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulePart {
    BySecond,
    ByMinute,
    ByHour,
    ByDay,
    ByMonthDay,
    ByYearDay,
    ByWeekNo,
    ByMonth,
    BySetPos,
}

/// Règle refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RecurrenceRuleError {
    #[error("intervalle hors de 1 à {MAX_RECURRENCE_INTERVAL}")]
    InvalidInterval,
    #[error("nombre d'occurrences nul ou au-delà de {MAX_RECURRENCE_COUNT}")]
    InvalidCount,
    #[error("fin de série (UNTIL) dans un fuseau : UTC, date ou heure flottante attendue")]
    ZonedUntil,
    #[error("valeur hors bornes dans {0:?}")]
    ValueOutOfRange(RulePart),
    #[error("plus de {MAX_RULE_PART_VALUES} valeurs dans {0:?}")]
    TooManyValues(RulePart),
    #[error("{0:?} interdit avec cette fréquence")]
    PartNotAllowed(RulePart),
    #[error("rang de jour (BYDAY) interdit avec cette fréquence")]
    OrdinalNotAllowed,
    #[error("BYSETPOS sans autre partie BYxxx")]
    SetPosAlone,
    #[error("plus de {MAX_RULE_CANDIDATES_PER_PERIOD} occurrences possibles par période")]
    TooDense,
}

/// Règle saisie ou lue, non validée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecurrenceRuleInput {
    pub frequency: Frequency,
    pub interval: u32,
    pub end: RecurrenceEnd,
    pub by_second: Vec<u8>,
    pub by_minute: Vec<u8>,
    pub by_hour: Vec<u8>,
    pub by_day: Vec<WeekdayNum>,
    pub by_month_day: Vec<i8>,
    pub by_year_day: Vec<i16>,
    pub by_week_no: Vec<i8>,
    pub by_month: Vec<u8>,
    pub by_set_pos: Vec<i16>,
    pub week_start: Weekday,
}

impl RecurrenceRuleInput {
    /// Règle de fréquence `frequency`, d'intervalle 1, sans fin ni partie
    /// `BYxxx`, semaine commençant le lundi.
    #[must_use]
    pub const fn new(frequency: Frequency) -> Self {
        Self {
            frequency,
            interval: 1,
            end: RecurrenceEnd::Forever,
            by_second: Vec::new(),
            by_minute: Vec::new(),
            by_hour: Vec::new(),
            by_day: Vec::new(),
            by_month_day: Vec::new(),
            by_year_day: Vec::new(),
            by_week_no: Vec::new(),
            by_month: Vec::new(),
            by_set_pos: Vec::new(),
            week_start: Weekday::Monday,
        }
    }
}

/// Règle de récurrence validée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecurrenceRule(RecurrenceRuleInput);

impl RecurrenceRule {
    /// Règle validée selon RFC 5545 (§ 3.3.10) : intervalle de 1 à
    /// [`MAX_RECURRENCE_INTERVAL`], `COUNT` de 1 à [`MAX_RECURRENCE_COUNT`],
    /// `UNTIL` sans fuseau,
    /// valeurs de chaque partie dans leurs bornes (zéro exclu des parties
    /// signées), au plus [`MAX_RULE_PART_VALUES`] valeurs par partie ;
    /// `BYMONTHDAY` interdit en hebdomadaire, `BYYEARDAY` en quotidien,
    /// hebdomadaire ou mensuel, `BYWEEKNO` hors annuel ; rang de `BYDAY`
    /// seulement en mensuel ou en annuel sans `BYWEEKNO` ; `BYSETPOS`
    /// accompagné d'une autre partie ; au plus
    /// [`MAX_RULE_CANDIDATES_PER_PERIOD`] occurrences possibles par période.
    pub fn new(input: RecurrenceRuleInput) -> Result<Self, RecurrenceRuleError> {
        use Frequency::{Daily, Monthly, Weekly, Yearly};
        use RecurrenceRuleError::{OrdinalNotAllowed, PartNotAllowed};

        if !(1..=MAX_RECURRENCE_INTERVAL).contains(&input.interval) {
            return Err(RecurrenceRuleError::InvalidInterval);
        }
        match &input.end {
            RecurrenceEnd::Count(n) if *n == 0 || *n > MAX_RECURRENCE_COUNT => {
                return Err(RecurrenceRuleError::InvalidCount);
            }
            RecurrenceEnd::Until(EventTime::Zoned { .. }) => {
                return Err(RecurrenceRuleError::ZonedUntil);
            }
            _ => {}
        }

        check_part(RulePart::BySecond, &input.by_second, |v| *v <= 60)?;
        check_part(RulePart::ByMinute, &input.by_minute, |v| *v <= 59)?;
        check_part(RulePart::ByHour, &input.by_hour, |v| *v <= 23)?;
        check_part(RulePart::ByDay, &input.by_day, |v| {
            v.ordinal.is_none_or(|n| signed_in(i16::from(n), 53))
        })?;
        check_part(RulePart::ByMonthDay, &input.by_month_day, |v| {
            signed_in(i16::from(*v), 31)
        })?;
        check_part(RulePart::ByYearDay, &input.by_year_day, |v| {
            signed_in(*v, 366)
        })?;
        check_part(RulePart::ByWeekNo, &input.by_week_no, |v| {
            signed_in(i16::from(*v), 53)
        })?;
        check_part(RulePart::ByMonth, &input.by_month, |v| (1..=12).contains(v))?;
        check_part(RulePart::BySetPos, &input.by_set_pos, |v| {
            signed_in(*v, 366)
        })?;

        let frequency = input.frequency;
        if frequency == Weekly && !input.by_month_day.is_empty() {
            return Err(PartNotAllowed(RulePart::ByMonthDay));
        }
        if matches!(frequency, Daily | Weekly | Monthly) && !input.by_year_day.is_empty() {
            return Err(PartNotAllowed(RulePart::ByYearDay));
        }
        if frequency != Yearly && !input.by_week_no.is_empty() {
            return Err(PartNotAllowed(RulePart::ByWeekNo));
        }
        let ranked = input.by_day.iter().any(|day| day.ordinal.is_some());
        let ranks_allowed =
            frequency == Monthly || (frequency == Yearly && input.by_week_no.is_empty());
        if ranked && !ranks_allowed {
            return Err(OrdinalNotAllowed);
        }
        let other_parts = !(input.by_second.is_empty()
            && input.by_minute.is_empty()
            && input.by_hour.is_empty()
            && input.by_day.is_empty()
            && input.by_month_day.is_empty()
            && input.by_year_day.is_empty()
            && input.by_week_no.is_empty()
            && input.by_month.is_empty());
        if !input.by_set_pos.is_empty() && !other_parts {
            return Err(RecurrenceRuleError::SetPosAlone);
        }
        if candidates_per_period(&input) > MAX_RULE_CANDIDATES_PER_PERIOD {
            return Err(RecurrenceRuleError::TooDense);
        }
        Ok(Self(input))
    }

    /// Les parties de la règle.
    #[must_use]
    pub const fn parts(&self) -> &RecurrenceRuleInput {
        &self.0
    }

    #[must_use]
    pub const fn frequency(&self) -> Frequency {
        self.0.frequency
    }

    #[must_use]
    pub const fn end(&self) -> &RecurrenceEnd {
        &self.0.end
    }

    /// Majorant des occurrences possibles d'une période de la règle (au
    /// moins 1, au plus [`MAX_RULE_CANDIDATES_PER_PERIOD`]).
    #[must_use]
    pub fn candidates_per_period(&self) -> u64 {
        candidates_per_period(&self.0).max(1)
    }

    /// La règle fixe-t-elle l'heure (`BYHOUR`, `BYMINUTE`, `BYSECOND`) ou
    /// répète-t-elle plus d'une fois par jour ?
    #[must_use]
    pub fn sets_time_of_day(&self) -> bool {
        self.0.frequency.is_sub_daily()
            || !self.0.by_hour.is_empty()
            || !self.0.by_minute.is_empty()
            || !self.0.by_second.is_empty()
    }
}

/// Majorant des occurrences qu'une période de la règle fait parcourir au
/// calcul (RFC 5545 § 3.3.10) : jours possibles de la période multipliés
/// par les heures possibles de chaque jour. Les parties `BYxxx` se
/// recoupent, chacune majore donc les jours. Une partie absente qui
/// découle du début de la série (le jour du mois d'une règle mensuelle,
/// l'heure d'une règle quotidienne) ne donne qu'une valeur. Avec
/// `BYSETPOS`, seules les positions demandées sont calculées.
fn candidates_per_period(input: &RecurrenceRuleInput) -> u64 {
    use Frequency::{Daily, Hourly, Minutely, Monthly, Secondly, Weekly, Yearly};
    let count = |values: &[u8]| distinct(values).max(1);
    let (hours, minutes, seconds) = (
        count(&input.by_hour),
        count(&input.by_minute),
        count(&input.by_second),
    );
    let times = match input.frequency {
        Secondly => 1,
        Minutely => seconds,
        Hourly => minutes * seconds,
        Daily | Weekly | Monthly | Yearly => hours * minutes * seconds,
    };

    let no_day_part = input.by_day.is_empty()
        && input.by_month_day.is_empty()
        && input.by_year_day.is_empty()
        && input.by_week_no.is_empty();
    let months = distinct(&input.by_month);
    let days = match input.frequency {
        Secondly | Minutely | Hourly | Daily => 1,
        // Sans jour, le jour du début (de la semaine, du mois, de chacun
        // des mois de l'année).
        Weekly | Monthly if no_day_part => 1,
        Yearly if no_day_part => months.max(1),
        frequency => {
            let yearly = frequency == Yearly;
            let mut days: u64 = match frequency {
                Yearly => 366,
                Monthly => 31,
                _ => 7,
            };
            if yearly && months > 0 {
                days = days.min(31 * months);
            }
            if !input.by_month_day.is_empty() {
                let per_month = distinct(&input.by_month_day);
                days = days.min(if yearly {
                    per_month * if months == 0 { 12 } else { months }
                } else {
                    per_month
                });
            }
            if !input.by_year_day.is_empty() {
                days = days.min(distinct(&input.by_year_day));
            }
            if !input.by_week_no.is_empty() {
                days = days.min(7 * distinct(&input.by_week_no));
            }
            if !input.by_day.is_empty() {
                let mut by_day: Vec<_> = input
                    .by_day
                    .iter()
                    .map(|d| (d.ordinal, d.weekday))
                    .collect();
                by_day.sort_unstable();
                by_day.dedup();
                // Un jour classé (`2TU`) une fois par période, ou par mois
                // d'une règle annuelle limitée à des mois ; sinon chaque
                // semaine de la période.
                let per_day = |ranked: bool| match (frequency, ranked) {
                    (Yearly, true) if months > 0 => months,
                    (_, true) | (Weekly, _) => 1,
                    (Monthly, false) => 5,
                    _ => 53,
                };
                let sum: u64 = by_day
                    .iter()
                    .map(|(ordinal, _)| per_day(ordinal.is_some()))
                    .sum();
                days = days.min(sum);
            }
            days
        }
    };

    let candidates = days * times;
    if input.by_set_pos.is_empty() {
        candidates
    } else {
        candidates.min(distinct(&input.by_set_pos))
    }
}

/// Nombre de valeurs distinctes.
fn distinct<T: Ord + Copy>(values: &[T]) -> u64 {
    let mut values = values.to_vec();
    values.sort_unstable();
    values.dedup();
    u64::try_from(values.len()).unwrap_or(u64::MAX)
}

/// Valeur signée non nulle de -`max` à `max`.
fn signed_in(value: i16, max: i16) -> bool {
    value != 0 && (-max..=max).contains(&value)
}

/// Partie `part` bornée en nombre de valeurs, chacune admise par `valid`.
fn check_part<T>(
    part: RulePart,
    values: &[T],
    valid: impl Fn(&T) -> bool,
) -> Result<(), RecurrenceRuleError> {
    if values.len() > MAX_RULE_PART_VALUES {
        return Err(RecurrenceRuleError::TooManyValues(part));
    }
    if values.iter().all(valid) {
        Ok(())
    } else {
        Err(RecurrenceRuleError::ValueOutOfRange(part))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::time::{Date, DateTime, Time, TimeZoneId};
    use proptest::prelude::*;

    fn rule(input: RecurrenceRuleInput) -> Result<RecurrenceRule, RecurrenceRuleError> {
        RecurrenceRule::new(input)
    }

    fn with(
        frequency: Frequency,
        edit: impl FnOnce(&mut RecurrenceRuleInput),
    ) -> RecurrenceRuleInput {
        let mut input = RecurrenceRuleInput::new(frequency);
        edit(&mut input);
        input
    }

    #[test]
    fn regles_usuelles_acceptees() {
        // Chaque semaine le lundi et le mercredi, dix fois.
        assert!(
            rule(with(Frequency::Weekly, |r| {
                r.by_day = vec![
                    WeekdayNum::every(Weekday::Monday),
                    WeekdayNum::every(Weekday::Wednesday),
                ];
                r.end = RecurrenceEnd::Count(10);
            }))
            .is_ok()
        );
        // Le dernier jour ouvré du mois.
        assert!(
            rule(with(Frequency::Monthly, |r| {
                r.by_day = [
                    Weekday::Monday,
                    Weekday::Tuesday,
                    Weekday::Wednesday,
                    Weekday::Thursday,
                    Weekday::Friday,
                ]
                .map(WeekdayNum::every)
                .to_vec();
                r.by_set_pos = vec![-1];
            }))
            .is_ok()
        );
        // Le 29 février, tous les ans jusqu'en 2040.
        let until = EventTime::Date(Date::new(2040, 12, 31).unwrap());
        assert!(
            rule(with(Frequency::Yearly, |r| {
                r.by_month = vec![2];
                r.by_month_day = vec![29];
                r.end = RecurrenceEnd::Until(until);
            }))
            .is_ok()
        );
        // Le dernier lundi de mai, chaque année.
        assert!(
            rule(with(Frequency::Yearly, |r| {
                r.by_month = vec![5];
                r.by_day = vec![WeekdayNum::nth(-1, Weekday::Monday)];
                r.week_start = Weekday::Sunday;
            }))
            .is_ok()
        );
    }

    #[test]
    fn intervalle_et_nombre_bornes() {
        let bad = |interval| rule(with(Frequency::Daily, |r| r.interval = interval));
        assert_eq!(bad(0), Err(RecurrenceRuleError::InvalidInterval));
        assert_eq!(
            bad(MAX_RECURRENCE_INTERVAL + 1),
            Err(RecurrenceRuleError::InvalidInterval)
        );
        assert!(bad(MAX_RECURRENCE_INTERVAL).is_ok());
        assert_eq!(
            rule(with(Frequency::Daily, |r| r.end = RecurrenceEnd::Count(0))),
            Err(RecurrenceRuleError::InvalidCount)
        );
        // Une série comptée se calcule depuis son début : son nombre est
        // borné, contre une règle démesurée reçue d'un fichier.
        let count = |n| rule(with(Frequency::Daily, |r| r.end = RecurrenceEnd::Count(n)));
        assert!(count(MAX_RECURRENCE_COUNT).is_ok());
        assert_eq!(
            count(MAX_RECURRENCE_COUNT + 1),
            Err(RecurrenceRuleError::InvalidCount)
        );
    }

    #[test]
    fn fin_de_serie_sans_fuseau() {
        let local = DateTime::new(Date::new(2025, 6, 1).unwrap(), Time::MIDNIGHT);
        let zoned = EventTime::Zoned {
            local,
            zone: TimeZoneId::new("Europe/Paris").unwrap(),
        };
        assert_eq!(
            rule(with(Frequency::Daily, |r| r.end = RecurrenceEnd::Until(zoned))),
            Err(RecurrenceRuleError::ZonedUntil)
        );
        for ok in [EventTime::Utc(local), EventTime::Floating(local)] {
            assert!(rule(with(Frequency::Daily, |r| r.end = RecurrenceEnd::Until(ok))).is_ok());
        }
    }

    #[test]
    fn valeurs_hors_bornes() {
        use RecurrenceRuleError::ValueOutOfRange as Out;
        let cases: Vec<(RecurrenceRuleInput, RulePart)> = vec![
            (
                with(Frequency::Daily, |r| r.by_second = vec![61]),
                RulePart::BySecond,
            ),
            (
                with(Frequency::Daily, |r| r.by_minute = vec![60]),
                RulePart::ByMinute,
            ),
            (
                with(Frequency::Daily, |r| r.by_hour = vec![24]),
                RulePart::ByHour,
            ),
            (
                with(Frequency::Monthly, |r| r.by_month_day = vec![0]),
                RulePart::ByMonthDay,
            ),
            (
                with(Frequency::Monthly, |r| r.by_month_day = vec![32]),
                RulePart::ByMonthDay,
            ),
            (
                with(Frequency::Monthly, |r| r.by_month_day = vec![-32]),
                RulePart::ByMonthDay,
            ),
            (
                with(Frequency::Yearly, |r| r.by_year_day = vec![0]),
                RulePart::ByYearDay,
            ),
            (
                with(Frequency::Yearly, |r| r.by_year_day = vec![367]),
                RulePart::ByYearDay,
            ),
            (
                with(Frequency::Yearly, |r| r.by_week_no = vec![54]),
                RulePart::ByWeekNo,
            ),
            (
                with(Frequency::Yearly, |r| r.by_week_no = vec![0]),
                RulePart::ByWeekNo,
            ),
            (
                with(Frequency::Yearly, |r| r.by_month = vec![13]),
                RulePart::ByMonth,
            ),
            (
                with(Frequency::Yearly, |r| r.by_month = vec![0]),
                RulePart::ByMonth,
            ),
            (
                with(Frequency::Monthly, |r| {
                    r.by_day = vec![WeekdayNum::every(Weekday::Monday)];
                    r.by_set_pos = vec![0];
                }),
                RulePart::BySetPos,
            ),
            (
                with(Frequency::Monthly, |r| {
                    r.by_day = vec![WeekdayNum::every(Weekday::Monday)];
                    r.by_set_pos = vec![367];
                }),
                RulePart::BySetPos,
            ),
            (
                with(Frequency::Monthly, |r| {
                    r.by_day = vec![WeekdayNum::nth(0, Weekday::Friday)]
                }),
                RulePart::ByDay,
            ),
            (
                with(Frequency::Yearly, |r| {
                    r.by_day = vec![WeekdayNum::nth(54, Weekday::Friday)]
                }),
                RulePart::ByDay,
            ),
        ];
        for (input, part) in cases {
            assert_eq!(rule(input.clone()), Err(Out(part)), "{input:?}");
        }
        // Seconde intercalaire admise par RFC 5545.
        assert!(rule(with(Frequency::Daily, |r| r.by_second = vec![60])).is_ok());
    }

    #[test]
    fn parties_bornees_en_nombre() {
        let many: Vec<i16> = (1..=366).chain(1..=40).collect();
        assert!(many.len() > MAX_RULE_PART_VALUES);
        assert_eq!(
            rule(with(Frequency::Yearly, |r| r.by_year_day = many)),
            Err(RecurrenceRuleError::TooManyValues(RulePart::ByYearDay))
        );
    }

    #[test]
    fn parties_selon_la_frequence() {
        use RecurrenceRuleError::PartNotAllowed as No;
        assert_eq!(
            rule(with(Frequency::Weekly, |r| r.by_month_day = vec![1])),
            Err(No(RulePart::ByMonthDay))
        );
        for frequency in [Frequency::Daily, Frequency::Weekly, Frequency::Monthly] {
            assert_eq!(
                rule(with(frequency, |r| r.by_year_day = vec![1])),
                Err(No(RulePart::ByYearDay)),
                "{frequency:?}"
            );
        }
        assert!(rule(with(Frequency::Hourly, |r| r.by_year_day = vec![1])).is_ok());
        assert_eq!(
            rule(with(Frequency::Monthly, |r| r.by_week_no = vec![1])),
            Err(No(RulePart::ByWeekNo))
        );
        assert!(rule(with(Frequency::Yearly, |r| r.by_week_no = vec![-1])).is_ok());
    }

    #[test]
    fn rang_de_jour_en_mensuel_ou_annuel() {
        let ranked = vec![WeekdayNum::nth(2, Weekday::Tuesday)];
        for frequency in [Frequency::Daily, Frequency::Weekly, Frequency::Hourly] {
            assert_eq!(
                rule(with(frequency, |r| r.by_day = ranked.clone())),
                Err(RecurrenceRuleError::OrdinalNotAllowed),
                "{frequency:?}"
            );
        }
        assert!(rule(with(Frequency::Monthly, |r| r.by_day = ranked.clone())).is_ok());
        assert!(rule(with(Frequency::Yearly, |r| r.by_day = ranked.clone())).is_ok());
        assert_eq!(
            rule(with(Frequency::Yearly, |r| {
                r.by_day = ranked.clone();
                r.by_week_no = vec![20];
            })),
            Err(RecurrenceRuleError::OrdinalNotAllowed)
        );
    }

    /// Les valeurs de `from` à `to`.
    fn every<T: TryFrom<i32>>(from: i32, to: i32) -> Vec<T> {
        (from..=to).filter_map(|v| T::try_from(v).ok()).collect()
    }

    #[test]
    fn regles_trop_denses_refusees() {
        // Chaque seconde de chaque jour de l'année : 31 millions de
        // calculs par an, depuis le début de la série.
        assert_eq!(
            rule(with(Frequency::Yearly, |r| {
                r.by_year_day = every(1, 366);
                r.by_hour = every(0, 23);
                r.by_minute = every(0, 59);
                r.by_second = every(0, 59);
            })),
            Err(RecurrenceRuleError::TooDense)
        );
        // Chaque minute de chaque jour du mois.
        assert_eq!(
            rule(with(Frequency::Monthly, |r| {
                r.by_month_day = every(1, 31);
                r.by_hour = every(0, 23);
                r.by_minute = every(0, 59);
            })),
            Err(RecurrenceRuleError::TooDense)
        );
        // Chaque heure de chaque jour de l'année.
        assert_eq!(
            rule(with(Frequency::Yearly, |r| {
                r.by_year_day = every(1, 366);
                r.by_hour = every(0, 23);
            })),
            Err(RecurrenceRuleError::TooDense)
        );
        // Chaque seconde de la journée.
        assert_eq!(
            rule(with(Frequency::Daily, |r| {
                r.by_hour = every(0, 23);
                r.by_minute = every(0, 59);
                r.by_second = every(0, 59);
            })),
            Err(RecurrenceRuleError::TooDense)
        );
    }

    #[test]
    fn regles_denses_mais_usuelles_acceptees() {
        let ok = |input: RecurrenceRuleInput| {
            let result = rule(input.clone());
            assert!(result.is_ok(), "{input:?} : {result:?}");
        };
        // Chaque minute de la journée.
        ok(with(Frequency::Daily, |r| {
            r.by_hour = every(0, 23);
            r.by_minute = every(0, 59);
        }));
        // Toutes les cinq minutes, toute la semaine.
        ok(with(Frequency::Weekly, |r| {
            r.by_day = Weekday::ALL.map(WeekdayNum::every).to_vec();
            r.by_hour = every(0, 23);
            r.by_minute = (0..60).step_by(5).collect();
        }));
        // Toutes les demi-heures, chaque jour du mois.
        ok(with(Frequency::Monthly, |r| {
            r.by_month_day = every(1, 31);
            r.by_hour = every(0, 23);
            r.by_minute = vec![0, 30];
        }));
        // Chaque jour de l'année, matin et soir.
        ok(with(Frequency::Yearly, |r| {
            r.by_year_day = every(1, 366);
            r.by_hour = vec![8, 20];
        }));
        // Le 15 juin, tous les quarts d'heure : un seul jour par an.
        ok(with(Frequency::Yearly, |r| {
            r.by_month = vec![6];
            r.by_month_day = vec![15];
            r.by_hour = every(0, 23);
            r.by_minute = vec![0, 15, 30, 45];
        }));
        // Chaque mois, toutes les heures : le jour du mois vient du début,
        // un seul par mois.
        ok(with(Frequency::Yearly, |r| {
            r.by_month = every(1, 12);
            r.by_hour = every(0, 23);
        }));
        // Le 2e mardi du mois, toutes les dix minutes.
        ok(with(Frequency::Monthly, |r| {
            r.by_day = vec![WeekdayNum::nth(2, Weekday::Tuesday)];
            r.by_hour = every(0, 23);
            r.by_minute = (0..60).step_by(10).collect();
        }));
        // Chaque seconde d'une heure : une règle plus fine que le jour.
        ok(with(Frequency::Hourly, |r| {
            r.by_hour = every(0, 23);
            r.by_minute = every(0, 59);
            r.by_second = every(0, 59);
        }));
        // Une position choisie parmi beaucoup : seule la position est
        // calculée.
        ok(with(Frequency::Yearly, |r| {
            r.by_year_day = every(1, 366);
            r.by_hour = every(0, 23);
            r.by_minute = every(0, 59);
            r.by_set_pos = vec![1, -1];
        }));
        // Des doublons ne comptent qu'une fois.
        ok(with(Frequency::Daily, |r| {
            r.by_hour = every(0, 23).into_iter().chain(every(0, 23)).collect();
            r.by_minute = every(0, 59).into_iter().chain(every(0, 59)).collect();
        }));
    }

    #[test]
    fn position_accompagnee() {
        assert_eq!(
            rule(with(Frequency::Monthly, |r| r.by_set_pos = vec![1])),
            Err(RecurrenceRuleError::SetPosAlone)
        );
    }

    #[test]
    fn heure_fixee_par_la_regle() {
        assert!(
            !rule(RecurrenceRuleInput::new(Frequency::Daily))
                .unwrap()
                .sets_time_of_day()
        );
        assert!(
            rule(RecurrenceRuleInput::new(Frequency::Hourly))
                .unwrap()
                .sets_time_of_day()
        );
        assert!(
            rule(with(Frequency::Daily, |r| r.by_hour = vec![9]))
                .unwrap()
                .sets_time_of_day()
        );
        assert!(
            rule(with(Frequency::Daily, |r| r.by_minute = vec![30]))
                .unwrap()
                .sets_time_of_day()
        );
        assert!(
            rule(with(Frequency::Daily, |r| r.by_second = vec![1]))
                .unwrap()
                .sets_time_of_day()
        );
    }

    proptest! {
        #[test]
        fn jour_du_mois_borne(day in any::<i8>()) {
            let result = rule(with(Frequency::Monthly, |r| r.by_month_day = vec![day]));
            prop_assert_eq!(result.is_ok(), day != 0 && (-31..=31).contains(&day));
        }

        #[test]
        fn position_bornee(pos in any::<i16>()) {
            let result = rule(with(Frequency::Monthly, |r| {
                r.by_month_day = vec![1];
                r.by_set_pos = vec![pos];
            }));
            prop_assert_eq!(result.is_ok(), pos != 0 && (-366..=366).contains(&pos));
        }
    }
}
