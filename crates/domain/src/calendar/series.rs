//! Modification et suppression d'une occurrence d'une série (ADR-018),
//! comme Gmail et Outlook : « cet événement », « celui-ci et les
//! suivants », « tous les événements » ([`EditScope`]).
//!
//! - cet événement : une occurrence modifiée (`RECURRENCE-ID`) remplace
//!   l'occurrence, ou une date retirée (`EXDATE`) la supprime ;
//! - celui-ci et les suivants : l'ancienne série s'arrête (`UNTIL`) juste
//!   avant l'occurrence, une nouvelle série (nouvel `UID`, tiré par
//!   l'appelant) commence à l'occurrence ; une série comptée (`COUNT`)
//!   garde son nombre total de fois ; depuis la première occurrence, c'est
//!   « tous les événements » ;
//! - tous les événements : l'événement principal est modifié, décalé du
//!   même nombre de jours que l'occurrence ; les exceptions sont gardées
//!   si le début de la série ne change pas (leurs clés désignent encore
//!   des occurrences), retirées sinon.
//!
//! L'occurrence désignée par l'interface est revalidée par le port
//! [`RecurrenceExpander`] : une occurrence modifiée de l'objet, ou une
//! occurrence que la série engendre. Ces calculs tiennent dans le budget
//! d'un passage ([`super::cost`]) : au-delà, la série est en lecture seule.

use super::cost::{ExpansionBudget, expansion_cost};
use super::edit::{DraftTimes, EventDraft, EventEditError, apply, draft_times};
use super::event::{Event, EventEnd, EventError, EventTime};
use super::expansion::{ExpansionRange, OccurrenceLimit};
use super::object::CalendarObject;
use super::recurrence::{RecurrenceEnd, RecurrenceRule};
use super::time::{Instant, SECONDS_PER_DAY, TimeZoneId};
use crate::ports::{RecurrenceExpander, TimeZones};

/// Portée d'une modification ou d'une suppression dans une série.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditScope {
    /// Cet événement seulement.
    This,
    /// Celui-ci et les suivants.
    Following,
    /// Tous les événements de la série.
    All,
}

/// Occurrence désignée : sa clé (`RECURRENCE-ID`, de la forme du début de
/// la série) et la portée choisie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OccurrenceChoice<'a> {
    pub key: &'a EventTime,
    pub scope: EditScope,
}

/// Résultat d'une modification : l'objet modifié, et la nouvelle série
/// née d'un découpage (« celui-ci et les suivants »).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesChange {
    pub object: CalendarObject,
    pub split: Option<CalendarObject>,
}

/// Fenêtre de comptage des occurrences d'une série comptée, en jours.
const COUNT_WINDOW_DAYS: i64 = 400;
/// Fenêtres de comptage au plus : au-delà, la série n'est pas découpée.
const MAX_COUNT_WINDOWS: usize = 2000;

/// Une occurrence modifiée ne change pas d'agenda seule : `This` vers un
/// autre agenda est refusé (`OccurrenceMove`).
pub fn check_target(scope: EditScope, same_calendar: bool) -> Result<(), EventEditError> {
    if scope == EditScope::This && !same_calendar {
        Err(EventEditError::OccurrenceMove)
    } else {
        Ok(())
    }
}

/// L'occurrence `key` de l'objet telle que la fiche la présente : son
/// occurrence modifiée, ou l'événement principal placé à cette date (même
/// durée), sans répétition.
pub fn occurrence_event(
    object: &CalendarObject,
    key: &EventTime,
    zones: &impl TimeZones,
) -> Result<Event, EventEditError> {
    if let Some(found) = override_at(object, key, zones)? {
        return Ok(found.clone());
    }
    let master = object.master().ok_or(EventEditError::NotAnOccurrence)?;
    let key = master_form(key, master.start(), zones)?;
    let mut input = master.input().clone();
    let delta = wall_seconds(&key) - wall_seconds(&input.start);
    if let Some(EventEnd::At(end)) = &input.end {
        input.end = Some(EventEnd::At(shift_wall(end, delta)?));
    }
    input.start = key.clone();
    input.rule = None;
    input.rdates.clear();
    input.exdates.clear();
    input.recurrence_id = Some(key);
    Ok(Event::new(input, zones)?)
}

/// L'occurrence `key` de l'objet, revalidée ([`occurrence_event`]) :
/// une occurrence modifiée de l'objet, ou une occurrence que sa série
/// engendre (`NotAnOccurrence` sinon).
pub fn shown_occurrence(
    object: &CalendarObject,
    key: &EventTime,
    zones: &impl TimeZones,
    expander: &impl RecurrenceExpander,
) -> Result<Event, EventEditError> {
    if object.master().is_none() {
        return override_at(object, key, zones)?
            .cloned()
            .ok_or(EventEditError::NotAnOccurrence);
    }
    let key = checked_key(object, key, zones, expander)?;
    occurrence_event(object, &key, zones)
}

/// L'objet `current` modifié d'après le brouillon pour l'occurrence et la
/// portée choisies ; `split_uid` est l'`UID` d'une nouvelle série
/// (« celui-ci et les suivants »), `user_zone` le fuseau dans lequel le
/// dialogue présente les heures. Un événement qui ne se répète pas est
/// modifié en entier, quelle que soit la portée.
pub fn edit_occurrence(
    current: &CalendarObject,
    choice: OccurrenceChoice<'_>,
    draft: EventDraft,
    split_uid: &str,
    user_zone: &TimeZoneId,
    zones: &impl TimeZones,
    expander: &impl RecurrenceExpander,
) -> Result<SeriesChange, EventEditError> {
    let master = current.master().ok_or(EventEditError::SeriesReadOnly)?;
    if !master.is_recurring() {
        return Ok(SeriesChange {
            object: edited_series(current, None, draft, zones)?,
            split: None,
        });
    }
    let key = checked_key(current, choice.key, zones, expander)?;
    let object = match choice.scope {
        EditScope::This => edited_occurrence(current, &key, draft, zones)?,
        EditScope::Following if !same_moment(&key, master.start(), zones)? => {
            return split_series(current, &key, draft, split_uid, zones, expander);
        }
        EditScope::Following | EditScope::All => {
            edited_series(current, Some((&key, user_zone)), draft, zones)?
        }
    };
    Ok(SeriesChange {
        object,
        split: None,
    })
}

/// L'objet `current` sans l'occurrence choisie, ou sans elle et les
/// suivantes ; `None` : l'objet entier est supprimé (tous les événements,
/// les suivants depuis la première, un événement qui ne se répète pas).
pub fn delete_occurrence(
    current: &CalendarObject,
    choice: OccurrenceChoice<'_>,
    zones: &impl TimeZones,
    expander: &impl RecurrenceExpander,
) -> Result<Option<CalendarObject>, EventEditError> {
    let master = current.master().ok_or(EventEditError::SeriesReadOnly)?;
    if !master.is_recurring() || choice.scope == EditScope::All {
        return Ok(None);
    }
    let key = checked_key(current, choice.key, zones, expander)?;
    match choice.scope {
        EditScope::This => excluded(current, &key, zones).map(Some),
        _ if same_moment(&key, master.start(), zones)? => Ok(None),
        _ => truncated(current, &key, zones).map(Some),
    }
}

/// La série entière modifiée d'après le brouillon. Avec `shown` (clé de
/// l'occurrence ouverte dans le dialogue, fuseau de l'utilisateur), les
/// heures saisies sont celles de cette occurrence : la série est décalée
/// du même nombre de jours. Exceptions gardées si le début de la série ne
/// change pas et qu'elle se répète encore.
pub(crate) fn edited_series(
    current: &CalendarObject,
    shown: Option<(&EventTime, &TimeZoneId)>,
    mut draft: EventDraft,
    zones: &impl TimeZones,
) -> Result<CalendarObject, EventEditError> {
    let master = current.master().ok_or(EventEditError::SeriesReadOnly)?;
    if let Some((key, user_zone)) = shown {
        let occurrence = occurrence_event(current, key, zones)?;
        let seen = first_day(&draft_times(&occurrence, user_zone, zones)?);
        let base = first_day(&draft_times(master, user_zone, zones)?);
        let days = base.days_since_epoch() - seen.days_since_epoch();
        draft.times = shift_days(&draft.times, days)?;
    }
    let mut input = master.input().clone();
    input.sequence = input.sequence.saturating_add(1);
    apply(&mut input, draft, Some(master), zones)?;
    let keep = input.start == *master.start() && (input.rule.is_some() || !input.rdates.is_empty());
    if !keep {
        input.exdates.clear();
    }
    let overrides = if keep {
        current.overrides().to_vec()
    } else {
        Vec::new()
    };
    object(Some(Event::new(input, zones)?), overrides)
}

/// L'occurrence `key` modifiée seule : son occurrence modifiée existante
/// (`SEQUENCE` incrémentée), ou une nouvelle, copie de l'événement
/// principal ; la répétition du brouillon ne s'applique pas.
fn edited_occurrence(
    current: &CalendarObject,
    key: &EventTime,
    mut draft: EventDraft,
    zones: &impl TimeZones,
) -> Result<CalendarObject, EventEditError> {
    let existing = override_at(current, key, zones)?;
    let mut input = match existing {
        Some(found) => {
            let mut input = found.input().clone();
            input.sequence = input.sequence.saturating_add(1);
            input
        }
        None => {
            let master = current.master().ok_or(EventEditError::SeriesReadOnly)?;
            let mut input = master.input().clone();
            input.rule = None;
            input.rdates.clear();
            input.exdates.clear();
            input.recurrence_id = Some(key.clone());
            input
        }
    };
    draft.repeat = super::repeat::Repeat::Keep;
    apply(&mut input, draft, None, zones)?;
    let edited = Event::new(input, zones)?;
    let mut overrides: Vec<Event> = current
        .overrides()
        .iter()
        .filter(|event| Some(*event) != existing)
        .cloned()
        .collect();
    overrides.push(edited);
    object(current.master().cloned(), overrides)
}

/// La série coupée à `key` et la nouvelle série qui y commence, d'après le
/// brouillon.
fn split_series(
    current: &CalendarObject,
    key: &EventTime,
    draft: EventDraft,
    split_uid: &str,
    zones: &impl TimeZones,
    expander: &impl RecurrenceExpander,
) -> Result<SeriesChange, EventEditError> {
    let master = current.master().ok_or(EventEditError::SeriesReadOnly)?;
    let at = moment(key, zones)?;
    let shown = occurrence_event(current, key, zones)?;
    let mut input = master.input().clone();
    input.uid = split_uid.to_owned();
    input.sequence = 0;
    input
        .rdates
        .retain(|t| moment(t, zones).is_ok_and(|m| m >= at));
    input
        .exdates
        .retain(|t| moment(t, zones).is_ok_and(|m| m >= at));
    if let Some(rule) = input.rule.take() {
        let mut parts = rule.parts().clone();
        if let RecurrenceEnd::Count(total) = parts.end {
            let elapsed = count_before(master, at, zones, expander)?;
            let left = total
                .checked_sub(elapsed)
                .filter(|left| *left > 0)
                .ok_or(EventEditError::NotAnOccurrence)?;
            parts.end = RecurrenceEnd::Count(left);
        }
        input.rule = Some(RecurrenceRule::new(parts).map_err(|_| EventEditError::Repeat)?);
    }
    // La répétition présentée au dialogue est celle de l'ancienne série :
    // inchangée, elle garde la règle ci-dessus (nombre de fois restant).
    apply(&mut input, draft, Some(master), zones)?;
    let unchanged = input.start == *shown.start();
    if !unchanged {
        input.exdates.clear();
    }
    let mut overrides = Vec::new();
    if unchanged {
        for event in current.overrides() {
            let Some(original) = event.recurrence_id() else {
                continue;
            };
            if moment(original, zones)? > at {
                let mut moved = event.input().clone();
                moved.uid = split_uid.to_owned();
                overrides.push(Event::new(moved, zones)?);
            }
        }
    }
    let split = object(Some(Event::new(input, zones)?), overrides)?;
    Ok(SeriesChange {
        object: truncated(current, key, zones)?,
        split: Some(split),
    })
}

/// La série arrêtée juste avant `key` (`UNTIL` la veille d'une journée
/// entière, une seconde avant sinon, en UTC pour une heure d'un fuseau) ;
/// dates ajoutées, retirées et occurrences modifiées à partir de `key`
/// retirées ; `SEQUENCE` incrémentée.
fn truncated(
    current: &CalendarObject,
    key: &EventTime,
    zones: &impl TimeZones,
) -> Result<CalendarObject, EventEditError> {
    let master = current.master().ok_or(EventEditError::SeriesReadOnly)?;
    let at = moment(key, zones)?;
    let mut input = master.input().clone();
    input.sequence = input.sequence.saturating_add(1);
    if let Some(rule) = input.rule.take() {
        let mut parts = rule.parts().clone();
        parts.end = RecurrenceEnd::Until(just_before(key, at)?);
        input.rule = Some(RecurrenceRule::new(parts).map_err(|_| EventEditError::Repeat)?);
    }
    input
        .rdates
        .retain(|t| moment(t, zones).is_ok_and(|m| m < at));
    input
        .exdates
        .retain(|t| moment(t, zones).is_ok_and(|m| m < at));
    let mut overrides = Vec::new();
    for event in current.overrides() {
        match event.recurrence_id() {
            Some(original) if moment(original, zones)? >= at => {}
            _ => overrides.push(event.clone()),
        }
    }
    object(Some(Event::new(input, zones)?), overrides)
}

/// L'occurrence `key` retirée (`EXDATE`) et son occurrence modifiée
/// supprimée ; `SEQUENCE` incrémentée.
fn excluded(
    current: &CalendarObject,
    key: &EventTime,
    zones: &impl TimeZones,
) -> Result<CalendarObject, EventEditError> {
    let master = current.master().ok_or(EventEditError::SeriesReadOnly)?;
    let at = moment(key, zones)?;
    let mut input = master.input().clone();
    input.sequence = input.sequence.saturating_add(1);
    if !input
        .exdates
        .iter()
        .any(|t| moment(t, zones).is_ok_and(|m| m == at))
    {
        input.exdates.push(key.clone());
    }
    let mut overrides = Vec::new();
    for event in current.overrides() {
        match event.recurrence_id() {
            Some(original) if moment(original, zones)? == at => {}
            _ => overrides.push(event.clone()),
        }
    }
    object(Some(Event::new(input, zones)?), overrides)
}

/// Clé `key` revalidée et ramenée à la forme du début de la série : une
/// occurrence modifiée de l'objet, ou une occurrence que la série
/// engendre (`NotAnOccurrence` sinon).
fn checked_key(
    current: &CalendarObject,
    key: &EventTime,
    zones: &impl TimeZones,
    expander: &impl RecurrenceExpander,
) -> Result<EventTime, EventEditError> {
    let master = current.master().ok_or(EventEditError::SeriesReadOnly)?;
    let key = master_form(key, master.start(), zones)?;
    if override_at(current, &key, zones)?.is_some() {
        return Ok(key);
    }
    let at = moment(&key, zones)?;
    let range = ExpansionRange::new(at, at.checked_add(1).ok_or(EventError::OutOfRange)?)
        .map_err(|_| EventEditError::NotAnOccurrence)?;
    if ExpansionBudget::default().select(&[expansion_cost(current, range)]) != [true] {
        return Err(EventEditError::SeriesReadOnly);
    }
    let expansion = expander
        .expand(current, range, OccurrenceLimit::MAX, &TimeZoneId::utc())
        .map_err(|_| EventEditError::NotAnOccurrence)?;
    let found = expansion.occurrences.iter().any(|occurrence| {
        occurrence.start == at
            && occurrence
                .recurrence_id
                .as_ref()
                .is_some_and(|id| moment(id, zones).is_ok_and(|m| m == at))
    });
    if found {
        Ok(key)
    } else {
        Err(EventEditError::NotAnOccurrence)
    }
}

/// Occurrences de la règle de `master` qui commencent avant `at`, dates
/// retirées comprises (`COUNT` les compte, RFC 5545 § 3.8.5.3), dates
/// ajoutées non comprises ; comptées par fenêtres bornées, dans le budget
/// d'un passage.
fn count_before(
    master: &Event,
    at: Instant,
    zones: &impl TimeZones,
    expander: &impl RecurrenceExpander,
) -> Result<u32, EventEditError> {
    let mut input = master.input().clone();
    input.rdates.clear();
    input.exdates.clear();
    let bare = object(Some(Event::new(input, zones)?), Vec::new())?;
    let mut cursor = moment(master.start(), zones)?;
    let mut count: u32 = 0;
    let mut budget = ExpansionBudget::default();
    for _ in 0..MAX_COUNT_WINDOWS {
        if cursor >= at {
            return Ok(count);
        }
        let end = cursor
            .checked_add(COUNT_WINDOW_DAYS * SECONDS_PER_DAY)
            .map_or(at, |end| end.min(at));
        let range = ExpansionRange::new(cursor, end).map_err(|_| EventEditError::SeriesReadOnly)?;
        if budget.select(&[expansion_cost(&bare, range)]) != [true] {
            return Err(EventEditError::SeriesReadOnly);
        }
        let expansion = expander
            .expand(&bare, range, OccurrenceLimit::MAX, &TimeZoneId::utc())
            .map_err(|_| EventEditError::SeriesReadOnly)?;
        let counted: Vec<Instant> = expansion
            .occurrences
            .iter()
            .map(|o| o.start)
            .filter(|start| *start >= cursor && *start < end)
            .collect();
        count = count.saturating_add(u32::try_from(counted.len()).unwrap_or(u32::MAX));
        cursor = match (expansion.truncated, counted.last()) {
            (true, Some(last)) => last.checked_add(1).ok_or(EventError::OutOfRange)?,
            (true, None) => return Err(EventEditError::SeriesReadOnly),
            (false, _) => end,
        };
    }
    Err(EventEditError::SeriesReadOnly)
}

/// Occurrence modifiée de l'objet pour la clé `key` (même instant).
fn override_at<'a>(
    object: &'a CalendarObject,
    key: &EventTime,
    zones: &impl TimeZones,
) -> Result<Option<&'a Event>, EventEditError> {
    let at = moment(key, zones)?;
    for event in object.overrides() {
        if let Some(original) = event.recurrence_id()
            && original.kind() == key.kind()
            && moment(original, zones)? == at
        {
            return Ok(Some(event));
        }
    }
    Ok(None)
}

/// Instant d'une clé pour la comparer à une autre de même forme : date et
/// heure flottante lues en UTC, comme le développement ici.
fn moment(time: &EventTime, zones: &impl TimeZones) -> Result<Instant, EventEditError> {
    Ok(time
        .instant(&TimeZoneId::utc(), zones)
        .map_err(EventError::from)?)
}

fn same_moment(
    a: &EventTime,
    b: &EventTime,
    zones: &impl TimeZones,
) -> Result<bool, EventEditError> {
    Ok(a.kind() == b.kind() && moment(a, zones)? == moment(b, zones)?)
}

/// Clé `key` écrite comme le début `start` de la série (même fuseau, ou
/// UTC) ; d'une autre forme (journée entière, flottant) :
/// `NotAnOccurrence`.
fn master_form(
    key: &EventTime,
    start: &EventTime,
    zones: &impl TimeZones,
) -> Result<EventTime, EventEditError> {
    if key.kind() != start.kind() {
        return Err(EventEditError::NotAnOccurrence);
    }
    Ok(match (key, start) {
        (EventTime::Utc(_) | EventTime::Zoned { .. }, EventTime::Zoned { zone, .. })
            if key.zone() != Some(zone) =>
        {
            let at = moment(key, zones)?;
            EventTime::Zoned {
                local: zones.to_local(zone, at).map_err(EventError::from)?.local,
                zone: zone.clone(),
            }
        }
        (EventTime::Zoned { .. }, EventTime::Utc(_)) => {
            EventTime::Utc(moment(key, zones)?.to_utc())
        }
        _ => key.clone(),
    })
}

/// Fin (`UNTIL`) d'une série arrêtée juste avant la clé `key` (instant
/// `at`).
fn just_before(key: &EventTime, at: Instant) -> Result<EventTime, EventEditError> {
    let out = || EventEditError::Event(EventError::OutOfRange);
    Ok(match key {
        EventTime::Date(day) => EventTime::Date(day.add_days(-1).ok_or_else(out)?),
        EventTime::Floating(local) => EventTime::Floating(local.add_seconds(-1).ok_or_else(out)?),
        EventTime::Utc(_) | EventTime::Zoned { .. } => {
            EventTime::Utc(at.checked_add(-1).ok_or_else(out)?.to_utc())
        }
    })
}

/// Secondes de l'heure murale d'une heure (une date : à minuit).
fn wall_seconds(time: &EventTime) -> i64 {
    match time {
        EventTime::Date(day) => day.days_since_epoch() * SECONDS_PER_DAY,
        EventTime::Floating(local) | EventTime::Utc(local) | EventTime::Zoned { local, .. } => {
            local.seconds_since_epoch()
        }
    }
}

/// Heure murale décalée de `seconds` (une date : de jours entiers).
fn shift_wall(time: &EventTime, seconds: i64) -> Result<EventTime, EventError> {
    let shift =
        |local: &super::time::DateTime| local.add_seconds(seconds).ok_or(EventError::OutOfRange);
    Ok(match time {
        EventTime::Date(day) => EventTime::Date(
            day.add_days(seconds.div_euclid(SECONDS_PER_DAY))
                .ok_or(EventError::OutOfRange)?,
        ),
        EventTime::Floating(local) => EventTime::Floating(shift(local)?),
        EventTime::Utc(local) => EventTime::Utc(shift(local)?),
        EventTime::Zoned { local, zone } => EventTime::Zoned {
            local: shift(local)?,
            zone: zone.clone(),
        },
    })
}

/// Premier jour d'heures saisies.
fn first_day(times: &DraftTimes) -> super::time::Date {
    match times {
        DraftTimes::AllDay { first, .. } => *first,
        DraftTimes::Timed { start, .. } => start.date(),
    }
}

/// Heures saisies décalées de `days` jours.
fn shift_days(times: &DraftTimes, days: i64) -> Result<DraftTimes, EventError> {
    let day = |d: super::time::Date| d.add_days(days).ok_or(EventError::OutOfRange);
    let wall = |t: super::time::DateTime| {
        t.add_seconds(days * SECONDS_PER_DAY)
            .ok_or(EventError::OutOfRange)
    };
    Ok(match times {
        DraftTimes::AllDay { first, last } => DraftTimes::AllDay {
            first: day(*first)?,
            last: day(*last)?,
        },
        DraftTimes::Timed {
            start,
            start_zone,
            end,
            end_zone,
        } => DraftTimes::Timed {
            start: wall(*start)?,
            start_zone: start_zone.clone(),
            end: wall(*end)?,
            end_zone: end_zone.clone(),
        },
    })
}

fn object(master: Option<Event>, overrides: Vec<Event>) -> Result<CalendarObject, EventEditError> {
    CalendarObject::new(master, overrides).map_err(|_| EventEditError::SeriesReadOnly)
}

#[cfg(test)]
mod tests;
