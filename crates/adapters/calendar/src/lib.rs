//! Adaptateur de l'agenda (ADR-018), seul à dépendre de `calcard-next` et
//! de `jiff` :
//! - [`JiffTimeZones`] : [`TimeZones`], fuseaux IANA par `jiff`, base
//!   embarquée dans le binaire (même résultat sous Windows et Linux) ;
//! - [`CalcardExpander`] : [`RecurrenceExpander`], occurrences calculées
//!   par `calcard-next` (`expand_dates_between`), bornées en période et en
//!   nombre ;
//! - [`ICalendarCodec`] : [`CalendarCodec`], lecture et écriture
//!   iCalendar par `calcard-next`, propriétés inconnues gardées ; un
//!   fichier vCalendar 1.0 (`.vcs`) est d'abord traduit en iCalendar.
//!
//! Les entrées iCalendar sont hostiles (fichier, invitation, serveur) :
//! taille bornée avant l'analyse, nombre d'événements et d'occurrences
//! bornés ; l'adaptateur traduit sans décider, les règles (validation d'un
//! événement, choix d'une heure dans un trou ou en double, bornes) sont
//! celles du domaine.

mod codec;
mod convert;
mod expand;
mod itip;
mod text;
mod todo;
mod vcal;
mod zones;

use norelly_domain::calendar::agenda::CalendarName;
use norelly_domain::calendar::codec::{CalendarCodecError, DecodedCalendar};
use norelly_domain::calendar::expansion::{
    Expansion, ExpansionError, ExpansionRange, OccurrenceLimit,
};
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::remote::ScheduleAgent;
use norelly_domain::calendar::time::{DateTime, Instant, TimeZoneId};
use norelly_domain::calendar::zone::{LocalResolution, LocalTime, TimeZoneError};
use norelly_domain::ports::{CalendarCodec, RecurrenceExpander, TimeZones};
use norelly_domain::tasks::list::TaskListName;
use norelly_domain::tasks::task::Task;

/// Fuseaux IANA par `jiff`, base embarquée.
#[derive(Debug, Default, Clone, Copy)]
pub struct JiffTimeZones;

impl TimeZones for JiffTimeZones {
    fn resolve(
        &self,
        zone: &TimeZoneId,
        local: DateTime,
    ) -> Result<LocalResolution, TimeZoneError> {
        zones::resolve(zone, local)
    }

    fn to_local(&self, zone: &TimeZoneId, instant: Instant) -> Result<LocalTime, TimeZoneError> {
        zones::to_local(zone, instant)
    }
}

/// Occurrences des récurrences par `calcard-next`.
#[derive(Debug, Default, Clone, Copy)]
pub struct CalcardExpander;

impl RecurrenceExpander for CalcardExpander {
    fn expand(
        &self,
        object: &CalendarObject,
        range: ExpansionRange,
        limit: OccurrenceLimit,
        floating_zone: &TimeZoneId,
    ) -> Result<Expansion, ExpansionError> {
        expand::expand(object, range, limit, floating_zone)
    }
}

/// Lecture et écriture iCalendar par `calcard-next`.
#[derive(Debug, Default, Clone, Copy)]
pub struct ICalendarCodec;

impl CalendarCodec for ICalendarCodec {
    fn decode(&self, bytes: &[u8]) -> Result<DecodedCalendar, CalendarCodecError> {
        codec::decode(bytes)
    }

    fn encode(&self, objects: &[CalendarObject]) -> Result<Vec<u8>, CalendarCodecError> {
        codec::encode(objects)
    }

    fn encode_calendar(
        &self,
        name: &CalendarName,
        objects: &[CalendarObject],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        codec::encode_calendar(name, objects, stamp)
    }

    fn encode_itip(
        &self,
        method: Method,
        object: &CalendarObject,
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        codec::encode_itip(method, object, stamp)
    }

    fn encode_resource(
        &self,
        object: &CalendarObject,
        stamp: Instant,
        agent: ScheduleAgent,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        codec::encode_resource(object, stamp, agent)
    }

    fn encode_task(&self, task: &Task, stamp: Instant) -> Result<Vec<u8>, CalendarCodecError> {
        todo::encode_task(task, stamp)
    }

    fn encode_task_list(
        &self,
        name: &TaskListName,
        tasks: &[Task],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        todo::encode_task_list(name, tasks, stamp)
    }
}
