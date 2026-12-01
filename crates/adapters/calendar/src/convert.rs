//! Traduction entre les valeurs du domaine et celles de `calcard-next` :
//! heures (DATE, DATE-TIME, TZID), durées, règles de récurrence.

use std::str::FromStr;

use calcard_next::common::PartialDateTime;
use calcard_next::common::timezone::Tz;
use calcard_next::icalendar::timezone::TzResolver;
use calcard_next::icalendar::{
    ICalendarAction, ICalendarComponent, ICalendarComponentType, ICalendarDay, ICalendarDuration,
    ICalendarEntry, ICalendarFrequency, ICalendarMonth, ICalendarParameter, ICalendarPeriod,
    ICalendarProperty, ICalendarRecurrenceRule, ICalendarRelated, ICalendarTransparency,
    ICalendarValue, ICalendarValueType, ICalendarWeekday, Uri,
};
use norelly_domain::calendar::event::{EventDuration, EventInput, EventTime, Transparency};
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
};
use norelly_domain::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId, Weekday};

use crate::zones::{from_civil, from_civil_date};

// ---------------------------------------------------------------------
// Domaine → iCalendar
// ---------------------------------------------------------------------

fn date_value(date: Date) -> PartialDateTime {
    PartialDateTime {
        year: u16::try_from(date.year()).ok(),
        month: Some(date.month()),
        day: Some(date.day()),
        ..PartialDateTime::default()
    }
}

fn date_time_value(local: DateTime, utc: bool) -> PartialDateTime {
    let time = local.time();
    PartialDateTime {
        hour: Some(time.hour()),
        minute: Some(time.minute()),
        second: Some(time.second()),
        tz_hour: utc.then_some(0),
        tz_minute: utc.then_some(0),
        ..date_value(local.date())
    }
}

/// Propriété `name` portant l'heure `time` (`VALUE=DATE`, `TZID`, `Z`).
pub(crate) fn time_entry(name: ICalendarProperty, time: &EventTime) -> ICalendarEntry {
    let (value, param) = match time {
        EventTime::Date(date) => (
            date_value(*date),
            Some(ICalendarParameter::value(ICalendarValueType::Date)),
        ),
        EventTime::Floating(local) => (date_time_value(*local, false), None),
        EventTime::Utc(local) => (date_time_value(*local, true), None),
        EventTime::Zoned { local, zone } => (
            date_time_value(*local, false),
            Some(ICalendarParameter::tzid(zone.as_str().to_owned())),
        ),
    };
    let entry =
        ICalendarEntry::new(name).with_value(ICalendarValue::PartialDateTime(Box::new(value)));
    match param {
        Some(param) => entry.with_param(param),
        None => entry,
    }
}

/// Durée iCalendar d'une durée du domaine (jours, puis heures, minutes et
/// secondes).
pub(crate) fn duration_value(duration: EventDuration) -> ICalendarDuration {
    let seconds = duration.seconds();
    ICalendarDuration {
        neg: false,
        weeks: 0,
        days: duration.days(),
        hours: seconds / 3600,
        minutes: seconds % 3600 / 60,
        seconds: seconds % 60,
    }
}

/// Texte d'un rappel affiché sans titre (`DESCRIPTION` est exigée).
const REMINDER_FALLBACK_TEXT: &str = "Reminder";

/// VALARM `ACTION:DISPLAY` du rappel `reminder` d'un événement titré
/// `title` (texte du rappel, exigé par RFC 5545 § 3.6.6).
pub(crate) fn alarm_component(reminder: &Reminder, title: &str) -> ICalendarComponent {
    let trigger = match reminder.trigger() {
        ReminderTrigger::Relative {
            anchor,
            offset_seconds,
        } => {
            let total = offset_seconds.unsigned_abs();
            let part = |n: u64| u32::try_from(n).unwrap_or(0);
            let entry = ICalendarEntry::new(ICalendarProperty::Trigger).with_value(
                ICalendarValue::Duration(ICalendarDuration {
                    neg: offset_seconds < 0,
                    weeks: 0,
                    days: part(total / 86_400),
                    hours: part(total % 86_400 / 3600),
                    minutes: part(total % 3600 / 60),
                    seconds: part(total % 60),
                }),
            );
            match anchor {
                ReminderAnchor::Start => entry,
                ReminderAnchor::End => {
                    entry.with_param(ICalendarParameter::related(ICalendarRelated::End))
                }
            }
        }
        ReminderTrigger::Absolute(at) => ICalendarEntry::new(ICalendarProperty::Trigger)
            .with_param(ICalendarParameter::value(ICalendarValueType::DateTime))
            .with_value(ICalendarValue::PartialDateTime(Box::new(date_time_value(
                at.to_utc(),
                true,
            )))),
    };
    let text = if title.is_empty() {
        REMINDER_FALLBACK_TEXT
    } else {
        title
    };
    let mut component = ICalendarComponent::new(ICalendarComponentType::VAlarm);
    component.entries = vec![
        ICalendarEntry::new(ICalendarProperty::Action).with_value(ICalendarAction::Display),
        trigger,
        ICalendarEntry::new(ICalendarProperty::Description).with_value(text.to_owned()),
    ];
    component
}

const fn frequency_value(frequency: Frequency) -> ICalendarFrequency {
    match frequency {
        Frequency::Secondly => ICalendarFrequency::Secondly,
        Frequency::Minutely => ICalendarFrequency::Minutely,
        Frequency::Hourly => ICalendarFrequency::Hourly,
        Frequency::Daily => ICalendarFrequency::Daily,
        Frequency::Weekly => ICalendarFrequency::Weekly,
        Frequency::Monthly => ICalendarFrequency::Monthly,
        Frequency::Yearly => ICalendarFrequency::Yearly,
    }
}

const fn weekday_value(weekday: Weekday) -> ICalendarWeekday {
    match weekday {
        Weekday::Monday => ICalendarWeekday::Monday,
        Weekday::Tuesday => ICalendarWeekday::Tuesday,
        Weekday::Wednesday => ICalendarWeekday::Wednesday,
        Weekday::Thursday => ICalendarWeekday::Thursday,
        Weekday::Friday => ICalendarWeekday::Friday,
        Weekday::Saturday => ICalendarWeekday::Saturday,
        Weekday::Sunday => ICalendarWeekday::Sunday,
    }
}

/// Règle iCalendar d'une règle validée ; les valeurs par défaut
/// (intervalle 1, semaine du lundi) ne sont pas écrites.
pub(crate) fn rule_value(rule: &RecurrenceRule) -> ICalendarRecurrenceRule {
    let parts = rule.parts();
    let (count, until) = match &parts.end {
        RecurrenceEnd::Forever => (None, None),
        RecurrenceEnd::Count(count) => (Some(*count), None),
        RecurrenceEnd::Until(until) => (None, Some(until_value(until))),
    };
    ICalendarRecurrenceRule {
        freq: frequency_value(parts.frequency),
        until,
        count,
        interval: (parts.interval != 1)
            .then(|| u16::try_from(parts.interval).ok())
            .flatten(),
        bysecond: parts.by_second.clone(),
        byminute: parts.by_minute.clone(),
        byhour: parts.by_hour.clone(),
        byday: parts
            .by_day
            .iter()
            .map(|day| ICalendarDay {
                ordwk: day.ordinal.map(i16::from),
                weekday: weekday_value(day.weekday),
            })
            .collect(),
        bymonthday: parts.by_month_day.clone(),
        byyearday: parts.by_year_day.clone(),
        byweekno: parts.by_week_no.clone(),
        bymonth: parts
            .by_month
            .iter()
            .map(|month| ICalendarMonth::new(*month, false))
            .collect(),
        bysetpos: parts.by_set_pos.iter().map(|pos| i32::from(*pos)).collect(),
        wkst: (parts.week_start != Weekday::Monday).then(|| weekday_value(parts.week_start)),
        rscale: None,
        skip: None,
    }
}

fn until_value(until: &EventTime) -> PartialDateTime {
    match until {
        EventTime::Date(date) => date_value(*date),
        EventTime::Floating(local) | EventTime::Zoned { local, .. } => {
            date_time_value(*local, false)
        }
        EventTime::Utc(local) => date_time_value(*local, true),
    }
}

/// Propriété du lien vers le mail d'origine, propre à Norelly : elle
/// garde le lien d'un aller-retour par iCalendar ; un partage le retire
/// d'abord ([`norelly_domain::calendar::mail_link::without_mail_links`]).
pub(crate) const MAIL_LINK_PROPERTY: &str = "X-NORELLY-MAIL";

/// Valeur de [`MAIL_LINK_PROPERTY`] : `<compte>/<Message-ID>` (le compte
/// est un nombre, la première barre sépare donc toujours les deux).
pub(crate) fn mail_link_value(link: &MailLink) -> String {
    format!("{}/{}", link.account().get(), link.message_id())
}

/// Propriétés d'un VEVENT pour l'événement `input` (sans ses propriétés
/// inconnues) ; textes compris si `with_text`.
pub(crate) fn event_entries(input: &EventInput, with_text: bool) -> Vec<ICalendarEntry> {
    let mut entries = vec![
        ICalendarEntry::new(ICalendarProperty::Uid).with_value(input.uid.clone()),
        time_entry(ICalendarProperty::Dtstart, &input.start),
    ];
    if input.sequence > 0 {
        entries.push(
            ICalendarEntry::new(ICalendarProperty::Sequence)
                .with_value(ICalendarValue::Integer(i64::from(input.sequence))),
        );
    }
    match &input.end {
        Some(norelly_domain::calendar::event::EventEnd::At(end)) => {
            entries.push(time_entry(ICalendarProperty::Dtend, end));
        }
        Some(norelly_domain::calendar::event::EventEnd::Duration(duration)) => entries.push(
            ICalendarEntry::new(ICalendarProperty::Duration)
                .with_value(ICalendarValue::Duration(duration_value(*duration))),
        ),
        None => {}
    }
    if let Some(original) = &input.recurrence_id {
        entries.push(time_entry(ICalendarProperty::RecurrenceId, original));
    }
    if let Some(rule) = &input.rule {
        entries.push(
            ICalendarEntry::new(ICalendarProperty::Rrule)
                .with_value(ICalendarValue::RecurrenceRule(Box::new(rule_value(rule)))),
        );
    }
    for time in &input.rdates {
        entries.push(time_entry(ICalendarProperty::Rdate, time));
    }
    for time in &input.exdates {
        entries.push(time_entry(ICalendarProperty::Exdate, time));
    }
    if with_text {
        for (name, text) in [
            (ICalendarProperty::Summary, &input.title),
            (ICalendarProperty::Location, &input.location),
            (ICalendarProperty::Description, &input.description),
        ] {
            if !text.is_empty() {
                entries.push(ICalendarEntry::new(name).with_value(text.clone()));
            }
        }
        if !input.conference.is_empty() {
            entries.push(
                ICalendarEntry::new(ICalendarProperty::Conference)
                    .with_param(ICalendarParameter::value(ICalendarValueType::Uri))
                    .with_value(Uri::Location(input.conference.clone())),
            );
        }
        if !input.url.is_empty() {
            entries.push(
                ICalendarEntry::new(ICalendarProperty::Url)
                    .with_value(Uri::Location(input.url.clone())),
            );
        }
        if let Some(link) = &input.mail_link {
            entries.push(
                ICalendarEntry::new(ICalendarProperty::Other(MAIL_LINK_PROPERTY.to_owned()))
                    .with_value(mail_link_value(link)),
            );
        }
        // Occupé est la valeur par défaut (RFC 5545 § 3.8.2.7).
        if input.transparency == Transparency::Free {
            entries.push(
                ICalendarEntry::new(ICalendarProperty::Transp)
                    .with_value(ICalendarTransparency::Transparent),
            );
        }
    }
    entries
}

// ---------------------------------------------------------------------
// iCalendar → domaine
// ---------------------------------------------------------------------

/// Heure lue d'une valeur DATE ou DATE-TIME (ou du début d'une PERIOD),
/// avec le `TZID` de sa propriété : un fuseau propriétaire (Outlook) est
/// ramené à son fuseau IANA, un décalage fixe à l'heure UTC, un `TZID`
/// inconnu à l'heure flottante.
pub(crate) fn read_time(
    value: &ICalendarValue,
    tz_id: Option<&str>,
    resolver: &TzResolver<&str>,
) -> Option<EventTime> {
    let partial = match value {
        ICalendarValue::PartialDateTime(partial) => partial.as_ref(),
        ICalendarValue::Period(
            ICalendarPeriod::Range { start, .. } | ICalendarPeriod::Duration { start, .. },
        ) => start,
        _ => return None,
    };
    let parsed = partial.to_date_time()?;
    if partial.hour.is_none() {
        return Some(EventTime::Date(from_civil_date(parsed.date_time.date())?));
    }
    let local = from_civil(parsed.date_time)?;
    if let Some(offset) = parsed.offset {
        return shifted_utc(local, offset.seconds());
    }
    match tz_id.and_then(|name| resolver.resolve(name)) {
        Some(Tz::Tz(zone)) => Some(EventTime::Zoned {
            local,
            zone: TimeZoneId::new(zone.name()).ok()?,
        }),
        Some(Tz::Fixed(offset)) => shifted_utc(local, offset.seconds()),
        Some(Tz::Floating) | None => Some(EventTime::Floating(local)),
    }
}

/// Heure UTC d'une heure murale à décalage fixe.
fn shifted_utc(local: DateTime, offset_seconds: i32) -> Option<EventTime> {
    Some(EventTime::Utc(
        local.add_seconds(-i64::from(offset_seconds))?,
    ))
}

/// Durée lue (positive seulement).
pub(crate) fn read_duration(duration: &ICalendarDuration) -> Option<EventDuration> {
    if duration.neg {
        return None;
    }
    let days = duration.weeks.checked_mul(7)?.checked_add(duration.days)?;
    let seconds = u64::from(duration.hours) * 3600
        + u64::from(duration.minutes) * 60
        + u64::from(duration.seconds);
    EventDuration::new(days, u32::try_from(seconds).ok()?).ok()
}

const fn read_weekday(weekday: ICalendarWeekday) -> Weekday {
    match weekday {
        ICalendarWeekday::Monday => Weekday::Monday,
        ICalendarWeekday::Tuesday => Weekday::Tuesday,
        ICalendarWeekday::Wednesday => Weekday::Wednesday,
        ICalendarWeekday::Thursday => Weekday::Thursday,
        ICalendarWeekday::Friday => Weekday::Friday,
        ICalendarWeekday::Saturday => Weekday::Saturday,
        ICalendarWeekday::Sunday => Weekday::Sunday,
    }
}

const fn read_frequency(frequency: ICalendarFrequency) -> Frequency {
    match frequency {
        ICalendarFrequency::Secondly => Frequency::Secondly,
        ICalendarFrequency::Minutely => Frequency::Minutely,
        ICalendarFrequency::Hourly => Frequency::Hourly,
        ICalendarFrequency::Daily => Frequency::Daily,
        ICalendarFrequency::Weekly => Frequency::Weekly,
        ICalendarFrequency::Monthly => Frequency::Monthly,
        ICalendarFrequency::Yearly => Frequency::Yearly,
    }
}

/// Règle lue, non validée : `None` pour une règle hors du calendrier
/// grégorien (`RSCALE`, `SKIP`, mois intercalaires) ou avec `COUNT` et
/// `UNTIL` à la fois.
pub(crate) fn read_rule(rule: &ICalendarRecurrenceRule) -> Option<RecurrenceRuleInput> {
    if rule
        .rscale
        .as_ref()
        .is_some_and(|scale| *scale != calcard_next::common::CalendarScale::Gregorian)
        || rule.skip.is_some()
        || rule.bymonth.iter().any(ICalendarMonth::is_leap)
    {
        return None;
    }
    let end = match (&rule.count, &rule.until) {
        (Some(_), Some(_)) => return None,
        (Some(count), None) => RecurrenceEnd::Count(*count),
        (None, Some(until)) => RecurrenceEnd::Until(read_until(until)?),
        (None, None) => RecurrenceEnd::Forever,
    };
    let mut input = RecurrenceRuleInput::new(read_frequency(rule.freq));
    input.interval = rule.interval.map_or(1, u32::from);
    input.end = end;
    input.by_second.clone_from(&rule.bysecond);
    input.by_minute.clone_from(&rule.byminute);
    input.by_hour.clone_from(&rule.byhour);
    input.by_day = rule
        .byday
        .iter()
        .map(|day| {
            Some(WeekdayNum {
                ordinal: day.ordwk.map(i8::try_from).transpose().ok()?,
                weekday: read_weekday(day.weekday),
            })
        })
        .collect::<Option<_>>()?;
    input.by_month_day.clone_from(&rule.bymonthday);
    input.by_year_day.clone_from(&rule.byyearday);
    input.by_week_no.clone_from(&rule.byweekno);
    input.by_month = rule.bymonth.iter().map(ICalendarMonth::month).collect();
    input.by_set_pos = rule
        .bysetpos
        .iter()
        .map(|pos| i16::try_from(*pos).ok())
        .collect::<Option<_>>()?;
    input.week_start = rule.wkst.map_or(Weekday::Monday, read_weekday);
    Some(input)
}

fn read_until(until: &PartialDateTime) -> Option<EventTime> {
    let parsed = until.to_date_time()?;
    if until.hour.is_none() {
        return Some(EventTime::Date(from_civil_date(parsed.date_time.date())?));
    }
    let local = from_civil(parsed.date_time)?;
    match parsed.offset {
        Some(offset) => shifted_utc(local, offset.seconds()),
        None => Some(EventTime::Floating(local)),
    }
}

/// `UNTIL` ramené à la forme qu'exige le début de la série (RFC 5545
/// § 3.3.10) quand l'expéditeur ne l'a pas respectée : une date seule
/// devient la dernière seconde de ce jour, une heure flottante est lue
/// dans le fuseau du début, une heure UTC donne sa date ou son heure
/// murale.
pub(crate) fn normalize_until(until: EventTime, start: &EventTime) -> EventTime {
    let last_second =
        |date: Date| DateTime::new(date, Time::new(23, 59, 59).unwrap_or(Time::MIDNIGHT));
    match (start, until) {
        (EventTime::Date(_), EventTime::Utc(local) | EventTime::Floating(local)) => {
            EventTime::Date(local.date())
        }
        (EventTime::Floating(_), EventTime::Date(date)) => EventTime::Floating(last_second(date)),
        (EventTime::Floating(_), EventTime::Utc(local)) => EventTime::Floating(local),
        (EventTime::Utc(_), EventTime::Date(date)) => EventTime::Utc(last_second(date)),
        (EventTime::Utc(_), EventTime::Floating(local)) => EventTime::Utc(local),
        (EventTime::Zoned { zone, .. }, EventTime::Date(date)) => {
            zoned_to_utc(zone, last_second(date))
        }
        (EventTime::Zoned { zone, .. }, EventTime::Floating(local)) => zoned_to_utc(zone, local),
        (_, until) => until,
    }
}

/// Heure UTC d'une heure murale du fuseau `zone` (RFC 5545 § 3.3.5).
fn zoned_to_utc(zone: &TimeZoneId, local: DateTime) -> EventTime {
    norelly_domain::calendar::zone::zoned_instant(&crate::JiffTimeZones, zone, local)
        .map_or(EventTime::Utc(local), |instant: Instant| {
            EventTime::Utc(instant.to_utc())
        })
}

/// Le fuseau `zone` est-il connu de `calcard-next` sous ce nom exact ?
pub(crate) fn calcard_zone(zone: &TimeZoneId) -> Option<Tz> {
    match Tz::from_str(zone.as_str()) {
        Ok(Tz::Tz(iana)) if iana.name() == zone.as_str() => Some(Tz::Tz(iana)),
        _ => None,
    }
}
