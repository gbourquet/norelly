//! Occurrences d'un objet d'agenda par `calcard-next`
//! (`expand_dates_between`), bornées en période et en nombre.
//!
//! `calcard-next` parcourt une règle depuis le début de la série, et toutes
//! les occurrences possibles de chaque période de la règle, même avant la
//! période demandée. Pour une règle sans `COUNT`, le début est d'abord
//! avancé d'un nombre entier de périodes de la règle jusque peu avant la
//! période demandée, ce qui laisse les occurrences de la période
//! inchangées et borne le calcul :
//! - fréquence hebdomadaire ou plus fine : même grille d'heures murales,
//!   mêmes jours de la semaine ;
//! - mensuelle ou annuelle : le début passe au 1er du mois (au 1er janvier)
//!   d'un mois (d'une année) de la règle, à la même heure, et les jours que
//!   la règle tirait du début (le jour du mois, le mois) y sont écrits.
//!
//! Le nombre d'occurrences possibles par période est borné par le domaine
//! ([`norelly_domain::calendar::recurrence::MAX_RULE_CANDIDATES_PER_PERIOD`]),
//! une règle comptée aussi
//! ([`norelly_domain::calendar::recurrence::MAX_RECURRENCE_COUNT`]). Une
//! série comptée part toujours de son début, et `calcard-next` cherche
//! une occurrence suivante jusqu'à cent mille périodes vides : le domaine
//! estime ce travail et les cas d'usage n'appellent ce calcul que dans le
//! budget d'un passage ([`norelly_domain::calendar::cost`]).

use calcard_next::icalendar::dates::TimeOrDelta;
use jiff::Zoned;
use norelly_domain::calendar::cost::MAX_REBASE_LEAD_SECONDS;
use norelly_domain::calendar::event::{EventDuration, EventEnd, EventInput, EventTime};
use norelly_domain::calendar::expansion::{
    Expansion, ExpansionError, ExpansionRange, Occurrence, OccurrenceLimit, OccurrenceSource,
};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd, RecurrenceRule};
use norelly_domain::calendar::time::{Date, DateTime, Instant, SECONDS_PER_DAY, TimeZoneId};

use crate::JiffTimeZones;
use crate::codec::{new_calendar, push_event};
use crate::convert::calcard_zone;
use crate::zones::{from_civil, from_civil_date};

/// Marge avant la période, en plus de la durée de l'événement : plus que
/// tout décalage UTC (moins d'un jour), pour que l'occurrence du début
/// avancé ne recoupe jamais la période.
const REBASE_MARGIN: i64 = 2 * SECONDS_PER_DAY;

/// Marge de plus pour une règle mensuelle ou annuelle : une semaine
/// numérotée (`BYWEEKNO`) déborde de quelques jours sur l'année voisine.
const CALENDAR_REBASE_MARGIN: i64 = 7 * SECONDS_PER_DAY;

// Le coût estimé par le domaine suppose un début avancé jusqu'à au plus
// cette avance (plus une période de la règle) avant la période demandée.
const _: () = assert!(REBASE_MARGIN + CALENDAR_REBASE_MARGIN <= MAX_REBASE_LEAD_SECONDS);

pub(crate) fn expand(
    object: &CalendarObject,
    range: ExpansionRange,
    limit: OccurrenceLimit,
    floating_zone: &TimeZoneId,
) -> Result<Expansion, ExpansionError> {
    expand_with(object, range, limit, floating_zone, true)
}

/// [`expand`], le début de la série avancé (`rebased`) ou non (la
/// référence des tests).
fn expand_with(
    object: &CalendarObject,
    range: ExpansionRange,
    limit: OccurrenceLimit,
    floating_zone: &TimeZoneId,
    rebased: bool,
) -> Result<Expansion, ExpansionError> {
    let floating = calcard_zone(floating_zone).ok_or(ExpansionError::UnknownTimeZone)?;
    let events = object.master().into_iter().chain(object.overrides());
    for event in events {
        let input = event.input();
        let times = std::iter::once(&input.start)
            .chain(match &input.end {
                Some(EventEnd::At(end)) => Some(end),
                _ => None,
            })
            .chain(&input.rdates)
            .chain(&input.exdates)
            .chain(&input.recurrence_id);
        for zone in times.filter_map(EventTime::zone) {
            calcard_zone(zone).ok_or(ExpansionError::UnknownTimeZone)?;
        }
    }

    let mut calendar = new_calendar();
    let mut sources = Vec::new();
    if let Some(master) = object.master() {
        let input = if rebased {
            rebase(master.input(), range, floating_zone)?
        } else {
            master.input().clone()
        };
        sources.push((
            push_event(&mut calendar, &input, false),
            OccurrenceSource::Master,
        ));
    }
    for (index, event) in object.overrides().iter().enumerate() {
        let id = push_event(&mut calendar, event.input(), false);
        sources.push((id, OccurrenceSource::Override(index)));
    }

    let start = timestamp(range.start())?;
    let end = timestamp(range.end())?;
    let expanded = calendar.expand_dates_between(floating, start, end, limit.get() + 1);
    if !expanded.errors.is_empty() {
        return Err(ExpansionError::InvalidSeries);
    }

    let mut occurrences = Vec::with_capacity(expanded.events.len());
    for event in expanded.events {
        let source = sources
            .iter()
            .find(|(id, _)| *id == event.comp_id)
            .map(|(_, source)| *source)
            .ok_or(ExpansionError::InvalidSeries)?;
        let start = instant(event.start.timestamp())?;
        let end = match &event.end {
            TimeOrDelta::Time(end) => instant(end.timestamp())?,
            TimeOrDelta::Delta(delta) => start
                .checked_add(delta.as_secs())
                .ok_or(ExpansionError::InvalidSeries)?,
        };
        let recurrence_id = match source {
            OccurrenceSource::Override(index) => object
                .overrides()
                .get(index)
                .and_then(|o| o.recurrence_id().cloned()),
            OccurrenceSource::Master => {
                match (&event.series_comp_id, &event.recurrence_id, object.master()) {
                    (Some(_), Some(original), Some(master)) => Some(
                        recurrence_time(original, master.start())
                            .ok_or(ExpansionError::InvalidSeries)?,
                    ),
                    _ => None,
                }
            }
        };
        occurrences.push(Occurrence {
            recurrence_id,
            start,
            end,
            source,
        });
    }
    Ok(Expansion::bounded(occurrences, limit))
}

fn timestamp(instant: Instant) -> Result<jiff::Timestamp, ExpansionError> {
    jiff::Timestamp::from_second(instant.unix_seconds()).map_err(|_| ExpansionError::InvalidSeries)
}

fn instant(timestamp: jiff::Timestamp) -> Result<Instant, ExpansionError> {
    Instant::from_unix_seconds(timestamp.as_second()).map_err(|_| ExpansionError::InvalidSeries)
}

/// Clé d'une occurrence engendrée, dans la forme du début de la série :
/// l'heure murale de son instant dans le fuseau de la série (le fuseau
/// flottant pour une date seule ou une heure flottante).
fn recurrence_time(original: &Zoned, start: &EventTime) -> Option<EventTime> {
    Some(match start {
        EventTime::Date(_) => EventTime::Date(from_civil_date(original.date())?),
        EventTime::Floating(_) => EventTime::Floating(from_civil(original.datetime())?),
        EventTime::Utc(_) => EventTime::Utc(from_civil(
            original
                .timestamp()
                .to_zoned(jiff::tz::TimeZone::UTC)
                .datetime(),
        )?),
        EventTime::Zoned { zone, .. } => EventTime::Zoned {
            local: from_civil(original.datetime())?,
            zone: zone.clone(),
        },
    })
}

/// Heure murale d'un début, en secondes comme si elle était en UTC.
fn wall_seconds(time: &EventTime) -> i64 {
    match time {
        EventTime::Date(date) => date.days_since_epoch() * SECONDS_PER_DAY,
        EventTime::Floating(local) | EventTime::Utc(local) | EventTime::Zoned { local, .. } => {
            local.seconds_since_epoch()
        }
    }
}

/// Même heure, décalée de `seconds` secondes d'heure murale.
fn shifted(time: &EventTime, seconds: i64) -> Option<EventTime> {
    let shift = |local: &DateTime| local.add_seconds(seconds);
    Some(match time {
        EventTime::Date(date) => EventTime::Date(date.add_days(seconds / SECONDS_PER_DAY)?),
        EventTime::Floating(local) => EventTime::Floating(shift(local)?),
        EventTime::Utc(local) => EventTime::Utc(shift(local)?),
        EventTime::Zoned { local, zone } => EventTime::Zoned {
            local: shift(local)?,
            zone: zone.clone(),
        },
    })
}

/// La série `input`, son début avancé jusque peu avant `range` si sa
/// règle le permet (voir le module). Sa fin devient une durée équivalente
/// (jours nominaux d'une journée entière, secondes exactes sinon, comme
/// `calcard-next` les compte) ; une règle finie avant la période est
/// retirée, son début restant seul, avant la période.
fn rebase(
    input: &EventInput,
    range: ExpansionRange,
    floating_zone: &TimeZoneId,
) -> Result<EventInput, ExpansionError> {
    let Some(rule) = &input.rule else {
        return Ok(input.clone());
    };
    if matches!(rule.end(), RecurrenceEnd::Count(_)) {
        return Ok(input.clone());
    }
    let at = |time: &EventTime| {
        time.instant(floating_zone, &JiffTimeZones)
            .map_err(|_| ExpansionError::InvalidSeries)
    };

    let (end, length) = match &input.end {
        None => (
            None,
            if matches!(input.start, EventTime::Date(_)) {
                SECONDS_PER_DAY
            } else {
                0
            },
        ),
        Some(EventEnd::Duration(duration)) => (
            Some(EventEnd::Duration(*duration)),
            i64::from(duration.days()) * SECONDS_PER_DAY + i64::from(duration.seconds()),
        ),
        Some(EventEnd::At(EventTime::Date(last))) => {
            let days = match &input.start {
                EventTime::Date(first) => last.days_since_epoch() - first.days_since_epoch(),
                _ => return Err(ExpansionError::InvalidSeries),
            };
            let duration = EventDuration::new(
                u32::try_from(days).map_err(|_| ExpansionError::InvalidSeries)?,
                0,
            )
            .map_err(|_| ExpansionError::InvalidSeries)?;
            (Some(EventEnd::Duration(duration)), days * SECONDS_PER_DAY)
        }
        Some(EventEnd::At(end)) => {
            let exact = at(end)?.unix_seconds() - at(&input.start)?.unix_seconds();
            let duration = EventDuration::new(
                0,
                u32::try_from(exact).map_err(|_| ExpansionError::InvalidSeries)?,
            )
            .map_err(|_| ExpansionError::InvalidSeries)?;
            (Some(EventEnd::Duration(duration)), exact)
        }
    };

    let target = range.start().unix_seconds() - length - REBASE_MARGIN;
    let interval = i64::from(rule.parts().interval);
    let rebased = match rule.frequency() {
        Frequency::Monthly | Frequency::Yearly => {
            calendar_rebase(&input.start, rule, target - CALENDAR_REBASE_MARGIN)?
        }
        frequency => {
            let unit = match frequency {
                Frequency::Secondly => 1,
                Frequency::Minutely => 60,
                Frequency::Hourly => 3600,
                Frequency::Daily => SECONDS_PER_DAY,
                _ => 7 * SECONDS_PER_DAY,
            };
            let step = unit * interval;
            let first = wall_seconds(&input.start);
            if first + step > target {
                None
            } else {
                let shift = (target - first) / step * step;
                let start = shifted(&input.start, shift).ok_or(ExpansionError::InvalidSeries)?;
                Some((start, rule.clone()))
            }
        }
    };
    let Some((start, rule)) = rebased else {
        return Ok(input.clone());
    };
    if let RecurrenceEnd::Until(until) = rule.end()
        && wall_seconds(until) < wall_seconds(&start) + SECONDS_PER_DAY
    {
        // La série finit avant la période (fin à moins d'un jour d'heure
        // murale du début avancé : à moins de 36 h en instant, sous la
        // marge) : seul son début reste. Sinon la fin, lue dans le fuseau
        // du début, reste après lui, comme `calcard-next` l'exige.
        let mut ended = input.clone();
        ended.rule = None;
        return Ok(ended);
    }
    let mut rebased = input.clone();
    rebased.start = start;
    rebased.end = end;
    rebased.rule = Some(rule);
    Ok(rebased)
}

/// Début d'une règle mensuelle ou annuelle avancé au 1er d'un mois (au
/// 1er janvier d'une année) de la règle, au plus tard à `target` (heure
/// murale en secondes), à la même heure ; la règle reçoit le jour du mois
/// (et le mois) qu'elle tirait du début (RFC 5545 § 3.3.10 : parties
/// absentes tirées de `DTSTART`). `None` : pas de période de la règle
/// entre le début et `target`.
fn calendar_rebase(
    start: &EventTime,
    rule: &RecurrenceRule,
    target: i64,
) -> Result<Option<(EventTime, RecurrenceRule)>, ExpansionError> {
    let yearly = rule.frequency() == Frequency::Yearly;
    let first = match start {
        EventTime::Date(date) => *date,
        EventTime::Floating(local) | EventTime::Utc(local) | EventTime::Zoned { local, .. } => {
            local.date()
        }
    };
    let period = |date: Date| {
        let year = i64::from(date.year());
        if yearly {
            year
        } else {
            year * 12 + i64::from(date.month()) - 1
        }
    };
    let target_date = Date::from_days_since_epoch(target.div_euclid(SECONDS_PER_DAY))
        .ok_or(ExpansionError::InvalidSeries)?;
    let interval = i64::from(rule.parts().interval);
    let mut periods = (period(target_date) - period(first)).div_euclid(interval);
    let rebased = loop {
        if periods <= 0 {
            return Ok(None);
        }
        let index = period(first) + periods * interval;
        let (year, month) = if yearly {
            (index, 1)
        } else {
            (index.div_euclid(12), index.rem_euclid(12) + 1)
        };
        let date = i32::try_from(year)
            .ok()
            .zip(u8::try_from(month).ok())
            .and_then(|(year, month)| Date::new(year, month, 1).ok())
            .ok_or(ExpansionError::InvalidSeries)?;
        let rebased = on_date(start, date);
        if wall_seconds(&rebased) <= target {
            break rebased;
        }
        periods -= 1;
    };

    let mut parts = rule.parts().clone();
    if parts.by_day.is_empty()
        && parts.by_month_day.is_empty()
        && parts.by_year_day.is_empty()
        && parts.by_week_no.is_empty()
    {
        parts.by_month_day =
            vec![i8::try_from(first.day()).map_err(|_| ExpansionError::InvalidSeries)?];
        if yearly && parts.by_month.is_empty() {
            parts.by_month = vec![first.month()];
        }
    }
    let rule = RecurrenceRule::new(parts).map_err(|_| ExpansionError::InvalidSeries)?;
    Ok(Some((rebased, rule)))
}

/// Même heure murale, le jour `date`.
fn on_date(time: &EventTime, date: Date) -> EventTime {
    match time {
        EventTime::Date(_) => EventTime::Date(date),
        EventTime::Floating(local) => EventTime::Floating(DateTime::new(date, local.time())),
        EventTime::Utc(local) => EventTime::Utc(DateTime::new(date, local.time())),
        EventTime::Zoned { local, zone } => EventTime::Zoned {
            local: DateTime::new(date, local.time()),
            zone: zone.clone(),
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use norelly_domain::calendar::event::Event;
    use norelly_domain::calendar::recurrence::{RecurrenceRuleInput, WeekdayNum};
    use norelly_domain::calendar::time::{Time, Weekday};
    use proptest::prelude::*;

    const ZONES: [&str; 3] = ["Europe/Paris", "America/New_York", "Pacific/Kiritimati"];

    /// Début : forme (0 date, 1 flottante, 2 UTC, 3 fuseau), année, mois,
    /// jour (ramené au mois), heure.
    fn start(form: u8, year: i32, month: u8, day: u8, hour: u8, zone: usize) -> EventTime {
        let last = norelly_domain::calendar::time::days_in_month(year, month);
        let date = Date::new(year, month, day.min(last)).unwrap();
        let local = DateTime::new(date, Time::new(hour, 30, 0).unwrap());
        match form {
            0 => EventTime::Date(date),
            1 => EventTime::Floating(local),
            2 => EventTime::Utc(local),
            _ => EventTime::Zoned {
                local,
                zone: TimeZoneId::new(ZONES[zone]).unwrap(),
            },
        }
    }

    /// Parties d'une règle mensuelle ou annuelle, souvent vides.
    fn rule() -> impl Strategy<Value = RecurrenceRuleInput> {
        (
            any::<bool>(),
            1_u32..5,
            prop::collection::vec(prop_oneof![1_i8..=31, -31_i8..=-1], 0..3),
            // Rangs admis par `calcard-next` en mensuel (-4 à 5) : une règle
            // qu'il refuse est en échec, rebasée ou non, sauf finie avant la
            // période (règle retirée, rien à refuser).
            prop::collection::vec((prop::option::of(-4_i8..=5), 0_usize..7), 0..3),
            prop::collection::vec(1_u8..=12, 0..3),
            prop::collection::vec(prop_oneof![1_i16..=366, -366_i16..=-1], 0..3),
            prop::collection::vec(prop_oneof![1_i8..=53, -53_i8..=-1], 0..2),
            prop::collection::vec(prop_oneof![1_i16..=10, -10_i16..=-1], 0..2),
            prop::collection::vec(0_u8..24, 0..3),
        )
            .prop_map(
                |(
                    yearly,
                    interval,
                    month_days,
                    days,
                    months,
                    year_days,
                    weeks,
                    positions,
                    hours,
                )| {
                    let mut rule = RecurrenceRuleInput::new(if yearly {
                        Frequency::Yearly
                    } else {
                        Frequency::Monthly
                    });
                    rule.interval = interval;
                    rule.by_month_day = month_days;
                    rule.by_day = days
                        .into_iter()
                        .map(|(ordinal, day)| WeekdayNum {
                            ordinal: ordinal.filter(|n| *n != 0),
                            weekday: Weekday::ALL[day],
                        })
                        .collect();
                    rule.by_month = months;
                    if yearly {
                        rule.by_year_day = year_days;
                        rule.by_week_no = weeks;
                    }
                    rule.by_set_pos = positions;
                    rule.by_hour = hours;
                    rule
                },
            )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(300))]

        /// Une règle mensuelle ou annuelle rebasée donne les occurrences
        /// calculées depuis son début : 29 février, jours 29 à 31,
        /// positions, semaines et jours de l'année compris.
        #[test]
        fn rebasage_mensuel_et_annuel_sans_effet(
            (form, year, month, day, hour, zone) in
                (0_u8..4, 1990_i32..2010, 1_u8..=12, 1_u8..=31, 0_u8..24, 0_usize..3),
            rule in rule(),
            until in prop::option::of(0_i64..12_000),
            minutes in prop::sample::select(vec![0_u32, 90, 24 * 60, 40 * 24 * 60]),
            from in 0_i64..12_000,
            days in 1_i64..400,
        ) {
            let start = start(form, year, month, day, hour, zone);
            let all_day = matches!(start, EventTime::Date(_));
            let mut rule = rule;
            if all_day {
                rule.by_hour.clear();
            }
            if let Some(until) = until {
                // Après le début : une fin antérieure est une série invalide.
                let first = match &start {
                    EventTime::Date(date) => *date,
                    EventTime::Floating(l) | EventTime::Utc(l) | EventTime::Zoned { local: l, .. } => l.date(),
                };
                let date = first.add_days(1 + until).unwrap();
                rule.end = RecurrenceEnd::Until(if all_day {
                    EventTime::Date(date)
                } else if form == 1 {
                    EventTime::Floating(DateTime::new(date, Time::MIDNIGHT))
                } else {
                    EventTime::Utc(DateTime::new(date, Time::MIDNIGHT))
                });
            }
            let Ok(rule) = RecurrenceRule::new(rule) else {
                return Ok(());
            };
            let mut input = EventInput::new("prop@norelly.test", start);
            input.rule = Some(rule);
            if minutes > 0 {
                input.end = Some(EventEnd::Duration(
                    EventDuration::new(minutes / (24 * 60), (minutes % (24 * 60)) * 60).unwrap(),
                ));
            }
            let Ok(event) = Event::new(input, &JiffTimeZones) else {
                return Ok(());
            };
            let object = CalendarObject::single(event).unwrap();
            let from = Instant::from_utc(DateTime::new(
                Date::new(2000, 1, 1).unwrap().add_days(from).unwrap(),
                Time::MIDNIGHT,
            ));
            let range = ExpansionRange::new(from, from.checked_add(days * SECONDS_PER_DAY).unwrap())
                .unwrap();
            let zone = TimeZoneId::new("Europe/Paris").unwrap();
            let limit = OccurrenceLimit::MAX;
            let rebased = expand_with(&object, range, limit, &zone, true);
            let reference = expand_with(&object, range, limit, &zone, false);
            prop_assert_eq!(rebased, reference);
        }
    }
}
