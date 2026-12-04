//! Disponibilités et créneaux libres d'une réunion, sans E/S.
//!
//! - [`blocks_time`] et [`busy_periods`] : ce qui occupe l'agenda de
//!   l'utilisateur (un événement libre, `TRANSP:TRANSPARENT`, annulé ou
//!   refusé n'occupe rien) ;
//! - [`merge_busy`] : périodes occupées triées et fusionnées ;
//! - [`AvailabilityWindow`] : jours examinés, dans le fuseau de
//!   l'utilisateur, au plus [`MAX_AVAILABILITY_DAYS`] ;
//! - [`WorkingHours`] : heures de travail (par défaut du lundi au
//!   vendredi, de 9 h à 18 h) ;
//! - [`free_slots`] : moments libres pendant les heures de travail, assez
//!   longs pour la réunion, jamais dans le passé ;
//! - [`suggest_slots`] : créneaux proposés, un par moment libre, au plus
//!   [`MAX_SUGGESTIONS`].
//!
//! L'instant courant et les fuseaux sont reçus en paramètres.

use super::event::Event;
use super::expansion::{ExpansionRange, Occurrence, OccurrenceSource};
use super::itip::{EventStatus, PartStat};
use super::object::CalendarObject;
use super::period::{PeriodError, local_days};
use super::time::{Date, DateTime, Instant, Time, TimeZoneId, Weekday};
use super::zone::zoned_instant;
use crate::ports::TimeZones;

#[cfg(test)]
mod tests;

/// Jours examinés au plus (un mois).
pub const MAX_AVAILABILITY_DAYS: u32 = 31;
/// Créneaux proposés au plus.
pub const MAX_SUGGESTIONS: usize = 10;
/// Moments libres rendus au plus.
pub const MAX_FREE_SLOTS: usize = 200;
/// Périodes occupées lues au plus pour une personne (au-delà, ses
/// disponibilités sont tenues pour inconnues).
pub const MAX_BUSY_PERIODS: usize = 2_000;
/// Pas des créneaux proposés, depuis le début des heures de travail.
pub const SLOT_STEP_SECONDS: i64 = 30 * 60;
/// Durée d'une réunion, en minutes : au moins…
pub const MIN_MEETING_MINUTES: u32 = 5;
/// … et au plus (une journée de travail).
pub const MAX_MEETING_MINUTES: u32 = 10 * 60;

/// Période de `start` (compris) à `end` (exclu), non vide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeSlot {
    start: Instant,
    end: Instant,
}

impl TimeSlot {
    /// Période non vide ; `None` si `end` n'est pas après `start`.
    #[must_use]
    pub fn new(start: Instant, end: Instant) -> Option<Self> {
        (end > start).then_some(Self { start, end })
    }

    #[must_use]
    pub const fn start(self) -> Instant {
        self.start
    }

    #[must_use]
    pub const fn end(self) -> Instant {
        self.end
    }

    fn seconds(self) -> i64 {
        self.end.unix_seconds() - self.start.unix_seconds()
    }
}

/// L'événement occupe-t-il l'agenda de l'utilisateur ? Non s'il est
/// marqué libre (`TRANSP:TRANSPARENT`), annulé, ou si l'utilisateur a
/// refusé l'invitation.
#[must_use]
pub fn blocks_time(event: &Event) -> bool {
    let input = event.input();
    input.transparency == super::event::Transparency::Busy
        && input.status != Some(EventStatus::Cancelled)
        && event.invitation_state() != Some(PartStat::Declined)
}

/// Périodes occupées par des occurrences : celles dont l'événement
/// ([`blocks_time`]) occupe l'agenda, de durée non nulle, hors de l'objet
/// d'`UID` `exclude` (la réunion qu'on modifie n'occupe pas son propre
/// créneau).
pub fn busy_periods<'a>(
    occurrences: impl IntoIterator<Item = (&'a CalendarObject, &'a Occurrence)>,
    exclude: Option<&str>,
) -> Vec<TimeSlot> {
    occurrences
        .into_iter()
        .filter(|(object, _)| exclude != Some(object.uid()))
        .filter(|(object, occurrence)| {
            let event = match occurrence.source {
                OccurrenceSource::Master => object.master(),
                OccurrenceSource::Override(rank) => object.overrides().get(rank),
            };
            event.is_some_and(blocks_time)
        })
        .filter_map(|(_, occurrence)| TimeSlot::new(occurrence.start, occurrence.end))
        .collect()
}

/// Périodes triées, celles qui se chevauchent ou se touchent fusionnées.
pub fn merge_busy(periods: impl IntoIterator<Item = TimeSlot>) -> Vec<TimeSlot> {
    let mut sorted: Vec<TimeSlot> = periods.into_iter().collect();
    sorted.sort();
    let mut merged: Vec<TimeSlot> = Vec::with_capacity(sorted.len());
    for slot in sorted {
        match merged.last_mut() {
            Some(last) if slot.start <= last.end => last.end = last.end.max(slot.end),
            _ => merged.push(slot),
        }
    }
    merged
}

/// Heures de travail : de `start` à `end` les jours ouvrés.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkingHours {
    start: Time,
    end: Time,
    /// Jours ouvrés, par rang (0 : lundi).
    days: [bool; 7],
}

impl WorkingHours {
    /// Heures de `start` à `end` (après `start`), au moins un jour ouvré.
    #[must_use]
    pub fn new(start: Time, end: Time, days: [bool; 7]) -> Option<Self> {
        (start < end && days.contains(&true)).then_some(Self { start, end, days })
    }

    /// Le jour `day` est-il ouvré ?
    #[must_use]
    pub fn works_on(&self, day: Weekday) -> bool {
        self.days[usize::from(day.index())]
    }
}

impl Default for WorkingHours {
    /// Du lundi au vendredi, de 9 h à 18 h.
    fn default() -> Self {
        Self {
            start: Time::new(9, 0, 0).unwrap_or(Time::MIDNIGHT),
            end: Time::new(18, 0, 0).unwrap_or(Time::MIDNIGHT),
            days: [true, true, true, true, true, false, false],
        }
    }
}

/// Durée d'une réunion, de [`MIN_MEETING_MINUTES`] à
/// [`MAX_MEETING_MINUTES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeetingLength(u32);

impl MeetingLength {
    #[must_use]
    pub fn new(minutes: u32) -> Option<Self> {
        (MIN_MEETING_MINUTES..=MAX_MEETING_MINUTES)
            .contains(&minutes)
            .then_some(Self(minutes))
    }

    #[must_use]
    pub const fn minutes(self) -> u32 {
        self.0
    }

    const fn seconds(self) -> i64 {
        self.0 as i64 * 60
    }
}

/// Jours examinés refusés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AvailabilityError {
    #[error("aucun jour")]
    Empty,
    #[error("plus de {MAX_AVAILABILITY_DAYS} jours")]
    TooLong,
    #[error("fuseau inconnu")]
    UnknownZone,
    #[error("jours hors des années 1 à 9999")]
    OutOfRange,
}

impl From<PeriodError> for AvailabilityError {
    fn from(error: PeriodError) -> Self {
        match error {
            PeriodError::Empty => Self::Empty,
            PeriodError::TooLong => Self::TooLong,
            PeriodError::UnknownZone => Self::UnknownZone,
            PeriodError::OutOfRange => Self::OutOfRange,
        }
    }
}

/// Jours examinés : `days` jours à partir de `first`, de minuit à minuit
/// dans le fuseau de l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailabilityWindow {
    first: Date,
    days: u32,
    zone: TimeZoneId,
    range: ExpansionRange,
}

impl AvailabilityWindow {
    /// De 1 à [`MAX_AVAILABILITY_DAYS`] jours à partir de `first`, dans le
    /// fuseau `zone`.
    pub fn new(
        first: Date,
        days: u32,
        zone: TimeZoneId,
        zones: &impl TimeZones,
    ) -> Result<Self, AvailabilityError> {
        if days == 0 {
            return Err(AvailabilityError::Empty);
        }
        if days > MAX_AVAILABILITY_DAYS {
            return Err(AvailabilityError::TooLong);
        }
        let end = first
            .add_days(i64::from(days))
            .ok_or(AvailabilityError::OutOfRange)?;
        let range = local_days(first, end, &zone, zones)?;
        Ok(Self {
            first,
            days,
            zone,
            range,
        })
    }

    /// Période couverte, de minuit du premier jour à minuit après le
    /// dernier.
    #[must_use]
    pub const fn range(&self) -> ExpansionRange {
        self.range
    }

    #[must_use]
    pub const fn zone(&self) -> &TimeZoneId {
        &self.zone
    }

    /// Jours examinés, dans l'ordre.
    fn dates(&self) -> impl Iterator<Item = Date> + '_ {
        (0..i64::from(self.days)).filter_map(|offset| self.first.add_days(offset))
    }
}

/// Premier instant au plus tôt `at`, sur le pas des créneaux compté
/// depuis `origin`.
fn align_up(origin: Instant, at: Instant) -> Option<Instant> {
    let elapsed = at.unix_seconds() - origin.unix_seconds();
    if elapsed <= 0 {
        return Some(origin);
    }
    let steps = (elapsed + SLOT_STEP_SECONDS - 1) / SLOT_STEP_SECONDS;
    origin.checked_add(steps * SLOT_STEP_SECONDS)
}

/// Moments libres des jours de `window`, pendant les heures de travail
/// `hours` : hors des périodes `busy`, pas avant `now`, commençant sur le
/// pas des créneaux ([`SLOT_STEP_SECONDS`] depuis le début des heures de
/// travail du jour), d'au moins `length`. Dans l'ordre, au plus
/// [`MAX_FREE_SLOTS`].
pub fn free_slots(
    window: &AvailabilityWindow,
    hours: &WorkingHours,
    busy: &[TimeSlot],
    now: Instant,
    length: MeetingLength,
    zones: &impl TimeZones,
) -> Result<Vec<TimeSlot>, AvailabilityError> {
    let busy = merge_busy(busy.iter().copied());
    let mut free = Vec::new();
    for date in window.dates() {
        if !hours.works_on(date.weekday()) {
            continue;
        }
        let at = |time: Time| {
            zoned_instant(zones, window.zone(), DateTime::new(date, time)).map_err(|e| {
                match PeriodError::from(e) {
                    PeriodError::UnknownZone => AvailabilityError::UnknownZone,
                    _ => AvailabilityError::OutOfRange,
                }
            })
        };
        let day_start = at(hours.start)?;
        let day_end = at(hours.end)?;
        // Intervalles entre les périodes occupées du jour, puis jusqu'à la
        // fin des heures de travail.
        let mut cursor = day_start.max(now);
        let mut gaps = Vec::new();
        for period in busy
            .iter()
            .filter(|p| p.end > day_start && p.start < day_end)
        {
            gaps.push((cursor, period.start));
            cursor = cursor.max(period.end);
        }
        gaps.push((cursor, day_end));
        for (from, to) in gaps {
            if let Some(start) = align_up(day_start, from)
                && let Some(slot) = TimeSlot::new(start, to.min(day_end))
                && slot.seconds() >= length.seconds()
            {
                free.push(slot);
                if free.len() == MAX_FREE_SLOTS {
                    return Ok(free);
                }
            }
        }
    }
    Ok(free)
}

/// Créneaux proposés pour une réunion de `length` : le début de chaque
/// moment libre de `free` assez long, au plus `limit` (borné à
/// [`MAX_SUGGESTIONS`]).
#[must_use]
pub fn suggest_slots(free: &[TimeSlot], length: MeetingLength, limit: usize) -> Vec<TimeSlot> {
    free.iter()
        .filter_map(|slot| {
            let end = slot.start.checked_add(length.seconds())?;
            (end <= slot.end).then_some(TimeSlot {
                start: slot.start,
                end,
            })
        })
        .take(limit.min(MAX_SUGGESTIONS))
        .collect()
}
