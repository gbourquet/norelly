//! Tests de propriétés de l'adaptateur de l'agenda : développement comparé
//! au faux sur ce qu'il sait faire, invariants du développement (ordre,
//! période, borne, découpage de la période), aller-retour iCalendar.
#![allow(clippy::unwrap_used)]

use norelly_calendar::{CalcardExpander, ICalendarCodec, JiffTimeZones};
use norelly_domain::calendar::event::{Event, EventEnd, EventInput, EventTime};
use norelly_domain::calendar::expansion::{ExpansionRange, OccurrenceLimit};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId, Weekday};
use norelly_domain::ports::{CalendarCodec, RecurrenceExpander};
use norelly_test_support::calendar_contracts::FakeRecurrenceExpander;
use proptest::prelude::*;

const ZONES: [&str; 3] = ["Europe/Paris", "America/New_York", "UTC"];

fn base() -> Date {
    Date::new(2024, 1, 1).unwrap()
}

/// Heure de début : forme (0 date, 1 flottante, 2 UTC, 3 fuseau), jour
/// depuis le 1er janvier 2024, heure, minute, fuseau.
fn start_time(form: u8, day: i64, hour: u8, minute: u8, zone: usize) -> EventTime {
    let date = base().add_days(day).unwrap();
    let local = DateTime::new(date, Time::new(hour, minute, 0).unwrap());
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

/// Série quotidienne ou hebdomadaire, que le faux sait développer.
#[derive(Debug, Clone)]
struct Series {
    start: EventTime,
    weekly: bool,
    interval: u32,
    count: Option<u32>,
    days: Vec<usize>,
    minutes: u32,
    exdates: Vec<usize>,
}

fn series() -> impl Strategy<Value = Series> {
    (
        (
            0_u8..4,
            0_i64..700,
            0_u8..24,
            prop::sample::select(vec![0_u8, 30]),
            0_usize..3,
        ),
        any::<bool>(),
        1_u32..4,
        prop::option::of(1_u32..60),
        prop::collection::vec(0_usize..7, 0..4),
        prop::sample::select(vec![0_u32, 30, 60, 90, 24 * 60, 36 * 60]),
        prop::collection::vec(0_usize..40, 0..5),
    )
        .prop_map(
            |((form, day, hour, minute, zone), weekly, interval, count, days, minutes, exdates)| {
                Series {
                    start: start_time(form, day, hour, minute, zone),
                    weekly,
                    interval,
                    count,
                    days,
                    minutes,
                    exdates,
                }
            },
        )
}

fn build(series: &Series) -> CalendarObject {
    let mut rule = RecurrenceRuleInput::new(if series.weekly {
        Frequency::Weekly
    } else {
        Frequency::Daily
    });
    rule.interval = series.interval;
    if let Some(count) = series.count {
        rule.end = RecurrenceEnd::Count(count);
    }
    if series.weekly && !series.days.is_empty() {
        // Le jour du début en fait partie : début synchronisé avec la règle.
        let first = match &series.start {
            EventTime::Date(d) => d.weekday(),
            EventTime::Floating(l) | EventTime::Utc(l) | EventTime::Zoned { local: l, .. } => {
                l.date().weekday()
            }
        };
        let mut days: Vec<Weekday> = series.days.iter().map(|&i| Weekday::ALL[i]).collect();
        days.push(first);
        days.sort();
        days.dedup();
        rule.by_day = days.into_iter().map(WeekdayNum::every).collect();
    }
    let mut input = EventInput::new("prop@norelly.test", series.start.clone());
    let all_day = matches!(series.start, EventTime::Date(_));
    if all_day {
        let days = series.minutes / (24 * 60) + 1;
        let end = match &series.start {
            EventTime::Date(d) => d.add_days(i64::from(days)).unwrap(),
            _ => unreachable!(),
        };
        input.end = Some(EventEnd::At(EventTime::Date(end)));
    } else if series.minutes > 0 {
        input.end = Some(EventEnd::Duration(
            norelly_domain::calendar::event::EventDuration::new(0, series.minutes * 60).unwrap(),
        ));
    }
    input.rule = Some(RecurrenceRule::new(rule).unwrap());
    let step = if series.weekly { 7 } else { 1 } * i64::from(series.interval);
    input.exdates = series
        .exdates
        .iter()
        .filter_map(|&n| shift_days(&series.start, step * i64::try_from(n).unwrap()))
        .collect();
    input.exdates.sort_by_key(|t| format!("{t:?}"));
    input.exdates.dedup();
    CalendarObject::single(Event::new(input, &JiffTimeZones).unwrap()).unwrap()
}

fn shift_days(time: &EventTime, days: i64) -> Option<EventTime> {
    let shift = |l: &DateTime| l.add_seconds(days * 86_400);
    Some(match time {
        EventTime::Date(d) => EventTime::Date(d.add_days(days)?),
        EventTime::Floating(l) => EventTime::Floating(shift(l)?),
        EventTime::Utc(l) => EventTime::Utc(shift(l)?),
        EventTime::Zoned { local, zone } => EventTime::Zoned {
            local: shift(local)?,
            zone: zone.clone(),
        },
    })
}

fn range_from(day: i64, days: i64) -> ExpansionRange {
    let start = Instant::from_utc(DateTime::new(base().add_days(day).unwrap(), Time::MIDNIGHT));
    ExpansionRange::new(start, start.checked_add(days * 86_400).unwrap()).unwrap()
}

fn paris() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn le_faux_et_calcard_s_accordent(
        series in series(),
        from in 0_i64..760,
        days in 1_i64..60,
        limit in 1_usize..80,
    ) {
        let object = build(&series);
        let range = range_from(from, days);
        let limit = OccurrenceLimit::new(limit).unwrap();
        let real = CalcardExpander.expand(&object, range, limit, &paris()).unwrap();
        let fake = FakeRecurrenceExpander::default().expand(&object, range, limit, &paris()).unwrap();
        prop_assert_eq!(real, fake);
    }

    #[test]
    fn developpement_ordonne_dans_la_periode_et_borne(
        series in series(),
        from in 0_i64..760,
        days in 1_i64..120,
        limit in 1_usize..50,
    ) {
        let object = build(&series);
        let range = range_from(from, days);
        let found = CalcardExpander
            .expand(&object, range, OccurrenceLimit::new(limit).unwrap(), &paris())
            .unwrap();
        prop_assert!(found.occurrences.len() <= limit);
        prop_assert!(!found.truncated || found.occurrences.len() == limit);
        prop_assert!(found.occurrences.windows(2).all(|w| w[0].start <= w[1].start));
        for occurrence in &found.occurrences {
            prop_assert!(range.overlaps(occurrence.start, occurrence.end));
            prop_assert!(occurrence.end >= occurrence.start);
            let excluded = object
                .master()
                .unwrap()
                .input()
                .exdates
                .contains(occurrence.recurrence_id.as_ref().unwrap());
            prop_assert!(!excluded);
        }
    }

    #[test]
    fn periode_decoupee_meme_occurrences(
        series in series(),
        from in 0_i64..700,
        first in 1_i64..40,
        second in 1_i64..40,
    ) {
        let object = build(&series);
        let max = OccurrenceLimit::MAX;
        let whole = CalcardExpander.expand(&object, range_from(from, first + second), max, &paris()).unwrap();
        let left = CalcardExpander.expand(&object, range_from(from, first), max, &paris()).unwrap();
        let right = CalcardExpander.expand(&object, range_from(from + first, second), max, &paris()).unwrap();
        let mut halves: Vec<_> = left.occurrences.into_iter().chain(right.occurrences).collect();
        halves.sort_by_key(|o| (o.start, o.end));
        halves.dedup();
        prop_assert_eq!(whole.occurrences, halves);
    }

    #[test]
    fn aller_retour_icalendar(
        series in series(),
        title in "[a-zA-Zéè ,;:\\\\\"]{0,40}",
        description in "[a-z ,;\\n\\t]{0,60}",
        sequence in 0_u32..100,
    ) {
        let object = build(&series);
        let mut input = object.master().unwrap().input().clone();
        input.title = norelly_domain::calendar::event::clean_single_line(&title, 1000);
        input.description = description;
        input.sequence = sequence;
        let object = CalendarObject::single(Event::new(input, &JiffTimeZones).unwrap()).unwrap();
        let written = ICalendarCodec.encode(std::slice::from_ref(&object)).unwrap();
        let read = ICalendarCodec.decode(&written).unwrap();
        prop_assert_eq!(read.skipped, 0);
        prop_assert_eq!(read.objects, vec![object]);
    }
}
