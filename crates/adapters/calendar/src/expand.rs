//! Occurrences d'un objet d'agenda par `calcard-next`
//! (`expand_dates_between`), bornées en période et en nombre.
//!
//! `calcard-next` parcourt une règle depuis le début de la série : pour
//! une règle sans `COUNT` de fréquence hebdomadaire ou plus fine, le début
//! est d'abord avancé d'un nombre entier de périodes jusque peu avant la
//! période demandée, ce qui laisse les occurrences de la période
//! inchangées (même grille d'heures murales, mêmes jours de la semaine) et
//! borne le calcul. Une règle comptée est bornée par le domaine
//! ([`norelly_domain::calendar::recurrence::MAX_RECURRENCE_COUNT`]).

use calcard_next::icalendar::dates::TimeOrDelta;
use jiff::Zoned;
use norelly_domain::calendar::event::{EventDuration, EventEnd, EventInput, EventTime};
use norelly_domain::calendar::expansion::{
    Expansion, ExpansionError, ExpansionRange, Occurrence, OccurrenceLimit, OccurrenceSource,
};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::{DateTime, Instant, SECONDS_PER_DAY, TimeZoneId};

use crate::JiffTimeZones;
use crate::codec::{new_calendar, push_event};
use crate::convert::calcard_zone;
use crate::zones::{from_civil, from_civil_date};

/// Marge avant la période, en plus de la durée de l'événement : plus que
/// tout décalage UTC (moins d'un jour), pour que l'occurrence du début
/// avancé ne recoupe jamais la période.
const REBASE_MARGIN: i64 = 2 * SECONDS_PER_DAY;

pub(crate) fn expand(
    object: &CalendarObject,
    range: ExpansionRange,
    limit: OccurrenceLimit,
    floating_zone: &TimeZoneId,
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
        let input = rebase(master.input(), range, floating_zone)?;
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
    let unit = match rule.frequency() {
        Frequency::Secondly => 1,
        Frequency::Minutely => 60,
        Frequency::Hourly => 3600,
        Frequency::Daily => SECONDS_PER_DAY,
        Frequency::Weekly => 7 * SECONDS_PER_DAY,
        Frequency::Monthly | Frequency::Yearly => return Ok(input.clone()),
    };
    if matches!(rule.end(), RecurrenceEnd::Count(_)) {
        return Ok(input.clone());
    }
    let step = unit * i64::from(rule.parts().interval);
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
    let first = wall_seconds(&input.start);
    if first + step > target {
        return Ok(input.clone());
    }
    let shift = (target - first) / step * step;
    let mut rebased = input.clone();
    rebased.start = shifted(&input.start, shift).ok_or(ExpansionError::InvalidSeries)?;
    rebased.end = end;
    if let RecurrenceEnd::Until(until) = rule.end()
        && wall_seconds(until) + SECONDS_PER_DAY < first + shift
    {
        // La série finit avant la période : seul son début reste.
        let mut ended = input.clone();
        ended.rule = None;
        return Ok(ended);
    }
    Ok(rebased)
}
