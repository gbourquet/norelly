//! Suites de contrat des ports de l'agenda ([`TimeZones`],
//! [`RecurrenceExpander`], [`CalendarCodec`], ADR-018), jouées contre les
//! faux ([`FakeTimeZones`], [`FakeRecurrenceExpander`],
//! [`FakeCalendarCodec`]) et contre l'adaptateur `calendar`.
//!
//! Les fuseaux du faux sont écrits à la main : `UTC`, `Europe/Paris`
//! (règle européenne : heure d'été du dernier dimanche de mars au dernier
//! dimanche d'octobre, à 1 h UTC) et `America/New_York` (règle américaine
//! depuis 2007 : du deuxième dimanche de mars au premier dimanche de
//! novembre, à 2 h locales).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::CalendarName;
use norelly_domain::calendar::codec::{
    CalendarCodecError, DecodedCalendar, DecodedTasks, MAX_ICALENDAR_BYTES, MAX_ICALENDAR_EVENTS,
    MAX_ICALENDAR_TASKS,
};
use norelly_domain::calendar::event::{
    Event, EventDuration, EventEnd, EventInput, EventTime, OpaqueProperties,
};
use norelly_domain::calendar::expansion::{
    Expansion, ExpansionError, ExpansionRange, Occurrence, OccurrenceLimit, OccurrenceSource,
};
use norelly_domain::calendar::itip::{
    Attendee, AttendeeRole, EventStatus, Method, Organizer, PartStat, ReceivedInvitation,
    without_local_marks,
};
use norelly_domain::calendar::mail_link::{MailLink, without_mail_links};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
};
use norelly_domain::calendar::reminder::Reminder;
use norelly_domain::calendar::time::{
    Date, DateTime, Instant, SECONDS_PER_DAY, Time, TimeZoneId, UtcOffset, Weekday, days_in_month,
};
use norelly_domain::calendar::zone::{LocalResolution, LocalTime, TimeZoneError, zoned_instant};
use norelly_domain::ports::{CalendarCodec, RecurrenceExpander, TimeZones};
use norelly_domain::tasks::list::TaskListName;
use norelly_domain::tasks::task::Task;

// ---------------------------------------------------------------------
// Fuseaux
// ---------------------------------------------------------------------

/// Faux fuseaux : `UTC`, `Europe/Paris`, `America/New_York`, règles
/// actuelles appliquées à toutes les années ; tout autre fuseau est
/// inconnu.
#[derive(Debug, Default, Clone, Copy)]
pub struct FakeTimeZones;

/// Décalages d'hiver et d'été, en heures, et début et fin de l'heure
/// d'été d'une année, en secondes Unix.
struct ZoneRule {
    standard: i32,
    summer: i32,
    summer_time: fn(i32) -> Option<(i64, i64)>,
}

fn nth_sunday(year: i32, month: u8, nth: u8) -> Option<Date> {
    let first = Date::new(year, month, 1).ok()?;
    let to_sunday = (13 - first.weekday().index()) % 7;
    first.add_days(i64::from(to_sunday) + 7 * i64::from(nth - 1))
}

fn last_sunday(year: i32, month: u8) -> Option<Date> {
    let last = Date::new(year, month, days_in_month(year, month)).ok()?;
    last.add_days(-i64::from((last.weekday().index() + 1) % 7))
}

fn utc_seconds(date: Date, hour: u8) -> Option<i64> {
    Some(DateTime::new(date, Time::new(hour, 0, 0).ok()?).seconds_since_epoch())
}

fn europe(year: i32) -> Option<(i64, i64)> {
    Some((
        utc_seconds(last_sunday(year, 3)?, 1)?,
        utc_seconds(last_sunday(year, 10)?, 1)?,
    ))
}

fn united_states(year: i32) -> Option<(i64, i64)> {
    // 2 h locales : 7 h UTC en hiver (-5), 6 h UTC en été (-4).
    Some((
        utc_seconds(nth_sunday(year, 3, 2)?, 7)?,
        utc_seconds(nth_sunday(year, 11, 1)?, 6)?,
    ))
}

impl FakeTimeZones {
    fn rule(zone: &TimeZoneId) -> Result<Option<ZoneRule>, TimeZoneError> {
        match zone.as_str() {
            "UTC" => Ok(None),
            "Europe/Paris" => Ok(Some(ZoneRule {
                standard: 1,
                summer: 2,
                summer_time: europe,
            })),
            "America/New_York" => Ok(Some(ZoneRule {
                standard: -5,
                summer: -4,
                summer_time: united_states,
            })),
            _ => Err(TimeZoneError::UnknownZone),
        }
    }

    fn offset(hours: i32) -> UtcOffset {
        UtcOffset::from_seconds(hours * 3600).unwrap_or(UtcOffset::UTC)
    }

    fn offset_at(rule: Option<&ZoneRule>, seconds: i64) -> Result<UtcOffset, TimeZoneError> {
        let Some(rule) = rule else {
            return Ok(UtcOffset::UTC);
        };
        let year = Instant::from_unix_seconds(seconds)?.to_utc().date().year();
        let (start, end) = (rule.summer_time)(year).ok_or(TimeZoneError::OutOfRange)?;
        let hours = if (start..end).contains(&seconds) {
            rule.summer
        } else {
            rule.standard
        };
        Ok(Self::offset(hours))
    }
}

impl TimeZones for FakeTimeZones {
    fn resolve(
        &self,
        zone: &TimeZoneId,
        local: DateTime,
    ) -> Result<LocalResolution, TimeZoneError> {
        let Some(rule) = Self::rule(zone)? else {
            return Ok(LocalResolution::Unique(UtcOffset::UTC));
        };
        let wall = local.seconds_since_epoch();
        let mut valid = Vec::new();
        for hours in [rule.standard, rule.summer] {
            let candidate = Self::offset(hours);
            let instant = wall - i64::from(candidate.seconds());
            if Self::offset_at(Some(&rule), instant)? == candidate {
                valid.push(candidate);
            }
        }
        let (low, high) = (Self::offset(rule.standard), Self::offset(rule.summer));
        Ok(match valid.as_slice() {
            [only] => LocalResolution::Unique(*only),
            [] => LocalResolution::Gap {
                before: low,
                after: high,
            },
            _ => LocalResolution::Fold {
                earlier: high,
                later: low,
            },
        })
    }

    fn to_local(&self, zone: &TimeZoneId, instant: Instant) -> Result<LocalTime, TimeZoneError> {
        let rule = Self::rule(zone)?;
        let offset = Self::offset_at(rule.as_ref(), instant.unix_seconds())?;
        let local = instant
            .to_utc()
            .add_seconds(i64::from(offset.seconds()))
            .ok_or(TimeZoneError::OutOfRange)?;
        Ok(LocalTime { local, offset })
    }
}

fn zone(name: &str) -> TimeZoneId {
    TimeZoneId::new(name).unwrap_or_else(|_| TimeZoneId::utc())
}

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).unwrap_or_else(|_| panic!("date {year}-{month}-{day}"))
}

fn wall(day: Date, hour: u8, minute: u8) -> DateTime {
    DateTime::new(
        day,
        Time::new(hour, minute, 0).unwrap_or_else(|_| panic!("heure {hour}:{minute}")),
    )
}

fn utc(day: Date, hour: u8, minute: u8) -> Instant {
    Instant::from_utc(wall(day, hour, minute))
}

fn hours(h: i32) -> UtcOffset {
    UtcOffset::from_seconds(h * 3600).unwrap_or(UtcOffset::UTC)
}

/// Contrat des fuseaux : heures uniques, trous et doublons des passages à
/// l'heure d'été et d'hiver à Paris et à New York, fuseau inconnu, et la
/// règle du domaine (RFC 5545 § 3.3.5) appliquée par-dessus.
pub fn time_zones_contract(zones: &impl TimeZones) {
    let paris = zone("Europe/Paris");
    let new_york = zone("America/New_York");
    let utc_zone = TimeZoneId::utc();

    // Heures uniques, hiver et été.
    assert_eq!(
        zones.resolve(&paris, wall(date(2025, 1, 15), 12, 0)),
        Ok(LocalResolution::Unique(hours(1)))
    );
    assert_eq!(
        zones.resolve(&paris, wall(date(2025, 7, 14), 12, 0)),
        Ok(LocalResolution::Unique(hours(2)))
    );
    assert_eq!(
        zones.resolve(&new_york, wall(date(2025, 1, 15), 12, 0)),
        Ok(LocalResolution::Unique(hours(-5)))
    );
    assert_eq!(
        zones.resolve(&utc_zone, wall(date(2025, 3, 30), 2, 30)),
        Ok(LocalResolution::Unique(UtcOffset::UTC))
    );

    // Paris, 30 mars 2025 : de 2 h à 3 h, 2 h 30 n'existe pas.
    let paris_gap = LocalResolution::Gap {
        before: hours(1),
        after: hours(2),
    };
    assert_eq!(
        zones.resolve(&paris, wall(date(2025, 3, 30), 2, 30)),
        Ok(paris_gap)
    );
    assert_eq!(
        zones.resolve(&paris, wall(date(2025, 3, 30), 1, 59)),
        Ok(LocalResolution::Unique(hours(1)))
    );
    assert_eq!(
        zones.resolve(&paris, wall(date(2025, 3, 30), 3, 0)),
        Ok(LocalResolution::Unique(hours(2)))
    );
    // Paris, 26 octobre 2025 : de 3 h à 2 h, 2 h 30 existe deux fois.
    let paris_fold = LocalResolution::Fold {
        earlier: hours(2),
        later: hours(1),
    };
    assert_eq!(
        zones.resolve(&paris, wall(date(2025, 10, 26), 2, 30)),
        Ok(paris_fold)
    );
    assert_eq!(
        zones.resolve(&paris, wall(date(2025, 10, 26), 3, 0)),
        Ok(LocalResolution::Unique(hours(1)))
    );
    // New York, 9 mars 2025 : de 2 h à 3 h ; 2 novembre : de 2 h à 1 h.
    assert_eq!(
        zones.resolve(&new_york, wall(date(2025, 3, 9), 2, 30)),
        Ok(LocalResolution::Gap {
            before: hours(-5),
            after: hours(-4),
        })
    );
    assert_eq!(
        zones.resolve(&new_york, wall(date(2025, 11, 2), 1, 30)),
        Ok(LocalResolution::Fold {
            earlier: hours(-4),
            later: hours(-5),
        })
    );
    // Une autre année suit la même règle (Paris, 29 mars 2026).
    assert_eq!(
        zones.resolve(&paris, wall(date(2026, 3, 29), 2, 30)),
        Ok(paris_gap)
    );

    // Instant → heure locale, de part et d'autre du passage.
    assert_eq!(
        zones.to_local(&paris, utc(date(2025, 3, 30), 0, 59)),
        Ok(LocalTime {
            local: wall(date(2025, 3, 30), 1, 59),
            offset: hours(1),
        })
    );
    assert_eq!(
        zones.to_local(&paris, utc(date(2025, 3, 30), 1, 0)),
        Ok(LocalTime {
            local: wall(date(2025, 3, 30), 3, 0),
            offset: hours(2),
        })
    );
    // Les deux 2 h 30 du 26 octobre.
    assert_eq!(
        zones
            .to_local(&paris, utc(date(2025, 10, 26), 0, 30))
            .map(|l| l.local),
        Ok(wall(date(2025, 10, 26), 2, 30))
    );
    assert_eq!(
        zones
            .to_local(&paris, utc(date(2025, 10, 26), 1, 30))
            .map(|l| l.local),
        Ok(wall(date(2025, 10, 26), 2, 30))
    );
    assert_eq!(
        zones.to_local(&new_york, utc(date(2025, 7, 4), 16, 0)),
        Ok(LocalTime {
            local: wall(date(2025, 7, 4), 12, 0),
            offset: hours(-4),
        })
    );

    // Règle du domaine : trou décalé de sa durée, doublon à sa première
    // occurrence.
    assert_eq!(
        zoned_instant(zones, &paris, wall(date(2025, 3, 30), 2, 30)),
        Ok(utc(date(2025, 3, 30), 1, 30))
    );
    assert_eq!(
        zoned_instant(zones, &paris, wall(date(2025, 10, 26), 2, 30)),
        Ok(utc(date(2025, 10, 26), 0, 30))
    );
    assert_eq!(
        zoned_instant(zones, &new_york, wall(date(2025, 3, 9), 2, 30)),
        Ok(utc(date(2025, 3, 9), 7, 30))
    );
    assert_eq!(
        zoned_instant(zones, &new_york, wall(date(2025, 11, 2), 1, 30)),
        Ok(utc(date(2025, 11, 2), 5, 30))
    );

    // Fuseau inconnu.
    let mars = zone("Mars/Olympus");
    assert_eq!(
        zones.resolve(&mars, wall(date(2025, 1, 1), 0, 0)),
        Err(TimeZoneError::UnknownZone)
    );
    assert_eq!(
        zones.to_local(&mars, utc(date(2025, 1, 1), 0, 0)),
        Err(TimeZoneError::UnknownZone)
    );
}

// ---------------------------------------------------------------------
// Récurrences
// ---------------------------------------------------------------------

/// Faux développement des récurrences : règles quotidiennes et
/// hebdomadaires seulement (intervalle, `COUNT`, `UNTIL`, `BYDAY` sans
/// rang, `WKST`), `RDATE`, `EXDATE`, occurrences modifiées, avec les
/// fuseaux de [`FakeTimeZones`]. Toute autre règle : `InvalidSeries`.
#[derive(Debug, Default, Clone, Copy)]
pub struct FakeRecurrenceExpander {
    pub zones: FakeTimeZones,
}

/// Instants engendrés au plus par une série (garde-fou du faux).
const FAKE_MAX_CANDIDATES: usize = 1_000_000;

impl FakeRecurrenceExpander {
    fn instant(&self, time: &EventTime, floating: &TimeZoneId) -> Result<Instant, ExpansionError> {
        time.instant(floating, &self.zones)
            .map_err(|error| match error {
                TimeZoneError::UnknownZone => ExpansionError::UnknownTimeZone,
                TimeZoneError::OutOfRange => ExpansionError::InvalidSeries,
            })
    }

    /// Fin d'une occurrence qui commence à `start` (forme du début de
    /// l'événement) : jours nominaux puis secondes exactes (RFC 5545
    /// § 3.3.6).
    fn end_of(
        &self,
        event: &Event,
        start: &EventTime,
        start_instant: Instant,
        floating: &TimeZoneId,
    ) -> Result<Instant, ExpansionError> {
        let input = event.input();
        let (days, seconds) = match &input.end {
            None if event.is_all_day() => (1, 0),
            None => (0, 0),
            Some(EventEnd::Duration(duration)) => {
                (i64::from(duration.days()), i64::from(duration.seconds()))
            }
            Some(EventEnd::At(EventTime::Date(end))) => match &input.start {
                EventTime::Date(first) => (end.days_since_epoch() - first.days_since_epoch(), 0),
                _ => return Err(ExpansionError::InvalidSeries),
            },
            Some(EventEnd::At(end)) => {
                let exact = self.instant(end, floating)?.unix_seconds()
                    - self.instant(&input.start, floating)?.unix_seconds();
                (0, exact)
            }
        };
        let after_days = if days == 0 {
            start_instant
        } else {
            let shifted = shift_days(start, days).ok_or(ExpansionError::InvalidSeries)?;
            self.instant(&shifted, floating)?
        };
        after_days
            .checked_add(seconds)
            .ok_or(ExpansionError::InvalidSeries)
    }

    /// Clé d'une occurrence engendrée : l'heure murale de son instant dans
    /// la forme du début de la série.
    fn recurrence_id(
        &self,
        start: &EventTime,
        instant: Instant,
        floating: &TimeZoneId,
    ) -> Result<EventTime, ExpansionError> {
        let local = |zone: &TimeZoneId| {
            self.zones
                .to_local(zone, instant)
                .map(|l| l.local)
                .map_err(|_| ExpansionError::InvalidSeries)
        };
        Ok(match start {
            EventTime::Date(_) => EventTime::Date(local(floating)?.date()),
            EventTime::Floating(_) => EventTime::Floating(local(floating)?),
            EventTime::Utc(_) => EventTime::Utc(instant.to_utc()),
            EventTime::Zoned { zone, .. } => EventTime::Zoned {
                local: local(zone)?,
                zone: zone.clone(),
            },
        })
    }

    /// Débuts engendrés par la règle, dans l'ordre, jusqu'à `stop`.
    fn rule_starts(
        &self,
        start: &EventTime,
        rule: &RecurrenceRule,
        stop: Instant,
        floating: &TimeZoneId,
    ) -> Result<Vec<EventTime>, ExpansionError> {
        let parts = rule.parts();
        let simple = parts.by_second.is_empty()
            && parts.by_minute.is_empty()
            && parts.by_hour.is_empty()
            && parts.by_month_day.is_empty()
            && parts.by_year_day.is_empty()
            && parts.by_week_no.is_empty()
            && parts.by_month.is_empty()
            && parts.by_set_pos.is_empty()
            && parts.by_day.iter().all(|d| d.ordinal.is_none());
        let interval = i64::from(parts.interval);
        let (step_days, offsets): (i64, Vec<i64>) = match parts.frequency {
            Frequency::Daily if simple && parts.by_day.is_empty() => (interval, vec![0]),
            Frequency::Weekly if simple => {
                let first_day = event_date(start);
                let week_start = i64::from(parts.week_start.index());
                let from_week_start =
                    |day: Weekday| (i64::from(day.index()) - week_start).rem_euclid(7);
                let start_offset = from_week_start(first_day.weekday());
                let mut offsets: Vec<i64> = if parts.by_day.is_empty() {
                    vec![0]
                } else {
                    parts
                        .by_day
                        .iter()
                        .map(|d| from_week_start(d.weekday) - start_offset)
                        .collect()
                };
                offsets.sort_unstable();
                offsets.dedup();
                (7 * interval, offsets)
            }
            _ => return Err(ExpansionError::InvalidSeries),
        };

        let mut starts = Vec::new();
        let mut count = 0_u32;
        for period in 0.. {
            if starts.len() >= FAKE_MAX_CANDIDATES {
                break;
            }
            let mut passed = false;
            for offset in &offsets {
                let shift = period * step_days + offset;
                if shift < 0 {
                    continue;
                }
                let candidate = shift_days(start, shift).ok_or(ExpansionError::InvalidSeries)?;
                let at = self.instant(&candidate, floating)?;
                match rule.end() {
                    RecurrenceEnd::Count(max) if count >= *max => return Ok(starts),
                    RecurrenceEnd::Until(until) if after_until(&candidate, at, until) => {
                        return Ok(starts);
                    }
                    _ => {}
                }
                if at >= stop {
                    passed = true;
                    break;
                }
                count += 1;
                starts.push(candidate);
            }
            if passed {
                break;
            }
        }
        Ok(starts)
    }
}

/// Date d'une heure de début.
fn event_date(time: &EventTime) -> Date {
    match time {
        EventTime::Date(day) => *day,
        EventTime::Floating(local) | EventTime::Utc(local) | EventTime::Zoned { local, .. } => {
            local.date()
        }
    }
}

/// Même heure murale, `days` jours plus tard.
fn shift_days(time: &EventTime, days: i64) -> Option<EventTime> {
    let shift = |local: &DateTime| local.add_seconds(days * SECONDS_PER_DAY);
    Some(match time {
        EventTime::Date(day) => EventTime::Date(day.add_days(days)?),
        EventTime::Floating(local) => EventTime::Floating(shift(local)?),
        EventTime::Utc(local) => EventTime::Utc(shift(local)?),
        EventTime::Zoned { local, zone } => EventTime::Zoned {
            local: shift(local)?,
            zone: zone.clone(),
        },
    })
}

/// Le début `candidate` (instant `at`) dépasse-t-il `UNTIL` ?
fn after_until(candidate: &EventTime, at: Instant, until: &EventTime) -> bool {
    match (candidate, until) {
        (EventTime::Date(day), EventTime::Date(last)) => day > last,
        (EventTime::Floating(local), EventTime::Floating(last)) => local > last,
        (_, EventTime::Utc(last)) => at > Instant::from_utc(*last),
        _ => false,
    }
}

impl RecurrenceExpander for FakeRecurrenceExpander {
    fn expand(
        &self,
        object: &CalendarObject,
        range: ExpansionRange,
        limit: OccurrenceLimit,
        floating_zone: &TimeZoneId,
    ) -> Result<Expansion, ExpansionError> {
        self.zones
            .resolve(floating_zone, wall(date(2000, 1, 1), 0, 0))
            .map_err(|_| ExpansionError::UnknownTimeZone)?;
        let mut occurrences = Vec::new();
        let mut replaced = Vec::new();
        for (index, event) in object.overrides().iter().enumerate() {
            let original = event.recurrence_id().ok_or(ExpansionError::InvalidSeries)?;
            replaced.push(self.instant(original, floating_zone)?);
            let start = self.instant(event.start(), floating_zone)?;
            let end = self.end_of(event, event.start(), start, floating_zone)?;
            if range.overlaps(start, end) {
                occurrences.push(Occurrence {
                    recurrence_id: Some(original.clone()),
                    start,
                    end,
                    source: OccurrenceSource::Override(index),
                });
            }
        }

        if let Some(master) = object.master() {
            let input = master.input();
            let first = &input.start;
            let mut starts = vec![first.clone()];
            if let Some(rule) = &input.rule {
                starts = self.rule_starts(first, rule, range.end(), floating_zone)?;
                if starts.first() != Some(first) {
                    starts.insert(0, first.clone());
                }
            }
            starts.extend(input.rdates.iter().cloned());
            let excluded = input
                .exdates
                .iter()
                .map(|time| self.instant(time, floating_zone))
                .collect::<Result<Vec<_>, _>>()?;
            let recurring = master.is_recurring();
            let mut seen = Vec::new();
            for candidate in &starts {
                let start = self.instant(candidate, floating_zone)?;
                if seen.contains(&start) || excluded.contains(&start) || replaced.contains(&start) {
                    continue;
                }
                seen.push(start);
                let end = self.end_of(master, candidate, start, floating_zone)?;
                if range.overlaps(start, end) {
                    let recurrence_id = if recurring {
                        Some(self.recurrence_id(first, start, floating_zone)?)
                    } else {
                        None
                    };
                    occurrences.push(Occurrence {
                        recurrence_id,
                        start,
                        end,
                        source: OccurrenceSource::Master,
                    });
                }
            }
        }
        Ok(Expansion::bounded(occurrences, limit))
    }
}

/// [`FakeRecurrenceExpander`] qui note chaque calcul demandé : l'`UID` de
/// l'objet et le fil qui l'a fait (le budget et le calcul hors du runtime
/// async des cas d'usage).
#[derive(Debug, Clone, Default)]
pub struct RecordingRecurrenceExpander {
    calls: Arc<Mutex<Vec<(String, std::thread::ThreadId)>>>,
}

impl RecordingRecurrenceExpander {
    /// `UID` des objets calculés, dans l'ordre des calculs.
    #[must_use]
    pub fn uids(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(uid, _)| uid.clone())
            .collect()
    }

    /// Fils qui ont fait les calculs.
    #[must_use]
    pub fn threads(&self) -> Vec<std::thread::ThreadId> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(_, thread)| *thread)
            .collect()
    }
}

impl RecurrenceExpander for RecordingRecurrenceExpander {
    fn expand(
        &self,
        object: &CalendarObject,
        range: ExpansionRange,
        limit: OccurrenceLimit,
        floating_zone: &TimeZoneId,
    ) -> Result<Expansion, ExpansionError> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((object.uid().to_owned(), std::thread::current().id()));
        FakeRecurrenceExpander::default().expand(object, range, limit, floating_zone)
    }
}

/// Événement validé par les faux fuseaux.
fn event(input: EventInput) -> Event {
    Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("événement refusé : {e}"))
}

fn paris_at(day: Date, hour: u8, minute: u8) -> EventTime {
    EventTime::Zoned {
        local: wall(day, hour, minute),
        zone: zone("Europe/Paris"),
    }
}

fn new_york_at(day: Date, hour: u8, minute: u8) -> EventTime {
    EventTime::Zoned {
        local: wall(day, hour, minute),
        zone: zone("America/New_York"),
    }
}

fn rule(edit: impl FnOnce(&mut RecurrenceRuleInput), frequency: Frequency) -> RecurrenceRule {
    let mut input = RecurrenceRuleInput::new(frequency);
    edit(&mut input);
    RecurrenceRule::new(input).unwrap_or_else(|e| panic!("règle refusée : {e}"))
}

fn object(master: Option<Event>, overrides: Vec<Event>) -> CalendarObject {
    CalendarObject::new(master, overrides).unwrap_or_else(|e| panic!("objet refusé : {e}"))
}

fn range(start: Instant, end: Instant) -> ExpansionRange {
    ExpansionRange::new(start, end).unwrap_or_else(|e| panic!("période refusée : {e}"))
}

fn june() -> ExpansionRange {
    range(utc(date(2025, 6, 1), 0, 0), utc(date(2025, 7, 1), 0, 0))
}

fn limit(n: usize) -> OccurrenceLimit {
    OccurrenceLimit::new(n).unwrap_or(OccurrenceLimit::MAX)
}

/// Réunion hebdomadaire du lundi et du mercredi à 10 h (Paris), une
/// heure, six fois à partir du lundi 2 juin 2025.
pub fn weekly_meeting() -> EventInput {
    let mut input = EventInput::new("hebdo@norelly.test", paris_at(date(2025, 6, 2), 10, 0));
    input.end = Some(EventEnd::At(paris_at(date(2025, 6, 2), 11, 0)));
    input.title = "Point d'équipe".to_owned();
    input.rule = Some(rule(
        |r| {
            r.by_day = vec![
                WeekdayNum::every(Weekday::Monday),
                WeekdayNum::every(Weekday::Wednesday),
            ];
            r.end = RecurrenceEnd::Count(6);
        },
        Frequency::Weekly,
    ));
    input
}

fn starts(expansion: &Expansion) -> Vec<Instant> {
    expansion.occurrences.iter().map(|o| o.start).collect()
}

/// Contrat du développement des récurrences, sur ce que le faux sait
/// faire : événement seul, journée entière flottante, règle quotidienne et
/// hebdomadaire, `COUNT`, `UNTIL`, `EXDATE`, `RDATE`, occurrences
/// modifiées (déplacées dans la période, hors d'elle), borne et
/// troncature, passages à l'heure d'été et d'hiver (Paris, New York).
#[allow(clippy::too_many_lines)]
pub fn recurrence_expander_contract(expander: &impl RecurrenceExpander) {
    let paris = zone("Europe/Paris");
    let expand = |object: &CalendarObject, range: ExpansionRange, n: usize| {
        expander
            .expand(object, range, limit(n), &paris)
            .unwrap_or_else(|e| panic!("développement refusé : {e}"))
    };

    // Événement seul : dans la période, hors d'elle, à cheval sur son
    // début.
    let mut single = EventInput::new("seul@norelly.test", paris_at(date(2025, 6, 10), 9, 0));
    single.end = Some(EventEnd::At(paris_at(date(2025, 6, 10), 10, 30)));
    let single = object(Some(event(single)), vec![]);
    let found = expand(&single, june(), 10);
    assert_eq!(
        found,
        Expansion {
            occurrences: vec![Occurrence {
                recurrence_id: None,
                start: utc(date(2025, 6, 10), 7, 0),
                end: utc(date(2025, 6, 10), 8, 30),
                source: OccurrenceSource::Master,
            }],
            truncated: false,
        }
    );
    let july = range(utc(date(2025, 7, 1), 0, 0), utc(date(2025, 8, 1), 0, 0));
    assert!(expand(&single, july, 10).occurrences.is_empty());
    let from_eight = range(utc(date(2025, 6, 10), 8, 0), utc(date(2025, 6, 11), 0, 0));
    assert_eq!(expand(&single, from_eight, 10).occurrences.len(), 1);

    // Journée entière lue dans le fuseau flottant : le 30 mars 2025 ne
    // dure que 23 heures à Paris.
    let whole = object(
        Some(event(EventInput::new(
            "jour@norelly.test",
            EventTime::Date(date(2025, 3, 30)),
        ))),
        vec![],
    );
    let march = range(utc(date(2025, 3, 1), 0, 0), utc(date(2025, 4, 1), 0, 0));
    let found = expand(&whole, march, 10);
    assert_eq!(found.occurrences.len(), 1);
    assert_eq!(found.occurrences[0].start, utc(date(2025, 3, 29), 23, 0));
    assert_eq!(found.occurrences[0].end, utc(date(2025, 3, 30), 22, 0));

    // Série hebdomadaire : lundis et mercredis, six fois.
    let series = object(Some(event(weekly_meeting())), vec![]);
    let found = expand(&series, june(), 100);
    let expected: Vec<Instant> = [2, 4, 9, 11, 16, 18]
        .iter()
        .map(|&d| utc(date(2025, 6, d), 8, 0))
        .collect();
    assert_eq!(starts(&found), expected);
    assert!(!found.truncated);
    assert_eq!(
        found.occurrences[1].recurrence_id,
        Some(paris_at(date(2025, 6, 4), 10, 0))
    );
    assert_eq!(found.occurrences[1].end, utc(date(2025, 6, 4), 9, 0));
    assert!(
        found
            .occurrences
            .iter()
            .all(|o| o.source == OccurrenceSource::Master)
    );
    // Borne égale au nombre d'occurrences : pas de troncature.
    assert!(!expand(&series, june(), 6).truncated);
    let cut = expand(&series, june(), 4);
    assert!(cut.truncated);
    assert_eq!(starts(&cut), expected[..4].to_vec());

    // EXDATE retire le 4, RDATE ajoute le jeudi 5 à 15 h.
    let mut exceptions = weekly_meeting();
    exceptions.exdates = vec![paris_at(date(2025, 6, 4), 10, 0)];
    exceptions.rdates = vec![paris_at(date(2025, 6, 5), 15, 0)];
    let found = expand(&object(Some(event(exceptions)), vec![]), june(), 100);
    assert_eq!(
        starts(&found),
        vec![
            utc(date(2025, 6, 2), 8, 0),
            utc(date(2025, 6, 5), 13, 0),
            utc(date(2025, 6, 9), 8, 0),
            utc(date(2025, 6, 11), 8, 0),
            utc(date(2025, 6, 16), 8, 0),
            utc(date(2025, 6, 18), 8, 0),
        ]
    );

    // Occurrences modifiées : le 9 déplacé au 10 à 14 h ; le 11 déplacé
    // en juillet (hors période) ; une occurrence de juillet ramenée au 20
    // juin.
    let mut forever = weekly_meeting();
    forever.rule = Some(rule(
        |r| {
            r.by_day = vec![
                WeekdayNum::every(Weekday::Monday),
                WeekdayNum::every(Weekday::Wednesday),
            ];
        },
        Frequency::Weekly,
    ));
    let moved = |original: EventTime, to: EventTime| {
        let mut input = EventInput::new("hebdo@norelly.test", to.clone());
        input.end = Some(EventEnd::Duration(
            EventDuration::new(0, 1800).unwrap_or_else(|_| panic!("durée")),
        ));
        input.recurrence_id = Some(original);
        event(input)
    };
    let modified = object(
        Some(event(forever)),
        vec![
            moved(
                paris_at(date(2025, 6, 9), 10, 0),
                paris_at(date(2025, 6, 10), 14, 0),
            ),
            moved(
                paris_at(date(2025, 6, 11), 10, 0),
                paris_at(date(2025, 7, 15), 10, 0),
            ),
            moved(
                paris_at(date(2025, 7, 7), 10, 0),
                paris_at(date(2025, 6, 20), 9, 0),
            ),
        ],
    );
    let found = expand(&modified, june(), 100);
    let monday_wednesday = |d| (utc(date(2025, 6, d), 8, 0), OccurrenceSource::Master);
    let summary: Vec<(Instant, OccurrenceSource)> = found
        .occurrences
        .iter()
        .map(|o| (o.start, o.source))
        .collect();
    assert_eq!(
        summary,
        vec![
            monday_wednesday(2),
            monday_wednesday(4),
            (utc(date(2025, 6, 10), 12, 0), OccurrenceSource::Override(0)),
            monday_wednesday(16),
            monday_wednesday(18),
            (utc(date(2025, 6, 20), 7, 0), OccurrenceSource::Override(2)),
            monday_wednesday(23),
            monday_wednesday(25),
            monday_wednesday(30),
        ]
    );
    assert_eq!(
        found.occurrences[2].recurrence_id,
        Some(paris_at(date(2025, 6, 9), 10, 0))
    );
    assert_eq!(found.occurrences[2].end, utc(date(2025, 6, 10), 12, 30));

    // Série quotidienne sans fin (New York, 9 h) : bornée par la période
    // et le nombre ; 9 h reste 9 h après le passage à l'heure d'été.
    let mut daily = EventInput::new(
        "quotidien@norelly.test",
        new_york_at(date(2025, 1, 1), 9, 0),
    );
    daily.rule = Some(rule(|_| {}, Frequency::Daily));
    let daily = object(Some(event(daily)), vec![]);
    let march = range(utc(date(2025, 3, 1), 0, 0), utc(date(2025, 3, 31), 0, 0));
    let found = expand(&daily, march, 100);
    assert_eq!(found.occurrences.len(), 30);
    assert!(!found.truncated);
    assert_eq!(found.occurrences[7].start, utc(date(2025, 3, 8), 14, 0));
    assert_eq!(found.occurrences[8].start, utc(date(2025, 3, 9), 13, 0));
    assert_eq!(
        found.occurrences[8].recurrence_id,
        Some(new_york_at(date(2025, 3, 9), 9, 0))
    );
    let found = expand(&daily, march, 10);
    assert_eq!(found.occurrences.len(), 10);
    assert!(found.truncated);
    assert_eq!(found.occurrences[0].start, utc(date(2025, 3, 1), 14, 0));

    // UNTIL (UTC) compris : du lundi 2 au jeudi 5 juin.
    let mut until = EventInput::new("jusqua@norelly.test", paris_at(date(2025, 6, 2), 10, 0));
    until.rule = Some(rule(
        |r| r.end = RecurrenceEnd::Until(EventTime::Utc(wall(date(2025, 6, 5), 8, 0))),
        Frequency::Daily,
    ));
    let found = expand(&object(Some(event(until)), vec![]), june(), 100);
    assert_eq!(found.occurrences.len(), 4);
    // Intervalle : tous les deux jours, cinq fois.
    let mut every_other =
        EventInput::new("alterne@norelly.test", paris_at(date(2025, 6, 2), 10, 0));
    every_other.rule = Some(rule(
        |r| {
            r.interval = 2;
            r.end = RecurrenceEnd::Count(5);
        },
        Frequency::Daily,
    ));
    let found = expand(&object(Some(event(every_other)), vec![]), june(), 100);
    assert_eq!(
        starts(&found),
        [2, 4, 6, 8, 10]
            .iter()
            .map(|&d| utc(date(2025, 6, d), 8, 0))
            .collect::<Vec<_>>()
    );

    // Passages à l'heure d'été et d'hiver : 2 h 30 chaque jour à Paris.
    let mut night = EventInput::new("nuit@norelly.test", paris_at(date(2025, 3, 28), 2, 30));
    night.rule = Some(rule(|_| {}, Frequency::Daily));
    let night = object(Some(event(night)), vec![]);
    let spring = range(utc(date(2025, 3, 29), 0, 0), utc(date(2025, 4, 1), 0, 0));
    assert_eq!(
        starts(&expand(&night, spring, 10)),
        vec![
            utc(date(2025, 3, 29), 1, 30),
            // 2 h 30 n'existe pas : 3 h 30 à l'heure d'été.
            utc(date(2025, 3, 30), 1, 30),
            utc(date(2025, 3, 31), 0, 30),
        ]
    );
    let autumn = range(utc(date(2025, 10, 25), 0, 0), utc(date(2025, 10, 28), 0, 0));
    assert_eq!(
        starts(&expand(&night, autumn, 10)),
        vec![
            utc(date(2025, 10, 25), 0, 30),
            // 2 h 30 existe deux fois : la première.
            utc(date(2025, 10, 26), 0, 30),
            utc(date(2025, 10, 27), 1, 30),
        ]
    );
    let mut ny_night =
        EventInput::new("nuit-ny@norelly.test", new_york_at(date(2025, 3, 7), 2, 30));
    ny_night.rule = Some(rule(|_| {}, Frequency::Daily));
    let ny_night = object(Some(event(ny_night)), vec![]);
    let spring = range(utc(date(2025, 3, 8), 0, 0), utc(date(2025, 3, 11), 0, 0));
    assert_eq!(
        starts(&expand(&ny_night, spring, 10)),
        vec![
            utc(date(2025, 3, 8), 7, 30),
            utc(date(2025, 3, 9), 7, 30),
            utc(date(2025, 3, 10), 6, 30),
        ]
    );
    let mut ny_fold = EventInput::new(
        "matin-ny@norelly.test",
        new_york_at(date(2025, 11, 1), 1, 30),
    );
    ny_fold.rule = Some(rule(|r| r.end = RecurrenceEnd::Count(3), Frequency::Daily));
    let ny_fold = object(Some(event(ny_fold)), vec![]);
    let november = range(utc(date(2025, 11, 1), 0, 0), utc(date(2025, 11, 5), 0, 0));
    assert_eq!(
        starts(&expand(&ny_fold, november, 10)),
        vec![
            utc(date(2025, 11, 1), 5, 30),
            utc(date(2025, 11, 2), 5, 30),
            utc(date(2025, 11, 3), 6, 30),
        ]
    );

    // Fuseau flottant inconnu.
    assert_eq!(
        expander.expand(&single, june(), limit(10), &zone("Mars/Olympus")),
        Err(ExpansionError::UnknownTimeZone)
    );
}

// ---------------------------------------------------------------------
// iCalendar
// ---------------------------------------------------------------------

/// Fichiers écrits par le faux, avec la méthode et les objets qu'ils
/// portent.
type Exported = Arc<Mutex<Vec<(Vec<u8>, Option<Method>, Vec<CalendarObject>)>>>;

/// Fichiers de tâches écrits par le faux, avec les tâches qu'ils portent.
type ExportedTasks = Arc<Mutex<Vec<(Vec<u8>, Vec<Task>)>>>;

/// Faux traducteur iCalendar : rend `decoded` pour les octets `known`, et
/// les objets d'un fichier qu'il a lui-même écrit (un numéro d'ordre) ;
/// refuse tout autre contenu, et tout fichier trop gros.
#[derive(Debug, Clone)]
pub struct FakeCalendarCodec {
    pub known: Vec<u8>,
    pub decoded: DecodedCalendar,
    exported: Exported,
    /// Horodatages des messages iTIP écrits, dans l'ordre.
    stamps: Arc<Mutex<Vec<Instant>>>,
    /// Agents d'envoi des ressources écrites pour un serveur, dans l'ordre.
    agents: Arc<Mutex<Vec<norelly_domain::calendar::remote::ScheduleAgent>>>,
    /// Fichiers de tâches écrits, avec les tâches qu'ils portent.
    exported_tasks: ExportedTasks,
}

impl FakeCalendarCodec {
    #[must_use]
    pub fn new(known: Vec<u8>, decoded: DecodedCalendar) -> Self {
        Self {
            known,
            decoded,
            exported: Arc::default(),
            stamps: Arc::default(),
            agents: Arc::default(),
            exported_tasks: Arc::default(),
        }
    }

    /// Agents d'envoi des ressources écrites pour un serveur, dans l'ordre.
    #[must_use]
    pub fn agents(&self) -> Vec<norelly_domain::calendar::remote::ScheduleAgent> {
        self.agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Horodatages des messages iTIP écrits, dans l'ordre.
    #[must_use]
    pub fn stamps(&self) -> Vec<Instant> {
        self.stamps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn event_count(objects: &[CalendarObject]) -> usize {
    objects
        .iter()
        .map(|o| usize::from(o.master().is_some()) + o.overrides().len())
        .sum()
}

impl CalendarCodec for FakeCalendarCodec {
    fn decode(&self, bytes: &[u8]) -> Result<DecodedCalendar, CalendarCodecError> {
        if bytes.len() > MAX_ICALENDAR_BYTES {
            return Err(CalendarCodecError::TooLarge);
        }
        if bytes == self.known.as_slice() {
            return Ok(self.decoded.clone());
        }
        if let Some((_, tasks)) = self
            .exported_tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(written, _)| written == bytes)
        {
            return Ok(DecodedCalendar {
                method: None,
                objects: Vec::new(),
                skipped: 0,
                tasks: DecodedTasks {
                    tasks: tasks.clone(),
                    skipped: 0,
                },
            });
        }
        let exported = self.exported.lock().unwrap_or_else(PoisonError::into_inner);
        exported
            .iter()
            .find(|(written, _, _)| written == bytes)
            .map(|(_, method, objects)| DecodedCalendar {
                tasks: Default::default(),
                method: *method,
                objects: objects.clone(),
                skipped: 0,
            })
            .ok_or(CalendarCodecError::NotICalendar)
    }

    fn encode(&self, objects: &[CalendarObject]) -> Result<Vec<u8>, CalendarCodecError> {
        if event_count(objects) > MAX_ICALENDAR_EVENTS {
            return Err(CalendarCodecError::TooManyEvents);
        }
        Ok(self.export(None, objects))
    }

    fn encode_calendar(
        &self,
        name: &CalendarName,
        objects: &[CalendarObject],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        let _ = (name, stamp);
        if event_count(objects) > MAX_ICALENDAR_EVENTS {
            return Err(CalendarCodecError::TooManyEvents);
        }
        Ok(self.export(None, objects))
    }

    fn encode_itip(
        &self,
        method: Method,
        object: &CalendarObject,
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.stamps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(stamp);
        Ok(self.export(Some(method), std::slice::from_ref(object)))
    }

    fn encode_resource(
        &self,
        object: &CalendarObject,
        stamp: Instant,
        agent: norelly_domain::calendar::remote::ScheduleAgent,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(agent);
        self.stamps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(stamp);
        Ok(self.export(None, std::slice::from_ref(object)))
    }

    fn encode_task(&self, task: &Task, stamp: Instant) -> Result<Vec<u8>, CalendarCodecError> {
        let _ = stamp;
        Ok(self.export_tasks(std::slice::from_ref(task)))
    }

    fn encode_task_list(
        &self,
        name: &TaskListName,
        tasks: &[Task],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        let _ = (name, stamp);
        if tasks.len() > MAX_ICALENDAR_TASKS {
            return Err(CalendarCodecError::TooManyEvents);
        }
        Ok(self.export_tasks(tasks))
    }
}

impl FakeCalendarCodec {
    /// Numéro d'ordre d'un fichier de tâches écrit.
    fn export_tasks(&self, tasks: &[Task]) -> Vec<u8> {
        let mut exported = self
            .exported_tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let bytes = format!("tâches factices n° {}", exported.len()).into_bytes();
        exported.push((bytes.clone(), tasks.to_vec()));
        bytes
    }

    /// Numéro d'ordre d'un fichier écrit ; comme l'adaptateur, le faux
    /// n'écrit pas les marques propres au poste (lien vers un mail,
    /// invitation reçue).
    fn export(&self, method: Option<Method>, objects: &[CalendarObject]) -> Vec<u8> {
        let mut exported = self.exported.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = format!("agenda factice n° {}", exported.len()).into_bytes();
        exported.push((
            bytes.clone(),
            method,
            objects.iter().map(without_local_marks).collect(),
        ));
        bytes
    }
}

/// Fichier d'exemple du contrat : une série hebdomadaire à Paris avec une
/// exception, une occurrence modifiée, un lien vers un mail
/// (`X-NORELLY-MAIL`, écarté : le lien n'entre jamais par un fichier), un
/// rappel affiché (lu dans le modèle), une
/// propriété inconnue et un rappel sonore (gardés opaques), un événement
/// d'une journée ; et des tâches : une à faire (échéance à Paris, priorité
/// et rappel gardés opaques), une faite (échéance en date seule), un VTODO
/// sans `UID` et une occurrence modifiée d'une tâche répétée (écartés).
pub const SAMPLE_ICALENDAR: &str = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Norelly//Tests//FR\r\n\
BEGIN:VEVENT\r\n\
UID:hebdo@norelly.test\r\n\
SEQUENCE:2\r\n\
DTSTART;TZID=Europe/Paris:20250602T100000\r\n\
DTEND;TZID=Europe/Paris:20250602T110000\r\n\
SUMMARY:Point d'équipe\\, hebdomadaire\r\n\
LOCATION:Salle 2\r\n\
DESCRIPTION:Ordre du jour :\\nbudget\r\n\
RRULE:FREQ=WEEKLY;COUNT=6;BYDAY=MO,WE\r\n\
EXDATE;TZID=Europe/Paris:20250604T100000\r\n\
X-NORELLY-MAIL:7/origine.1@mail.example\r\n\
X-NORELLY-TEST:valeur\r\n\
BEGIN:VALARM\r\n\
ACTION:DISPLAY\r\n\
TRIGGER:-PT15M\r\n\
DESCRIPTION:Rappel\r\n\
END:VALARM\r\n\
BEGIN:VALARM\r\n\
ACTION:AUDIO\r\n\
TRIGGER:-PT5M\r\n\
END:VALARM\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:hebdo@norelly.test\r\n\
RECURRENCE-ID;TZID=Europe/Paris:20250609T100000\r\n\
DTSTART;TZID=Europe/Paris:20250610T140000\r\n\
DURATION:PT30M\r\n\
SUMMARY:Point d'équipe (déplacé)\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:conges@norelly.test\r\n\
DTSTART;VALUE=DATE:20250714\r\n\
DTEND;VALUE=DATE:20250715\r\n\
SUMMARY:Fête nationale\r\n\
END:VEVENT\r\n\
BEGIN:VTODO\r\n\
UID:rapport@norelly.test\r\n\
SUMMARY:Rendre le rapport\r\n\
DESCRIPTION:Relire\\nla conclusion\r\n\
DUE;TZID=Europe/Paris:20250603T180000\r\n\
STATUS:NEEDS-ACTION\r\n\
PRIORITY:1\r\n\
BEGIN:VALARM\r\n\
ACTION:DISPLAY\r\n\
TRIGGER:-PT1H\r\n\
DESCRIPTION:Rappel\r\n\
END:VALARM\r\n\
END:VTODO\r\n\
BEGIN:VTODO\r\n\
UID:facture@norelly.test\r\n\
SUMMARY:Payer la facture\r\n\
DUE;VALUE=DATE:20250530\r\n\
STATUS:COMPLETED\r\n\
COMPLETED:20250529T120000Z\r\n\
END:VTODO\r\n\
BEGIN:VTODO\r\n\
SUMMARY:Sans UID\r\n\
END:VTODO\r\n\
BEGIN:VTODO\r\n\
UID:rapport@norelly.test\r\n\
RECURRENCE-ID;TZID=Europe/Paris:20250610T180000\r\n\
SUMMARY:Occurrence\r\n\
END:VTODO\r\n\
END:VCALENDAR\r\n";

/// Propriétés inconnues de la série de [`SAMPLE_ICALENDAR`], telles que
/// le traducteur les garde.
pub const SAMPLE_OPAQUE: &str = "X-NORELLY-TEST:valeur\r\n\
BEGIN:VALARM\r\n\
ACTION:AUDIO\r\n\
TRIGGER:-PT5M\r\n\
END:VALARM\r\n";

/// Objets de [`SAMPLE_ICALENDAR`].
#[must_use]
pub fn sample_calendar() -> DecodedCalendar {
    let mut series = EventInput::new("hebdo@norelly.test", paris_at(date(2025, 6, 2), 10, 0));
    series.sequence = 2;
    series.end = Some(EventEnd::At(paris_at(date(2025, 6, 2), 11, 0)));
    series.title = "Point d'équipe, hebdomadaire".to_owned();
    series.location = "Salle 2".to_owned();
    series.description = "Ordre du jour :\nbudget".to_owned();
    series.rule = Some(rule(
        |r| {
            r.by_day = vec![
                WeekdayNum::every(Weekday::Monday),
                WeekdayNum::every(Weekday::Wednesday),
            ];
            r.end = RecurrenceEnd::Count(6);
        },
        Frequency::Weekly,
    ));
    series.exdates = vec![paris_at(date(2025, 6, 4), 10, 0)];
    series.reminders = vec![Reminder::before_start(15).unwrap_or_else(|_| panic!("rappel"))];
    series.extra = OpaqueProperties::new(SAMPLE_OPAQUE.to_owned())
        .unwrap_or_else(|_| panic!("propriétés opaques"));

    let mut moved = EventInput::new("hebdo@norelly.test", paris_at(date(2025, 6, 10), 14, 0));
    moved.recurrence_id = Some(paris_at(date(2025, 6, 9), 10, 0));
    moved.end = Some(EventEnd::Duration(
        EventDuration::new(0, 1800).unwrap_or_else(|_| panic!("durée")),
    ));
    moved.title = "Point d'équipe (déplacé)".to_owned();

    let mut holiday = EventInput::new("conges@norelly.test", EventTime::Date(date(2025, 7, 14)));
    holiday.end = Some(EventEnd::At(EventTime::Date(date(2025, 7, 15))));
    holiday.title = "Fête nationale".to_owned();

    DecodedCalendar {
        tasks: DecodedTasks {
            tasks: crate::tasks_contracts::sample_tasks(),
            skipped: 2,
        },
        method: None,
        objects: vec![
            object(Some(event(series)), vec![event(moved)]),
            object(Some(event(holiday)), vec![]),
        ],
        skipped: 0,
    }
}

/// Contrat de la lecture et de l'écriture iCalendar : `sample` se lit en
/// `expected` ; contenu inconnu, vide ou trop gros refusé ; un fichier
/// écrit se relit en les mêmes objets, sans leur lien vers un mail ; trop
/// d'événements refusés.
pub fn calendar_codec_contract(
    codec: &impl CalendarCodec,
    sample: &[u8],
    expected: &DecodedCalendar,
) {
    assert_eq!(codec.decode(sample).as_ref(), Ok(expected));
    assert_eq!(
        codec.decode(b"\x00\x01\x02 rien de connu"),
        Err(CalendarCodecError::NotICalendar)
    );
    assert_eq!(codec.decode(b""), Err(CalendarCodecError::NotICalendar));
    let mut big = sample.to_vec();
    big.resize(MAX_ICALENDAR_BYTES + 1, b'\n');
    assert_eq!(codec.decode(&big), Err(CalendarCodecError::TooLarge));

    let written = codec
        .encode(&expected.objects)
        .unwrap_or_else(|e| panic!("écriture refusée : {e}"));
    assert_eq!(
        codec.decode(&written),
        Ok(DecodedCalendar {
            tasks: Default::default(),
            method: None,
            objects: expected.objects.clone(),
            skipped: 0,
        })
    );

    // Le lien vers un mail reste sur ce poste : il ne sort ni n'entre par
    // un fichier.
    let mut linked = EventInput::new("lien@norelly.test", EventTime::Date(date(2025, 1, 1)));
    linked.mail_link = Some(
        MailLink::new(
            AccountId::new(7).unwrap_or_else(|_| panic!("compte")),
            "origine.1@mail.example",
        )
        .unwrap_or_else(|_| panic!("lien")),
    );
    let linked = object(Some(event(linked)), vec![]);
    let written = codec
        .encode(std::slice::from_ref(&linked))
        .unwrap_or_else(|e| panic!("écriture refusée : {e}"));
    assert_eq!(
        codec.decode(&written),
        Ok(DecodedCalendar {
            tasks: Default::default(),
            method: None,
            objects: vec![without_mail_links(&linked)],
            skipped: 0,
        })
    );

    let one = |i: usize| {
        let mut input = EventInput::new(
            format!("{i}@norelly.test"),
            EventTime::Date(date(2025, 1, 1)),
        );
        input.title = "x".to_owned();
        object(Some(event(input)), vec![])
    };
    let too_many: Vec<CalendarObject> = (0..=MAX_ICALENDAR_EVENTS).map(one).collect();
    assert_eq!(
        codec.encode(&too_many),
        Err(CalendarCodecError::TooManyEvents)
    );

    // Export d'un agenda entier : relu en les mêmes objets (à
    // l'horodatage près), sans méthode iTIP ni lien vers un mail.
    let name = CalendarName::new("Travail, perso").unwrap_or_else(|_| panic!("nom"));
    let mut objects = expected.objects.clone();
    objects.push(linked.clone());
    let written = codec
        .encode_calendar(&name, &objects, itip_stamp())
        .unwrap_or_else(|e| panic!("export refusé : {e}"));
    let decoded = codec
        .decode(&written)
        .unwrap_or_else(|e| panic!("relecture de l'export refusée : {e}"));
    assert_eq!(decoded.method, None);
    assert_eq!(decoded.skipped, 0);
    assert_eq!(
        decoded
            .objects
            .iter()
            .map(without_stamp)
            .collect::<Vec<_>>(),
        objects
            .iter()
            .map(|o| without_stamp(&without_local_marks(o)))
            .collect::<Vec<_>>(),
        "export relu différent"
    );
    assert_eq!(
        codec.encode_calendar(&name, &too_many, itip_stamp()),
        Err(CalendarCodecError::TooManyEvents)
    );
}

/// Invitation d'exemple du contrat : `METHOD:REQUEST`, un organisateur,
/// deux participants (rôles, réponses, attente de réponse) et un statut.
pub const SAMPLE_INVITATION: &str = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Norelly//Tests//FR\r\n\
METHOD:REQUEST\r\n\
BEGIN:VEVENT\r\n\
UID:revue@norelly.test\r\n\
SEQUENCE:1\r\n\
DTSTART;TZID=Europe/Paris:20250602T100000\r\n\
DTEND;TZID=Europe/Paris:20250602T110000\r\n\
SUMMARY:Revue de projet\r\n\
STATUS:TENTATIVE\r\n\
ORGANIZER;CN=Alice Martin:mailto:alice@example.com\r\n\
ATTENDEE;CN=Alice Martin;ROLE=CHAIR;PARTSTAT=ACCEPTED:mailto:alice@example.com\r\n\
ATTENDEE;ROLE=OPT-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:bob@example.org\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

/// Objet de [`SAMPLE_INVITATION`].
#[must_use]
pub fn sample_invitation() -> DecodedCalendar {
    let address = |raw: &str| EmailAddress::parse(raw).unwrap_or_else(|_| panic!("{raw}"));
    let mut input = EventInput::new("revue@norelly.test", paris_at(date(2025, 6, 2), 10, 0));
    input.sequence = 1;
    input.end = Some(EventEnd::At(paris_at(date(2025, 6, 2), 11, 0)));
    input.title = "Revue de projet".to_owned();
    input.status = Some(EventStatus::Tentative);
    let mut organizer = Organizer::new(address("alice@example.com"));
    organizer.name = "Alice Martin".to_owned();
    input.organizer = Some(organizer);
    let mut chair = Attendee::new(address("alice@example.com"));
    chair.name = "Alice Martin".to_owned();
    chair.role = AttendeeRole::Chair;
    chair.partstat = PartStat::Accepted;
    let mut guest = Attendee::new(address("bob@example.org"));
    guest.role = AttendeeRole::Optional;
    guest.rsvp = true;
    input.attendees = vec![chair, guest];
    DecodedCalendar {
        tasks: Default::default(),
        method: Some(Method::Request),
        objects: vec![object(Some(event(input)), vec![])],
        skipped: 0,
    }
}

/// Horodatage (`DTSTAMP`) des messages iTIP écrits par les contrats :
/// 1er décembre 2026, 9 h 30 UTC.
#[must_use]
pub fn itip_stamp() -> Instant {
    Instant::saturating_from_unix_seconds(1_796_117_400)
}

/// L'objet sans l'horodatage (`DTSTAMP`, lu dans le modèle et gardé
/// parmi ses propriétés inconnues) : il change à chaque message iTIP
/// écrit.
#[must_use]
pub fn without_stamp(object: &CalendarObject) -> CalendarObject {
    let strip = |event: &Event| {
        let mut input = event.input().clone();
        let kept: String = input
            .extra
            .as_str()
            .split_inclusive("\r\n")
            .filter(|line| {
                !line
                    .get(..8)
                    .is_some_and(|name| name.eq_ignore_ascii_case("DTSTAMP:"))
            })
            .collect();
        input.extra = OpaqueProperties::new(kept).unwrap_or_else(|_| panic!("opaque"));
        input.stamp = None;
        Event::new(input, &FakeTimeZones).unwrap_or_else(|_| panic!("événement"))
    };
    CalendarObject::new(
        object.master().map(strip),
        object.overrides().iter().map(strip).collect(),
    )
    .unwrap_or_else(|_| panic!("objet"))
}

/// Contrat des messages iTIP : `sample` se lit en `expected` (méthode,
/// organisateur, participants, statut) ; un message écrit avec une
/// méthode se relit avec elle, sans les marques propres au poste.
pub fn calendar_codec_itip_contract(
    codec: &impl CalendarCodec,
    sample: &[u8],
    expected: &DecodedCalendar,
) {
    assert_eq!(codec.decode(sample).as_ref(), Ok(expected));
    let Some(original) = expected.objects.first() else {
        panic!("invitation sans objet");
    };
    let master = original.master().unwrap_or_else(|| panic!("série"));
    let invited_as = master.input().attendees.last().map(|a| a.address.clone());
    let marked = object(
        Some(master.received(ReceivedInvitation::new(invited_as), None)),
        vec![],
    );
    for method in [Method::Reply, Method::Cancel, Method::Counter] {
        let written = codec
            .encode_itip(method, &marked, itip_stamp())
            .unwrap_or_else(|e| panic!("écriture refusée : {e}"));
        let decoded = codec
            .decode(&written)
            .unwrap_or_else(|e| panic!("relecture refusée : {e}"));
        assert_eq!(decoded.method, Some(method));
        assert_eq!(decoded.skipped, 0);
        assert_eq!(
            decoded
                .objects
                .iter()
                .map(without_stamp)
                .collect::<Vec<_>>(),
            vec![without_local_marks(&marked)]
        );
    }
}

/// Les occurrences de `expansion` par début, pour comparer deux
/// développements.
#[must_use]
pub fn occurrence_map(expansion: &Expansion) -> HashMap<Instant, (Instant, OccurrenceSource)> {
    expansion
        .occurrences
        .iter()
        .map(|o| (o.start, (o.end, o.source)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faux_fuseaux_respectent_le_contrat() {
        time_zones_contract(&FakeTimeZones);
    }

    #[test]
    fn faux_developpement_respecte_le_contrat() {
        recurrence_expander_contract(&FakeRecurrenceExpander::default());
    }

    #[test]
    fn faux_traducteur_respecte_le_contrat() {
        let decoded = sample_calendar();
        let codec = FakeCalendarCodec::new(SAMPLE_ICALENDAR.as_bytes().to_vec(), decoded.clone());
        calendar_codec_contract(&codec, SAMPLE_ICALENDAR.as_bytes(), &decoded);
    }

    #[test]
    fn faux_traducteur_respecte_le_contrat_itip() {
        let decoded = sample_invitation();
        let codec = FakeCalendarCodec::new(SAMPLE_INVITATION.as_bytes().to_vec(), decoded.clone());
        calendar_codec_itip_contract(&codec, SAMPLE_INVITATION.as_bytes(), &decoded);
    }

    #[test]
    fn faux_developpement_refuse_les_regles_qu_il_ne_sait_pas_faire() {
        let mut monthly = EventInput::new("mois@norelly.test", paris_at(date(2025, 6, 2), 10, 0));
        monthly.rule = Some(rule(|_| {}, Frequency::Monthly));
        let monthly = object(Some(event(monthly)), vec![]);
        assert_eq!(
            FakeRecurrenceExpander::default().expand(
                &monthly,
                june(),
                limit(10),
                &zone("Europe/Paris")
            ),
            Err(ExpansionError::InvalidSeries)
        );
    }
}
