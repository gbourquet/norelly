//! Objet d'agenda : un événement, ou une série et ses occurrences
//! modifiées, qui partagent le même `UID` (la ressource d'un serveur
//! CalDAV, RFC 4791 § 4.1).

use std::collections::HashSet;

use super::event::{Event, EventEnd, EventTime};
use super::recurrence::{Frequency, RecurrenceEnd, RecurrenceRule};
use super::time::{Instant, SECONDS_PER_DAY};

/// Occurrences modifiées (`RECURRENCE-ID`) au plus par série.
pub const MAX_OVERRIDES: usize = 1000;

/// Objet refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CalendarObjectError {
    #[error("objet sans événement")]
    Empty,
    #[error("événements de UID différents")]
    UidMismatch,
    #[error("événement principal avec RECURRENCE-ID")]
    MasterIsOverride,
    #[error("occurrence modifiée sans RECURRENCE-ID")]
    OverrideWithoutRecurrenceId,
    #[error("deux occurrences modifiées pour la même date")]
    DuplicateOverride,
    #[error("plus de {MAX_OVERRIDES} occurrences modifiées")]
    TooManyOverrides,
    #[error("occurrence modifiée d'une autre forme que la série")]
    OverrideKindMismatch,
}

/// Un événement, ou une série avec ses occurrences modifiées. Une
/// occurrence modifiée peut venir sans sa série (invitation à une seule
/// occurrence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarObject {
    master: Option<Event>,
    overrides: Vec<Event>,
}

impl CalendarObject {
    /// Objet validé : au moins un événement, tous du même `UID` ;
    /// l'événement principal sans `RECURRENCE-ID`, chaque occurrence
    /// modifiée avec le sien, de la forme du début de la série, sans
    /// doublon, au plus [`MAX_OVERRIDES`].
    pub fn new(master: Option<Event>, overrides: Vec<Event>) -> Result<Self, CalendarObjectError> {
        let Some(first) = master.as_ref().or(overrides.first()) else {
            return Err(CalendarObjectError::Empty);
        };
        let uid = first.uid();
        if master.as_ref().is_some_and(|m| m.recurrence_id().is_some()) {
            return Err(CalendarObjectError::MasterIsOverride);
        }
        if overrides.len() > MAX_OVERRIDES {
            return Err(CalendarObjectError::TooManyOverrides);
        }
        let mut seen = HashSet::<&EventTime>::new();
        for event in &overrides {
            if event.uid() != uid {
                return Err(CalendarObjectError::UidMismatch);
            }
            let Some(original) = event.recurrence_id() else {
                return Err(CalendarObjectError::OverrideWithoutRecurrenceId);
            };
            if master
                .as_ref()
                .is_some_and(|m| m.start().kind() != original.kind())
            {
                return Err(CalendarObjectError::OverrideKindMismatch);
            }
            if !seen.insert(original) {
                return Err(CalendarObjectError::DuplicateOverride);
            }
        }
        Ok(Self { master, overrides })
    }

    /// Un événement seul.
    pub fn single(event: Event) -> Result<Self, CalendarObjectError> {
        Self::new(Some(event), Vec::new())
    }

    /// L'objet dont chaque événement retenu par `chosen` attend de
    /// nouvelles réponses ([`Event::awaiting_responses`]).
    #[must_use]
    pub fn awaiting_responses(&self, mut chosen: impl FnMut(&Event) -> bool) -> Self {
        let mut reset = |event: &Event| {
            if chosen(event) {
                event.awaiting_responses()
            } else {
                event.clone()
            }
        };
        Self {
            master: self.master.as_ref().map(&mut reset),
            overrides: self.overrides.iter().map(reset).collect(),
        }
    }

    /// L'objet sans aucune marque propre au poste (lien vers un mail,
    /// invitation reçue : [`Event::without_local_marks`]).
    #[must_use]
    pub fn without_local_marks(&self) -> Self {
        Self {
            master: self.master.as_ref().map(Event::without_local_marks),
            overrides: self
                .overrides
                .iter()
                .map(Event::without_local_marks)
                .collect(),
        }
    }

    /// L'objet dont chaque événement prend les marques propres au poste de
    /// l'événement de même `RECURRENCE-ID` de `other`
    /// ([`Event::with_local_marks_of`]), et n'en garde aucune sinon.
    #[must_use]
    pub fn with_local_marks_of(&self, other: Option<&Self>) -> Self {
        let mark = |event: &Event| {
            let mine = other.and_then(|o| {
                o.master
                    .iter()
                    .chain(&o.overrides)
                    .find(|e| e.recurrence_id() == event.recurrence_id())
            });
            match mine {
                Some(mine) => event.with_local_marks_of(mine),
                None => event.without_local_marks(),
            }
        };
        Self {
            master: self.master.as_ref().map(mark),
            overrides: self.overrides.iter().map(mark).collect(),
        }
    }

    /// L'objet dont aucun événement n'a de rappel
    /// ([`Event::without_reminders`]).
    #[must_use]
    pub fn without_reminders(&self) -> Self {
        Self {
            master: self.master.as_ref().map(Event::without_reminders),
            overrides: self
                .overrides
                .iter()
                .map(Event::without_reminders)
                .collect(),
        }
    }

    /// `UID` commun.
    #[must_use]
    pub fn uid(&self) -> &str {
        self.master
            .iter()
            .chain(&self.overrides)
            .next()
            .map_or("", Event::uid)
    }

    #[must_use]
    pub const fn master(&self) -> Option<&Event> {
        self.master.as_ref()
    }

    #[must_use]
    pub fn overrides(&self) -> &[Event] {
        &self.overrides
    }

    /// Plage où peuvent tomber les occurrences de l'objet, quels que
    /// soient les fuseaux, calculée sans eux : elle sert au stockage à
    /// retrouver les objets d'une période, que le développement
    /// ([`crate::ports::RecurrenceExpander`]) filtre ensuite exactement.
    ///
    /// Les heures murales sont lues comme si elles étaient en UTC (un
    /// décalage fait moins d'un jour), la plage élargie de
    /// [`SPAN_MARGIN_DAYS`] jours de chaque côté. Elle va du plus tôt des
    /// débuts (événement principal, `RDATE`, occurrences modifiées) à la
    /// fin de la dernière occurrence possible : fin de l'événement, de la
    /// dernière `RDATE`, ou de la dernière occurrence de la règle quand
    /// elle se borne sans calcul (`UNTIL` ; `COUNT` d'une règle à une
    /// occurrence au moins par période : [`last_rule_start`]). Sinon, ou
    /// pour une série sans fin, la plage n'a pas de fin (`None`).
    #[must_use]
    pub fn span(&self) -> ObjectSpan {
        let mut low = i64::MAX;
        let mut high = Some(i64::MIN);
        for event in self.master.iter().chain(&self.overrides) {
            let (event_low, event_high) = event_span(event);
            low = low.min(event_low);
            high = high.zip(event_high).map(|(a, b)| a.max(b));
        }
        let margin = SPAN_MARGIN_DAYS * SECONDS_PER_DAY;
        ObjectSpan {
            start: Instant::saturating_from_unix_seconds(low.saturating_sub(margin)),
            end: high.map(|h| Instant::saturating_from_unix_seconds(h.saturating_add(margin))),
        }
    }
}

/// Marge ajoutée de part et d'autre de la plage d'un objet, en jours :
/// couvre le décalage d'un fuseau (moins d'un jour) au début et à la fin
/// d'une occurrence, et un passage à l'heure d'été.
pub const SPAN_MARGIN_DAYS: i64 = 3;

/// Plage où peuvent tomber les occurrences d'un objet
/// ([`CalendarObject::span`]) : de `start` à `end`, sans fin si `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectSpan {
    pub start: Instant,
    pub end: Option<Instant>,
}

/// Secondes de l'heure murale `time` comme si elle était en UTC (une date
/// seule : à minuit).
fn wall_seconds(time: &EventTime) -> i64 {
    match time {
        EventTime::Date(date) => date.days_since_epoch() * SECONDS_PER_DAY,
        EventTime::Floating(local) | EventTime::Utc(local) | EventTime::Zoned { local, .. } => {
            local.seconds_since_epoch()
        }
    }
}

/// Durée d'une occurrence en heure murale : fin moins début, durée
/// donnée, ou par défaut un jour (journée entière) ou rien.
fn wall_duration(event: &Event) -> i64 {
    let input = event.input();
    match &input.end {
        None if event.is_all_day() => SECONDS_PER_DAY,
        None => 0,
        Some(EventEnd::At(end)) => (wall_seconds(end) - wall_seconds(&input.start)).max(0),
        Some(EventEnd::Duration(duration)) => {
            i64::from(duration.days()) * SECONDS_PER_DAY + i64::from(duration.seconds())
        }
    }
}

/// Premier début et fin de la dernière occurrence possible d'un événement,
/// en heure murale ; fin `None` si elle ne se borne pas sans calcul.
fn event_span(event: &Event) -> (i64, Option<i64>) {
    let input = event.input();
    let start = wall_seconds(&input.start);
    let mut low = start;
    let mut high = start;
    for rdate in &input.rdates {
        let at = wall_seconds(rdate);
        low = low.min(at);
        high = high.max(at);
    }
    let high = match &input.rule {
        None => Some(high),
        Some(rule) => last_rule_start(rule, start).map(|last| last.max(high)),
    };
    (low, high.map(|h| h.saturating_add(wall_duration(event))))
}

/// Début (heure murale) de la dernière occurrence possible d'une règle
/// commencée à `start`, quand il se borne sans développer :
/// - `UNTIL` : cette date ;
/// - `COUNT` sans partie `BYxxx`, à la seconde, minute, heure, au jour ou
///   à la semaine : une occurrence par période, la dernière
///   `COUNT - 1` périodes après le début ;
/// - `COUNT` d'une règle quotidienne ou hebdomadaire dont la seule partie
///   est `BYDAY` sans rang : au moins une occurrence toutes les
///   `INTERVAL` semaines, la dernière au plus `COUNT × INTERVAL` semaines
///   après le début.
///
/// Toute autre règle (sans fin, mensuelle, annuelle, autres parties) :
/// `None`.
fn last_rule_start(rule: &RecurrenceRule, start: i64) -> Option<i64> {
    const WEEK: i64 = 7 * SECONDS_PER_DAY;
    let count = match rule.end() {
        RecurrenceEnd::Forever => return None,
        RecurrenceEnd::Until(until) => return Some(wall_seconds(until).max(start)),
        RecurrenceEnd::Count(count) => i64::from(*count),
    };
    let parts = rule.parts();
    let interval = i64::from(parts.interval);
    let other_parts = !(parts.by_second.is_empty()
        && parts.by_minute.is_empty()
        && parts.by_hour.is_empty()
        && parts.by_month_day.is_empty()
        && parts.by_year_day.is_empty()
        && parts.by_week_no.is_empty()
        && parts.by_month.is_empty()
        && parts.by_set_pos.is_empty());
    let period = match parts.frequency {
        Frequency::Secondly => 1,
        Frequency::Minutely => 60,
        Frequency::Hourly => 3600,
        Frequency::Daily => SECONDS_PER_DAY,
        Frequency::Weekly => WEEK,
        Frequency::Monthly | Frequency::Yearly => return None,
    };
    if other_parts {
        return None;
    }
    let after = if parts.by_day.is_empty() {
        (count - 1).saturating_mul(interval).saturating_mul(period)
    } else if matches!(parts.frequency, Frequency::Daily | Frequency::Weekly)
        && parts.by_day.iter().all(|day| day.ordinal.is_none())
    {
        count.saturating_mul(interval).saturating_mul(WEEK)
    } else {
        return None;
    };
    Some(start.saturating_add(after))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
    use crate::calendar::event::{EventDuration, EventEnd, EventInput};
    use crate::calendar::recurrence::{
        Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
    };
    use crate::calendar::time::{SECONDS_PER_DAY, Weekday};

    fn series() -> Event {
        let mut input = EventInput::new("serie@norelly", paris(wall(day(2025, 6, 2), 10, 0)));
        input.rule =
            Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
        Event::new(input, &ZoneTable).unwrap()
    }

    fn moved(uid: &str, original: EventTime) -> Event {
        let mut input = EventInput::new(uid, paris(wall(day(2025, 6, 10), 14, 0)));
        input.recurrence_id = Some(original);
        Event::new(input, &ZoneTable).unwrap()
    }

    #[test]
    fn serie_et_occurrences_modifiees() {
        let original = paris(wall(day(2025, 6, 9), 10, 0));
        let object =
            CalendarObject::new(Some(series()), vec![moved("serie@norelly", original)]).unwrap();
        assert_eq!(object.uid(), "serie@norelly");
        assert_eq!(object.overrides().len(), 1);
        assert!(object.master().is_some());
        // Occurrence seule, sans sa série.
        let alone = CalendarObject::new(
            None,
            vec![moved("serie@norelly", paris(wall(day(2025, 6, 9), 10, 0)))],
        )
        .unwrap();
        assert_eq!(alone.uid(), "serie@norelly");
        assert!(CalendarObject::single(series()).is_ok());
    }

    /// Secondes de l'heure murale `d` à `h` h, comme si elle était en UTC.
    fn secs(d: crate::calendar::time::Date, h: u8) -> i64 {
        wall(d, h, 0).seconds_since_epoch()
    }

    fn span_of(master: Option<Event>, overrides: Vec<Event>) -> (i64, Option<i64>) {
        let span = CalendarObject::new(master, overrides).unwrap().span();
        (
            span.start.unix_seconds(),
            span.end.map(Instant::unix_seconds),
        )
    }

    fn event(input: EventInput) -> Event {
        Event::new(input, &ZoneTable).unwrap()
    }

    fn with_rule(
        mut input: EventInput,
        frequency: Frequency,
        tune: impl FnOnce(&mut RecurrenceRuleInput),
    ) -> Event {
        let mut rule = RecurrenceRuleInput::new(frequency);
        tune(&mut rule);
        input.rule = Some(RecurrenceRule::new(rule).unwrap());
        event(input)
    }

    const MARGIN: i64 = SPAN_MARGIN_DAYS * SECONDS_PER_DAY;
    const WEEK: i64 = 7 * SECONDS_PER_DAY;

    #[test]
    fn plage_d_un_evenement_simple() {
        let mut input = EventInput::new("simple@norelly", paris(wall(day(2025, 6, 2), 10, 0)));
        input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
        assert_eq!(
            span_of(Some(event(input.clone())), vec![]),
            (
                secs(day(2025, 6, 2), 10) - MARGIN,
                Some(secs(day(2025, 6, 2), 11) + MARGIN)
            )
        );
        // Durée en jours et secondes.
        input.end = Some(EventEnd::Duration(EventDuration::new(1, 3600).unwrap()));
        assert_eq!(
            span_of(Some(event(input)), vec![]).1,
            Some(secs(day(2025, 6, 3), 11) + MARGIN)
        );
        // Journée entière sans fin : un jour.
        let all_day = EventInput::new("jour@norelly", EventTime::Date(day(2025, 6, 2)));
        assert_eq!(
            span_of(Some(event(all_day)), vec![]),
            (
                secs(day(2025, 6, 2), 0) - MARGIN,
                Some(secs(day(2025, 6, 3), 0) + MARGIN)
            )
        );
    }

    #[test]
    fn plage_d_une_serie() {
        let start = || {
            let mut input = EventInput::new("serie@norelly", paris(wall(day(2025, 6, 2), 10, 0)));
            input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
            input
        };
        let low = secs(day(2025, 6, 2), 10) - MARGIN;
        // Sans fin.
        assert_eq!(
            span_of(Some(with_rule(start(), Frequency::Weekly, |_| {})), vec![]),
            (low, None)
        );
        // Jusqu'à une date : la dernière occurrence peut y commencer.
        let until = EventTime::Utc(wall(day(2025, 9, 1), 8, 0));
        let series = with_rule(start(), Frequency::Daily, |r| {
            r.end = RecurrenceEnd::Until(until);
        });
        assert_eq!(
            span_of(Some(series), vec![]),
            (low, Some(secs(day(2025, 9, 1), 9) + MARGIN))
        );
        // Nombre d'occurrences, une par période.
        let series = with_rule(start(), Frequency::Weekly, |r| {
            r.interval = 2;
            r.end = RecurrenceEnd::Count(3);
        });
        assert_eq!(
            span_of(Some(series), vec![]),
            (low, Some(secs(day(2025, 6, 2), 11) + 4 * WEEK + MARGIN))
        );
        // Jours de la semaine : au moins une occurrence par semaine.
        let series = with_rule(start(), Frequency::Weekly, |r| {
            r.by_day = vec![
                WeekdayNum::every(Weekday::Monday),
                WeekdayNum::every(Weekday::Wednesday),
            ];
            r.end = RecurrenceEnd::Count(6);
        });
        assert_eq!(
            span_of(Some(series), vec![]),
            (low, Some(secs(day(2025, 6, 2), 11) + 6 * WEEK + MARGIN))
        );
        let series = with_rule(start(), Frequency::Daily, |r| {
            r.interval = 2;
            r.by_day = vec![WeekdayNum::every(Weekday::Friday)];
            r.end = RecurrenceEnd::Count(3);
        });
        assert_eq!(
            span_of(Some(series), vec![]),
            (low, Some(secs(day(2025, 6, 2), 11) + 6 * WEEK + MARGIN))
        );
        // Mensuel, ou autre partie BYxxx : fin non bornée sans calcul.
        let series = with_rule(start(), Frequency::Monthly, |r| {
            r.end = RecurrenceEnd::Count(3);
        });
        assert_eq!(span_of(Some(series), vec![]), (low, None));
        let series = with_rule(start(), Frequency::Weekly, |r| {
            r.by_month = vec![1];
            r.end = RecurrenceEnd::Count(3);
        });
        assert_eq!(span_of(Some(series), vec![]), (low, None));
    }

    #[test]
    fn plage_avec_dates_ajoutees_et_occurrences_modifiees() {
        // RDATE avant et après le début, sans règle.
        let mut input = EventInput::new("rdate@norelly", paris(wall(day(2025, 6, 2), 10, 0)));
        input.rdates = vec![
            paris(wall(day(2025, 5, 1), 10, 0)),
            paris(wall(day(2025, 7, 1), 10, 0)),
        ];
        assert_eq!(
            span_of(Some(event(input)), vec![]),
            (
                secs(day(2025, 5, 1), 10) - MARGIN,
                Some(secs(day(2025, 7, 1), 10) + MARGIN)
            )
        );
        // Occurrence déplacée au-delà de la fin de la série.
        let series = with_rule(
            EventInput::new("serie@norelly", paris(wall(day(2025, 6, 2), 10, 0))),
            Frequency::Weekly,
            |r| r.end = RecurrenceEnd::Count(2),
        );
        let mut far = EventInput::new("serie@norelly", paris(wall(day(2025, 8, 1), 14, 0)));
        far.recurrence_id = Some(paris(wall(day(2025, 6, 9), 10, 0)));
        assert_eq!(
            span_of(Some(series), vec![event(far.clone())]),
            (
                secs(day(2025, 6, 2), 10) - MARGIN,
                Some(secs(day(2025, 8, 1), 14) + MARGIN)
            )
        );
        // Occurrence seule.
        assert_eq!(
            span_of(None, vec![event(far)]),
            (
                secs(day(2025, 8, 1), 14) - MARGIN,
                Some(secs(day(2025, 8, 1), 14) + MARGIN)
            )
        );
    }

    #[test]
    fn plage_bornee_aux_instants_representables() {
        let first = EventInput::new("an1@norelly", EventTime::Date(day(1, 1, 1)));
        let last = EventInput::new("an9999@norelly", EventTime::Date(day(9999, 12, 31)));
        let early = span_of(Some(event(first)), vec![]);
        assert_eq!(early.0, secs(day(1, 1, 1), 0));
        let late = span_of(Some(event(last)), vec![]);
        assert_eq!(
            late.1,
            Some(wall(day(9999, 12, 31), 23, 59).seconds_since_epoch() + 59)
        );
    }

    #[test]
    fn objets_refuses() {
        let original = || paris(wall(day(2025, 6, 9), 10, 0));
        assert_eq!(
            CalendarObject::new(None, vec![]),
            Err(CalendarObjectError::Empty)
        );
        assert_eq!(
            CalendarObject::new(Some(series()), vec![moved("autre@norelly", original())]),
            Err(CalendarObjectError::UidMismatch)
        );
        assert_eq!(
            CalendarObject::new(Some(moved("serie@norelly", original())), vec![]),
            Err(CalendarObjectError::MasterIsOverride)
        );
        assert_eq!(
            CalendarObject::new(Some(series()), vec![series()]),
            Err(CalendarObjectError::OverrideWithoutRecurrenceId)
        );
        assert_eq!(
            CalendarObject::new(
                Some(series()),
                vec![
                    moved("serie@norelly", original()),
                    moved("serie@norelly", original())
                ]
            ),
            Err(CalendarObjectError::DuplicateOverride)
        );
        let utc = EventTime::Utc(wall(day(2025, 6, 9), 8, 0));
        assert!(CalendarObject::new(Some(series()), vec![moved("serie@norelly", utc)]).is_ok());

        let mut all_day = EventInput::new("serie@norelly", EventTime::Date(day(2025, 6, 9)));
        all_day.recurrence_id = Some(EventTime::Date(day(2025, 6, 9)));
        let all_day = Event::new(all_day, &ZoneTable).unwrap();
        assert_eq!(
            CalendarObject::new(Some(series()), vec![all_day]),
            Err(CalendarObjectError::OverrideKindMismatch)
        );

        let many: Vec<Event> = (0..=MAX_OVERRIDES)
            .map(|i| {
                let local = wall(day(2025, 6, 9), 10, 0)
                    .add_seconds(i64::try_from(i).unwrap() * 604_800)
                    .unwrap();
                moved("serie@norelly", paris(local))
            })
            .collect();
        assert_eq!(
            CalendarObject::new(Some(series()), many),
            Err(CalendarObjectError::TooManyOverrides)
        );
    }
}
