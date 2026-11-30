//! Fuseaux IANA par `jiff`, base embarquée (`tzdb-bundle-always`).

use jiff::Timestamp;
use jiff::tz::{AmbiguousOffset, Offset, TimeZone};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId, UtcOffset};
use norelly_domain::calendar::zone::{LocalResolution, LocalTime, TimeZoneError};

/// Fuseau de nom exactement `zone` (casse comprise, comme la liste de
/// `calcard-next`) dans la base embarquée.
pub(crate) fn time_zone(zone: &TimeZoneId) -> Result<TimeZone, TimeZoneError> {
    TimeZone::get(zone.as_str())
        .ok()
        .filter(|tz| tz.iana_name() == Some(zone.as_str()))
        .ok_or(TimeZoneError::UnknownZone)
}

/// Heure murale du domaine en heure civile `jiff`.
pub(crate) fn to_civil(local: DateTime) -> Option<jiff::civil::DateTime> {
    let (date, time) = (local.date(), local.time());
    jiff::civil::DateTime::new(
        i16::try_from(date.year()).ok()?,
        i8::try_from(date.month()).ok()?,
        i8::try_from(date.day()).ok()?,
        i8::try_from(time.hour()).ok()?,
        i8::try_from(time.minute()).ok()?,
        i8::try_from(time.second()).ok()?,
        0,
    )
    .ok()
}

/// Date civile `jiff` en date du domaine.
pub(crate) fn from_civil_date(date: jiff::civil::Date) -> Option<Date> {
    Date::new(
        i32::from(date.year()),
        u8::try_from(date.month()).ok()?,
        u8::try_from(date.day()).ok()?,
    )
    .ok()
}

/// Heure civile `jiff` en heure murale du domaine (à la seconde).
pub(crate) fn from_civil(local: jiff::civil::DateTime) -> Option<DateTime> {
    Some(DateTime::new(
        from_civil_date(local.date())?,
        Time::new(
            u8::try_from(local.hour()).ok()?,
            u8::try_from(local.minute()).ok()?,
            u8::try_from(local.second()).ok()?,
        )
        .ok()?,
    ))
}

fn offset(offset: Offset) -> Result<UtcOffset, TimeZoneError> {
    UtcOffset::from_seconds(offset.seconds()).map_err(|_| TimeZoneError::OutOfRange)
}

/// Résolution d'une heure murale dans un fuseau.
pub(crate) fn resolve(
    zone: &TimeZoneId,
    local: DateTime,
) -> Result<LocalResolution, TimeZoneError> {
    let tz = time_zone(zone)?;
    let civil = to_civil(local).ok_or(TimeZoneError::OutOfRange)?;
    Ok(match tz.to_ambiguous_timestamp(civil).offset() {
        AmbiguousOffset::Unambiguous { offset: unique } => LocalResolution::Unique(offset(unique)?),
        AmbiguousOffset::Gap { before, after } => LocalResolution::Gap {
            before: offset(before)?,
            after: offset(after)?,
        },
        AmbiguousOffset::Fold { before, after } => LocalResolution::Fold {
            earlier: offset(before)?,
            later: offset(after)?,
        },
    })
}

/// Heure murale d'un instant dans un fuseau.
pub(crate) fn to_local(zone: &TimeZoneId, instant: Instant) -> Result<LocalTime, TimeZoneError> {
    let tz = time_zone(zone)?;
    let timestamp =
        Timestamp::from_second(instant.unix_seconds()).map_err(|_| TimeZoneError::OutOfRange)?;
    let offset = offset(tz.to_offset(timestamp))?;
    let local = instant
        .to_utc()
        .add_seconds(i64::from(offset.seconds()))
        .ok_or(TimeZoneError::OutOfRange)?;
    Ok(LocalTime { local, offset })
}
