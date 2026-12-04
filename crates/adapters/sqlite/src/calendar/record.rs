//! Événement d'agenda tel que stocké en JSON (colonne
//! `calendar_events.data`), relu puis revalidé par le domaine
//! ([`Event::from_stored`]). Le `UID` est celui de l'objet ; les
//! propriétés inconnues sont dans leur propre colonne.
//!
//! Les dates sont stockées en nombres : une date en jours depuis le
//! 1er janvier 1970, une heure murale en secondes depuis cette date à
//! minuit (comme si elle était en UTC).

use std::fmt;

use norelly_domain::account::AccountId;
use norelly_domain::address::{EmailAddress, MAX_ADDRESS_LEN};
use norelly_domain::calendar::event::{
    Event, EventDuration, EventEnd, EventError, EventInput, EventTime, MAX_EVENT_DESCRIPTION_CHARS,
    MAX_EVENT_EXCEPTIONS, MAX_EVENT_LINK_CHARS, MAX_EVENT_LOCATION_CHARS, MAX_EVENT_TITLE_CHARS,
    OpaqueProperties, Transparency,
};
use norelly_domain::calendar::itip::{
    Attendee, AttendeeRole, EventStatus, MAX_ATTENDEES, MAX_PARTICIPANT_NAME_CHARS,
    MAX_PARTICIPANT_PARAMS_BYTES, Organizer, PartStat, ParticipantParams, ReceivedInvitation,
};
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::calendar::proposal::SentCounter;
use norelly_domain::calendar::recurrence::{
    Frequency, MAX_RULE_PART_VALUES, RecurrenceEnd, RecurrenceRule, RecurrenceRuleError,
    RecurrenceRuleInput, WeekdayNum,
};
use norelly_domain::calendar::reminder::{
    MAX_REMINDERS_PER_EVENT, Reminder, ReminderAnchor, ReminderTrigger,
};
use norelly_domain::calendar::time::{
    Date, DateTime, Instant, MAX_TIME_ZONE_ID_LEN, TimeZoneId, Weekday,
};
use norelly_domain::compose::draft::MAX_MESSAGE_ID_LEN;
use norelly_domain::ports::StoreError;
use serde::{Deserialize, Serialize};

/// Octets au plus d'une chaîne JSON de `chars` caractères : guillemets
/// et 6 octets par caractère (échappement `\u00XX`, le pire cas de
/// `serde_json` ; un caractère UTF-8 en prend au plus 4).
const fn json_text(chars: usize) -> usize {
    2 + 6 * chars
}

/// Octets au plus d'une date (`{"z":[secondes,"fuseau"]}`, nombres
/// compris).
const TIME_BYTES: usize = 64 + json_text(MAX_TIME_ZONE_ID_LEN);

/// Octets au plus du JSON d'un organisateur ou d'un participant : adresse,
/// nom, paramètres inconnus, plus 64 octets de clés et de nombres.
const PARTICIPANT_BYTES: usize = 64
    + json_text(MAX_ADDRESS_LEN)
    + json_text(MAX_PARTICIPANT_NAME_CHARS)
    + json_text(MAX_PARTICIPANT_PARAMS_BYTES);

/// Octets au plus du JSON d'un événement que le domaine accepte, champ
/// par champ : textes, lien vers un mail, début, fin, `UNTIL`,
/// `RECURRENCE-ID` et dates d'exception, parties de la règle (16 octets
/// par valeur), rappels, organisateur, participants et adresse
/// d'invitation (avec l'horaire proposé), plus 1 Kio de clés et de
/// nombres.
pub(super) const WORST_EVENT_BYTES: usize = 1024
    + json_text(MAX_EVENT_TITLE_CHARS)
    + json_text(MAX_EVENT_LOCATION_CHARS)
    + json_text(MAX_EVENT_DESCRIPTION_CHARS)
    + 2 * json_text(MAX_EVENT_LINK_CHARS)
    + 24
    + json_text(MAX_MESSAGE_ID_LEN)
    + (6 + 2 * MAX_EVENT_EXCEPTIONS) * TIME_BYTES
    + 9 * MAX_RULE_PART_VALUES * 16
    + MAX_REMINDERS_PER_EVENT * 48
    + (1 + MAX_ATTENDEES) * PARTICIPANT_BYTES
    + json_text(MAX_ADDRESS_LEN);

/// Taille maximale relue de la colonne `data` (environ 3 Mo) : le double
/// de [`WORST_EVENT_BYTES`], marge pour les champs à venir. Au-delà, la
/// ligne est écartée sans être lue : les requêtes ne renvoient pas la
/// colonne (voir `max_event_data_bytes`) ; `decode` la refuse aussi.
pub(super) const MAX_EVENT_DATA_BYTES: usize = 2 * WORST_EVENT_BYTES;

/// Défaut d'un événement en base, sans rien de son contenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Defect {
    TooLarge,
    Json,
    Time,
    MailLink,
    Participant,
    Rule(RecurrenceRuleError),
    Event(EventError),
}

impl fmt::Display for Defect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("JSON trop gros"),
            Self::Json => f.write_str("JSON illisible"),
            Self::Time => f.write_str("date, fuseau ou jour hors bornes"),
            Self::MailLink => f.write_str("lien vers un mail invalide"),
            Self::Participant => f.write_str("organisateur ou participant invalide"),
            // Refus du domaine : une nature, jamais une valeur.
            Self::Rule(e) => write!(f, "règle refusée : {e}"),
            Self::Event(e) => write!(f, "événement refusé : {e}"),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum TimeRecord {
    #[serde(rename = "d")]
    Date(i64),
    #[serde(rename = "f")]
    Floating(i64),
    #[serde(rename = "u")]
    Utc(i64),
    #[serde(rename = "z")]
    Zoned(i64, String),
}

impl TimeRecord {
    pub(crate) fn of(time: &EventTime) -> Self {
        match time {
            EventTime::Date(date) => Self::Date(date.days_since_epoch()),
            EventTime::Floating(local) => Self::Floating(local.seconds_since_epoch()),
            EventTime::Utc(utc) => Self::Utc(utc.seconds_since_epoch()),
            EventTime::Zoned { local, zone } => {
                Self::Zoned(local.seconds_since_epoch(), zone.as_str().to_owned())
            }
        }
    }

    pub(crate) fn into_time(self) -> Result<EventTime, Defect> {
        let wall = |seconds| DateTime::from_seconds_since_epoch(seconds).ok_or(Defect::Time);
        Ok(match self {
            Self::Date(days) => {
                EventTime::Date(Date::from_days_since_epoch(days).ok_or(Defect::Time)?)
            }
            Self::Floating(seconds) => EventTime::Floating(wall(seconds)?),
            Self::Utc(seconds) => EventTime::Utc(wall(seconds)?),
            Self::Zoned(seconds, zone) => EventTime::Zoned {
                local: wall(seconds)?,
                zone: TimeZoneId::new(&zone).map_err(|_| Defect::Time)?,
            },
        })
    }
}

fn times(times: &[EventTime]) -> Vec<TimeRecord> {
    times.iter().map(TimeRecord::of).collect()
}

fn read_times(records: Vec<TimeRecord>) -> Result<Vec<EventTime>, Defect> {
    records.into_iter().map(TimeRecord::into_time).collect()
}

#[derive(Debug, Serialize, Deserialize)]
enum EndRecord {
    #[serde(rename = "at")]
    At(TimeRecord),
    #[serde(rename = "for")]
    Duration(u32, u32),
}

#[derive(Debug, Serialize, Deserialize)]
enum RuleEndRecord {
    #[serde(rename = "forever")]
    Forever,
    #[serde(rename = "count")]
    Count(u32),
    #[serde(rename = "until")]
    Until(TimeRecord),
}

#[derive(Debug, Serialize, Deserialize)]
enum FrequencyRecord {
    #[serde(rename = "SECONDLY")]
    Secondly,
    #[serde(rename = "MINUTELY")]
    Minutely,
    #[serde(rename = "HOURLY")]
    Hourly,
    #[serde(rename = "DAILY")]
    Daily,
    #[serde(rename = "WEEKLY")]
    Weekly,
    #[serde(rename = "MONTHLY")]
    Monthly,
    #[serde(rename = "YEARLY")]
    Yearly,
}

impl FrequencyRecord {
    const fn of(frequency: Frequency) -> Self {
        match frequency {
            Frequency::Secondly => Self::Secondly,
            Frequency::Minutely => Self::Minutely,
            Frequency::Hourly => Self::Hourly,
            Frequency::Daily => Self::Daily,
            Frequency::Weekly => Self::Weekly,
            Frequency::Monthly => Self::Monthly,
            Frequency::Yearly => Self::Yearly,
        }
    }

    const fn frequency(&self) -> Frequency {
        match self {
            Self::Secondly => Frequency::Secondly,
            Self::Minutely => Frequency::Minutely,
            Self::Hourly => Frequency::Hourly,
            Self::Daily => Frequency::Daily,
            Self::Weekly => Frequency::Weekly,
            Self::Monthly => Frequency::Monthly,
            Self::Yearly => Frequency::Yearly,
        }
    }
}

fn weekday(index: u8) -> Result<Weekday, Defect> {
    Weekday::ALL
        .get(usize::from(index))
        .copied()
        .ok_or(Defect::Time)
}

/// Règle : les parties vides ne sont pas écrites.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RuleRecord {
    freq: FrequencyRecord,
    interval: u32,
    end: RuleEndRecord,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    by_second: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    by_minute: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    by_hour: Vec<u8>,
    /// Rang éventuel et jour (0 : lundi … 6 : dimanche).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    by_day: Vec<(Option<i8>, u8)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    by_month_day: Vec<i8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    by_year_day: Vec<i16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    by_week_no: Vec<i8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    by_month: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    by_set_pos: Vec<i16>,
    week_start: u8,
}

impl RuleRecord {
    pub(crate) fn of(rule: &RecurrenceRule) -> Self {
        let parts = rule.parts();
        Self {
            freq: FrequencyRecord::of(parts.frequency),
            interval: parts.interval,
            end: match &parts.end {
                RecurrenceEnd::Forever => RuleEndRecord::Forever,
                RecurrenceEnd::Count(count) => RuleEndRecord::Count(*count),
                RecurrenceEnd::Until(until) => RuleEndRecord::Until(TimeRecord::of(until)),
            },
            by_second: parts.by_second.clone(),
            by_minute: parts.by_minute.clone(),
            by_hour: parts.by_hour.clone(),
            by_day: parts
                .by_day
                .iter()
                .map(|day| (day.ordinal, day.weekday.index()))
                .collect(),
            by_month_day: parts.by_month_day.clone(),
            by_year_day: parts.by_year_day.clone(),
            by_week_no: parts.by_week_no.clone(),
            by_month: parts.by_month.clone(),
            by_set_pos: parts.by_set_pos.clone(),
            week_start: parts.week_start.index(),
        }
    }

    pub(crate) fn into_rule(self) -> Result<RecurrenceRule, Defect> {
        let mut input = RecurrenceRuleInput::new(self.freq.frequency());
        input.interval = self.interval;
        input.end = match self.end {
            RuleEndRecord::Forever => RecurrenceEnd::Forever,
            RuleEndRecord::Count(count) => RecurrenceEnd::Count(count),
            RuleEndRecord::Until(until) => RecurrenceEnd::Until(until.into_time()?),
        };
        input.by_second = self.by_second;
        input.by_minute = self.by_minute;
        input.by_hour = self.by_hour;
        input.by_day = self
            .by_day
            .into_iter()
            .map(|(ordinal, day)| {
                Ok(WeekdayNum {
                    ordinal,
                    weekday: weekday(day)?,
                })
            })
            .collect::<Result<_, Defect>>()?;
        input.by_month_day = self.by_month_day;
        input.by_year_day = self.by_year_day;
        input.by_week_no = self.by_week_no;
        input.by_month = self.by_month;
        input.by_set_pos = self.by_set_pos;
        input.week_start = weekday(self.week_start)?;
        RecurrenceRule::new(input).map_err(Defect::Rule)
    }
}

/// Événement sans son `UID` ni ses propriétés inconnues ; les champs
/// vides ne sont pas écrits.
#[derive(Debug, Serialize, Deserialize)]
struct EventRecord {
    #[serde(default, skip_serializing_if = "is_zero")]
    sequence: u32,
    /// Horodatage de la version (`DTSTAMP`), en secondes Unix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stamp: Option<i64>,
    start: TimeRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end: Option<EndRecord>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    location: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
    /// Commentaire (`COMMENT`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    comment: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    conference: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    url: String,
    /// Libre (`TRANSP:TRANSPARENT`) ; absent : occupé.
    #[serde(default, skip_serializing_if = "is_false")]
    free: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule: Option<RuleRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rdates: Vec<TimeRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    exdates: Vec<TimeRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recurrence_id: Option<TimeRecord>,
    /// Mail d'origine : compte et `Message-ID`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mail: Option<(i64, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reminders: Vec<ReminderRecord>,
    /// Statut (`STATUS`) : `TENTATIVE`, `CONFIRMED` ou `CANCELLED`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    organizer: Option<ParticipantRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attendees: Vec<ParticipantRecord>,
    /// Invitation reçue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    invitation: Option<InvitationRecord>,
}

/// Marque d'invitation reçue : adresse de l'utilisateur parmi les
/// participants, absente s'il n'y figure pas.
#[derive(Debug, Serialize, Deserialize)]
struct InvitationRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    invited_as: Option<String>,
    /// Dernier autre horaire proposé à l'organisateur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    counter: Option<CounterRecord>,
}

/// Autre horaire proposé : début, fin, refusé par l'organisateur.
#[derive(Debug, Serialize, Deserialize)]
struct CounterRecord {
    start: TimeRecord,
    end: TimeRecord,
    #[serde(default, skip_serializing_if = "is_false")]
    declined: bool,
}

impl CounterRecord {
    fn of(counter: &SentCounter) -> Self {
        Self {
            start: TimeRecord::of(&counter.start),
            end: TimeRecord::of(&counter.end),
            declined: counter.declined,
        }
    }

    fn into_counter(self) -> Result<SentCounter, Defect> {
        Ok(SentCounter {
            start: self.start.into_time()?,
            end: self.end.into_time()?,
            declined: self.declined,
        })
    }
}

/// Organisateur ou participant : adresse, nom, rôle et réponse (codes
/// iCalendar), attente de réponse, paramètres inconnus ; les champs vides
/// ne sont pas écrits (rôle et réponse absents : valeurs par défaut).
#[derive(Debug, Serialize, Deserialize)]
struct ParticipantRecord {
    address: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    partstat: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    rsvp: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    params: String,
}

impl ParticipantRecord {
    fn of_organizer(organizer: &Organizer) -> Self {
        Self {
            address: organizer.address.to_string(),
            name: organizer.name.clone(),
            role: None,
            partstat: None,
            rsvp: false,
            params: organizer.params.as_str().to_owned(),
        }
    }

    fn of_attendee(attendee: &Attendee) -> Self {
        Self {
            address: attendee.address.to_string(),
            name: attendee.name.clone(),
            role: (attendee.role != AttendeeRole::default())
                .then(|| attendee.role.as_str().to_owned()),
            partstat: (attendee.partstat != PartStat::default())
                .then(|| attendee.partstat.as_str().to_owned()),
            rsvp: attendee.rsvp,
            params: attendee.params.as_str().to_owned(),
        }
    }

    fn parts(self) -> Result<(EmailAddress, String, ParticipantParams), Defect> {
        Ok((
            EmailAddress::parse(&self.address).map_err(|_| Defect::Participant)?,
            self.name,
            ParticipantParams::new(self.params).map_err(Defect::Event)?,
        ))
    }

    fn into_organizer(self) -> Result<Organizer, Defect> {
        let (address, name, params) = self.parts()?;
        Ok(Organizer {
            address,
            name,
            params,
        })
    }

    fn into_attendee(self) -> Result<Attendee, Defect> {
        let role = self
            .role
            .as_deref()
            .map(AttendeeRole::parse)
            .unwrap_or_default();
        let partstat = self
            .partstat
            .as_deref()
            .map(PartStat::parse)
            .unwrap_or_default();
        let rsvp = self.rsvp;
        let (address, name, params) = self.parts()?;
        Ok(Attendee {
            address,
            name,
            role,
            partstat,
            rsvp,
            params,
        })
    }
}

/// Déclencheur d'un rappel affiché : décalage en secondes du début ou de
/// la fin, ou instant fixé (secondes Unix).
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum ReminderRecord {
    #[serde(rename = "start")]
    Start(i64),
    #[serde(rename = "end")]
    End(i64),
    #[serde(rename = "at")]
    At(i64),
}

impl ReminderRecord {
    pub(crate) const fn of(reminder: &Reminder) -> Self {
        match reminder.trigger() {
            ReminderTrigger::Relative {
                anchor: ReminderAnchor::Start,
                offset_seconds,
            } => Self::Start(offset_seconds),
            ReminderTrigger::Relative {
                anchor: ReminderAnchor::End,
                offset_seconds,
            } => Self::End(offset_seconds),
            ReminderTrigger::Absolute(at) => Self::At(at.unix_seconds()),
        }
    }

    pub(crate) fn into_reminder(self) -> Result<Reminder, Defect> {
        let trigger = match self {
            Self::Start(offset_seconds) => ReminderTrigger::Relative {
                anchor: ReminderAnchor::Start,
                offset_seconds,
            },
            Self::End(offset_seconds) => ReminderTrigger::Relative {
                anchor: ReminderAnchor::End,
                offset_seconds,
            },
            Self::At(seconds) => ReminderTrigger::Absolute(
                Instant::from_unix_seconds(seconds).map_err(|_| Defect::Time)?,
            ),
        };
        Reminder::new(trigger).map_err(|_| Defect::Time)
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)] // signature imposée par serde
const fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)] // signature imposée par serde
const fn is_false(value: &bool) -> bool {
    !*value
}

/// JSON de l'événement `event` (colonne `data`).
pub(super) fn encode(event: &Event) -> Result<String, StoreError> {
    let input = event.input();
    let record = EventRecord {
        sequence: input.sequence,
        stamp: input.stamp.map(Instant::unix_seconds),
        start: TimeRecord::of(&input.start),
        end: input.end.as_ref().map(|end| match end {
            EventEnd::At(at) => EndRecord::At(TimeRecord::of(at)),
            EventEnd::Duration(duration) => {
                EndRecord::Duration(duration.days(), duration.seconds())
            }
        }),
        title: input.title.clone(),
        location: input.location.clone(),
        description: input.description.clone(),
        comment: input.comment.clone(),
        conference: input.conference.clone(),
        url: input.url.clone(),
        free: input.transparency == Transparency::Free,
        rule: input.rule.as_ref().map(RuleRecord::of),
        rdates: times(&input.rdates),
        exdates: times(&input.exdates),
        recurrence_id: input.recurrence_id.as_ref().map(TimeRecord::of),
        mail: input
            .mail_link
            .as_ref()
            .map(|link| (link.account().get(), link.message_id().to_owned())),
        reminders: input.reminders.iter().map(ReminderRecord::of).collect(),
        status: input.status.map(|status| status.as_str().to_owned()),
        organizer: input
            .organizer
            .as_ref()
            .map(ParticipantRecord::of_organizer),
        attendees: input
            .attendees
            .iter()
            .map(ParticipantRecord::of_attendee)
            .collect(),
        invitation: input.invitation.as_ref().map(|i| InvitationRecord {
            invited_as: i.invited_as.as_ref().map(ToString::to_string),
            counter: i.counter.as_ref().map(CounterRecord::of),
        }),
    };
    serde_json::to_string(&record).map_err(|e| StoreError(format!("événement d'agenda : {e}")))
}

/// Événement `uid` relu de `data` (JSON) et `extra` (propriétés
/// inconnues), revalidé par le domaine ; `data` au-delà de
/// [`MAX_EVENT_DATA_BYTES`] est refusé sans être analysé.
pub(super) fn decode(uid: &str, data: &str, extra: String) -> Result<Event, Defect> {
    if data.len() > MAX_EVENT_DATA_BYTES {
        return Err(Defect::TooLarge);
    }
    let record: EventRecord = serde_json::from_str(data).map_err(|_| Defect::Json)?;
    let mut input = EventInput::new(uid, record.start.into_time()?);
    input.sequence = record.sequence;
    input.stamp = record
        .stamp
        .map(|seconds| Instant::from_unix_seconds(seconds).map_err(|_| Defect::Time))
        .transpose()?;
    input.end = match record.end {
        None => None,
        Some(EndRecord::At(at)) => Some(EventEnd::At(at.into_time()?)),
        Some(EndRecord::Duration(days, seconds)) => Some(EventEnd::Duration(
            EventDuration::new(days, seconds).map_err(Defect::Event)?,
        )),
    };
    input.title = record.title;
    input.location = record.location;
    input.description = record.description;
    input.comment = record.comment;
    input.conference = record.conference;
    input.url = record.url;
    input.transparency = if record.free {
        Transparency::Free
    } else {
        Transparency::Busy
    };
    input.rule = record.rule.map(RuleRecord::into_rule).transpose()?;
    input.rdates = read_times(record.rdates)?;
    input.exdates = read_times(record.exdates)?;
    input.recurrence_id = record
        .recurrence_id
        .map(TimeRecord::into_time)
        .transpose()?;
    input.mail_link = record
        .mail
        .map(|(account, message_id)| {
            let account = AccountId::new(account).map_err(|_| Defect::MailLink)?;
            MailLink::new(account, &message_id).map_err(|_| Defect::MailLink)
        })
        .transpose()?;
    input.reminders = record
        .reminders
        .into_iter()
        .map(ReminderRecord::into_reminder)
        .collect::<Result<_, _>>()?;
    input.status = record
        .status
        .map(|code| EventStatus::parse(&code).ok_or(Defect::Participant))
        .transpose()?;
    input.organizer = record
        .organizer
        .map(ParticipantRecord::into_organizer)
        .transpose()?;
    input.attendees = record
        .attendees
        .into_iter()
        .map(ParticipantRecord::into_attendee)
        .collect::<Result<_, _>>()?;
    input.invitation = record
        .invitation
        .map(|own| {
            Ok(ReceivedInvitation {
                invited_as: own
                    .invited_as
                    .map(|raw| EmailAddress::parse(&raw).map_err(|_| Defect::Participant))
                    .transpose()?,
                counter: own.counter.map(CounterRecord::into_counter).transpose()?,
            })
        })
        .transpose()?;
    input.extra = OpaqueProperties::new(extra).map_err(Defect::Event)?;
    Event::from_stored(input).map_err(Defect::Event)
}
