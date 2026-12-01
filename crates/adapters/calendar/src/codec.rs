//! Lecture et écriture iCalendar par `calcard-next`.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;

use calcard_next::icalendar::timezone::TzResolver;
use calcard_next::icalendar::{
    ICalendar, ICalendarAction, ICalendarComponent, ICalendarComponentType, ICalendarEntry,
    ICalendarParameterName, ICalendarParameterValue, ICalendarProperty, ICalendarRelated,
    ICalendarTransparency, ICalendarValue,
};
use calcard_next::{Entry, Parser};
use norelly_domain::account::AccountId;
use norelly_domain::calendar::codec::{
    CalendarCodecError, DecodedCalendar, MAX_ICALENDAR_BYTES, MAX_ICALENDAR_EVENTS,
};
use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::event::{
    Event, EventEnd, EventInput, MAX_EVENT_DESCRIPTION_CHARS, MAX_EVENT_LINK_CHARS,
    MAX_EVENT_LOCATION_CHARS, MAX_EVENT_TITLE_CHARS, MAX_EVENT_UID_CHARS, OpaqueProperties,
    Transparency, clean_multi_line, clean_single_line,
};
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::calendar::object::{CalendarObject, MAX_OVERRIDES};
use norelly_domain::calendar::recurrence::{RecurrenceEnd, RecurrenceRule};
use norelly_domain::calendar::reminder::{
    MAX_REMINDERS_PER_EVENT, Reminder, ReminderAnchor, ReminderTrigger,
};
use norelly_domain::calendar::time::Instant;

use crate::JiffTimeZones;
use crate::convert::{
    MAIL_LINK_PROPERTY, alarm_component, event_entries, normalize_until, read_duration, read_rule,
    read_time,
};

/// Identifiant du produit écrit dans `PRODID`.
const PRODUCT_ID: &str = "-//Norelly//Norelly//FR";

// ---------------------------------------------------------------------
// Lecture
// ---------------------------------------------------------------------

pub(crate) fn decode(bytes: &[u8]) -> Result<DecodedCalendar, CalendarCodecError> {
    if bytes.len() > MAX_ICALENDAR_BYTES {
        return Err(CalendarCodecError::TooLarge);
    }
    let text = String::from_utf8_lossy(bytes);
    let mut parser = Parser::new(&text);
    let mut calendars = Vec::new();
    // Chaque entrée consomme au moins un octet : la boucle est bornée.
    for _ in 0..=bytes.len() {
        match parser.entry() {
            Entry::ICalendar(calendar)
                if calendar.components.first().is_some_and(|root| {
                    root.component_type == ICalendarComponentType::VCalendar
                }) =>
            {
                calendars.push(calendar);
            }
            Entry::Eof | Entry::TooManyComponents => break,
            _ => {}
        }
    }
    if calendars.is_empty() {
        return Err(CalendarCodecError::NotICalendar);
    }
    let events: usize = calendars.iter().map(|c| top_events(c).count()).sum();
    if events > MAX_ICALENDAR_EVENTS {
        return Err(CalendarCodecError::TooManyEvents);
    }

    let mut grouped = Grouped::default();
    for calendar in &calendars {
        let resolver = calendar.build_tz_resolver();
        for id in top_events(calendar) {
            match read_event(calendar, id, &resolver)
                .and_then(|input| Event::new(input, &JiffTimeZones).ok())
            {
                Some(event) => grouped.add(event),
                None => grouped.skipped += 1,
            }
        }
    }
    Ok(grouped.finish())
}

/// VEVENT directement sous le VCALENDAR.
fn top_events(calendar: &ICalendar) -> impl Iterator<Item = u32> + '_ {
    calendar
        .components
        .first()
        .map_or(&[][..], |root| root.component_ids.as_slice())
        .iter()
        .copied()
        .filter(|id| {
            calendar
                .component_by_id(*id)
                .is_some_and(|c| c.component_type == ICalendarComponentType::VEvent)
        })
}

/// Événements regroupés par `UID`, dans l'ordre de leur première
/// apparition.
#[derive(Default)]
struct Grouped {
    order: Vec<String>,
    objects: HashMap<String, (Option<Event>, Vec<Event>)>,
    skipped: usize,
}

impl Grouped {
    fn add(&mut self, event: Event) {
        let uid = event.uid().to_owned();
        let (master, overrides) = self.objects.entry(uid.clone()).or_insert_with(|| {
            self.order.push(uid);
            (None, Vec::new())
        });
        match event.recurrence_id() {
            None if master.is_none() => *master = Some(event),
            Some(original)
                if overrides.len() < MAX_OVERRIDES
                    && overrides
                        .iter()
                        .all(|o| o.recurrence_id() != Some(original)) =>
            {
                overrides.push(event);
            }
            // Deuxième événement principal, occurrence en double ou de trop.
            _ => self.skipped += 1,
        }
    }

    fn finish(mut self) -> DecodedCalendar {
        let mut objects = Vec::new();
        for uid in &self.order {
            let Some((master, overrides)) = self.objects.remove(uid) else {
                continue;
            };
            let count = overrides.len();
            match CalendarObject::new(master.clone(), overrides) {
                Ok(object) => objects.push(object),
                Err(_) => {
                    // Occurrences modifiées incompatibles avec la série :
                    // la série seule est gardée.
                    self.skipped += count;
                    if let Some(object) = master.and_then(|m| CalendarObject::single(m).ok()) {
                        objects.push(object);
                    }
                }
            }
        }
        DecodedCalendar {
            objects,
            skipped: self.skipped,
        }
    }
}

/// Lien vers le mail d'origine écrit par [`crate::convert::mail_link_value`]
/// (`<compte>/<Message-ID>`), revalidé par le domaine.
fn read_mail_link(value: &str) -> Option<MailLink> {
    let (account, message_id) = value.split_once('/')?;
    let account = AccountId::new(account.parse().ok()?).ok()?;
    MailLink::new(account, message_id).ok()
}

/// Texte d'une propriété (valeurs jointes par une virgule).
fn text_of(entry: &ICalendarEntry) -> String {
    entry
        .values
        .iter()
        .filter_map(ICalendarValue::as_text)
        .collect::<Vec<_>>()
        .join(",")
}

/// Événement lu d'un VEVENT, non validé ; `None` s'il lui manque son
/// `UID` ou son début, ou si une valeur connue est illisible.
fn read_event(calendar: &ICalendar, id: u32, resolver: &TzResolver<&str>) -> Option<EventInput> {
    let component = calendar.component_by_id(id)?;
    let mut uid = None;
    let mut start = None;
    let mut end = None;
    let mut sequence = 0;
    let mut title = String::new();
    let mut location = String::new();
    let mut description = String::new();
    let mut conference = String::new();
    let mut url = String::new();
    let mut transparency = Transparency::Busy;
    let mut rule = None;
    let mut rdates = Vec::new();
    let mut exdates = Vec::new();
    let mut recurrence_id = None;
    let mut mail_link = None;
    let mut reminders = Vec::new();
    let mut extra = String::new();

    for entry in &component.entries {
        let tz_id = entry.tz_id();
        let first = entry.values.first();
        match &entry.name {
            ICalendarProperty::Uid if uid.is_none() => {
                uid = Some(clean_single_line(&text_of(entry), MAX_EVENT_UID_CHARS));
            }
            ICalendarProperty::Dtstart if start.is_none() => {
                start = Some(read_time(first?, tz_id, resolver)?);
            }
            ICalendarProperty::Dtend if end.is_none() => {
                end = Some(EventEnd::At(read_time(first?, tz_id, resolver)?));
            }
            ICalendarProperty::Duration if end.is_none() => match first? {
                ICalendarValue::Duration(duration) => {
                    end = Some(EventEnd::Duration(read_duration(duration)?));
                }
                _ => return None,
            },
            ICalendarProperty::Sequence => match first {
                Some(ICalendarValue::Integer(n)) => sequence = u32::try_from(*n).unwrap_or(0),
                _ => sequence = 0,
            },
            ICalendarProperty::Summary if title.is_empty() => {
                title = clean_single_line(&text_of(entry), MAX_EVENT_TITLE_CHARS);
            }
            ICalendarProperty::Location if location.is_empty() => {
                location = clean_single_line(&text_of(entry), MAX_EVENT_LOCATION_CHARS);
            }
            ICalendarProperty::Description if description.is_empty() => {
                description = clean_multi_line(&text_of(entry), MAX_EVENT_DESCRIPTION_CHARS);
            }
            // Le premier lien de visioconférence (RFC 7986) ; les autres
            // (téléphone…) restent en propriétés inconnues.
            ICalendarProperty::Conference if conference.is_empty() => {
                conference = clean_single_line(&text_of(entry), MAX_EVENT_LINK_CHARS);
            }
            ICalendarProperty::Url if url.is_empty() => {
                url = clean_single_line(&text_of(entry), MAX_EVENT_LINK_CHARS);
            }
            ICalendarProperty::Transp => {
                transparency = match first {
                    Some(ICalendarValue::Transparency(ICalendarTransparency::Transparent)) => {
                        Transparency::Free
                    }
                    _ => Transparency::Busy,
                };
            }
            ICalendarProperty::Rrule if rule.is_none() => match first? {
                ICalendarValue::RecurrenceRule(value) => rule = Some(read_rule(value)?),
                _ => return None,
            },
            ICalendarProperty::Rdate => {
                for value in &entry.values {
                    rdates.push(read_time(value, tz_id, resolver)?);
                }
            }
            ICalendarProperty::Exdate => {
                for value in &entry.values {
                    exdates.push(read_time(value, tz_id, resolver)?);
                }
            }
            ICalendarProperty::RecurrenceId if recurrence_id.is_none() => {
                recurrence_id = Some(read_time(first?, tz_id, resolver)?);
            }
            // Lien illisible : écarté, l'événement reste.
            ICalendarProperty::Other(name) if name.eq_ignore_ascii_case(MAIL_LINK_PROPERTY) => {
                if mail_link.is_none() {
                    mail_link = read_mail_link(&text_of(entry));
                }
            }
            _ => entry.write_to(&mut extra).ok()?,
        }
    }
    // Rappels affichés dans le modèle (au plus la borne du domaine) ; les
    // autres sous-composants restent opaques.
    let mut opaque = Vec::new();
    for id in &component.component_ids {
        let Some(child) = calendar.component_by_id(*id) else {
            continue;
        };
        match read_reminder(child, resolver) {
            Some(reminder) if reminders.len() < MAX_REMINDERS_PER_EVENT => {
                reminders.push(reminder);
            }
            _ => opaque.push(*id),
        }
    }
    write_subcomponents(calendar, &opaque, &mut extra).ok()?;

    let start = start?;
    let rule = match rule {
        Some(mut rule) => {
            if let RecurrenceEnd::Until(until) = rule.end {
                rule.end = RecurrenceEnd::Until(normalize_until(until, &start));
            }
            Some(RecurrenceRule::new(rule).ok()?)
        }
        None => None,
    };
    let mut input = EventInput::new(uid?, start);
    input.sequence = sequence;
    input.end = end;
    input.title = title;
    input.location = location;
    input.description = description;
    input.conference = conference;
    input.url = url;
    input.transparency = transparency;
    input.rule = rule;
    input.rdates = rdates;
    input.exdates = exdates;
    input.recurrence_id = recurrence_id;
    input.mail_link = mail_link;
    input.reminders = reminders;
    input.extra = OpaqueProperties::new(extra).ok()?;
    Some(input)
}

/// Rappel du modèle lu d'un VALARM : `ACTION:DISPLAY`, un seul `TRIGGER`
/// (durée, rapportée au début ou à la fin, ou heure UTC), et sinon
/// seulement un texte (`DESCRIPTION`) ou des identifiants (`UID`,
/// `X-WR-ALARMUID`), que le modèle ne garde pas. Tout autre VALARM
/// (courriel, son, répétition, propriété inconnue) reste opaque : `None`.
fn read_reminder(component: &ICalendarComponent, resolver: &TzResolver<&str>) -> Option<Reminder> {
    if component.component_type != ICalendarComponentType::VAlarm
        || !component.component_ids.is_empty()
    {
        return None;
    }
    let mut display = false;
    let mut trigger = None;
    for entry in &component.entries {
        match &entry.name {
            ICalendarProperty::Action if !display => {
                display = matches!(
                    entry.values.as_slice(),
                    [ICalendarValue::Action(ICalendarAction::Display)]
                );
                if !display {
                    return None;
                }
            }
            ICalendarProperty::Trigger if trigger.is_none() => {
                trigger = Some(read_trigger(entry, resolver)?);
            }
            ICalendarProperty::Description | ICalendarProperty::Uid => {}
            ICalendarProperty::Other(name) if name.eq_ignore_ascii_case("X-WR-ALARMUID") => {}
            _ => return None,
        }
    }
    if !display {
        return None;
    }
    Reminder::new(trigger?).ok()
}

/// Déclencheur d'un VALARM : durée signée (`RELATED=START` ou `END`), ou
/// heure UTC (`VALUE=DATE-TIME`).
fn read_trigger(entry: &ICalendarEntry, resolver: &TzResolver<&str>) -> Option<ReminderTrigger> {
    let mut anchor = ReminderAnchor::Start;
    for param in &entry.params {
        match (&param.name, &param.value) {
            (ICalendarParameterName::Related, ICalendarParameterValue::Related(related)) => {
                anchor = match related {
                    ICalendarRelated::Start => ReminderAnchor::Start,
                    ICalendarRelated::End => ReminderAnchor::End,
                };
            }
            (ICalendarParameterName::Value, _) => {}
            _ => return None,
        }
    }
    match entry.values.as_slice() {
        [ICalendarValue::Duration(duration)] => {
            let seconds = (i64::from(duration.weeks) * 7 + i64::from(duration.days)) * 86_400
                + i64::from(duration.hours) * 3600
                + i64::from(duration.minutes) * 60
                + i64::from(duration.seconds);
            Some(ReminderTrigger::Relative {
                anchor,
                offset_seconds: if duration.neg { -seconds } else { seconds },
            })
        }
        [value @ ICalendarValue::PartialDateTime(_)] if anchor == ReminderAnchor::Start => {
            match read_time(value, None, resolver)? {
                EventTime::Utc(utc) => Some(ReminderTrigger::Absolute(Instant::from_utc(utc))),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Écrit les sous-composants `ids` (rappels…) tels quels, sans récursion
/// (imbrication hostile).
fn write_subcomponents(calendar: &ICalendar, ids: &[u32], out: &mut String) -> std::fmt::Result {
    enum Step<'a> {
        Open(&'a ICalendarComponent),
        Close(&'a ICalendarComponent),
    }
    let mut stack: Vec<Step<'_>> = ids
        .iter()
        .rev()
        .filter_map(|id| calendar.component_by_id(*id).map(Step::Open))
        .collect();
    while let Some(step) = stack.pop() {
        match step {
            Step::Open(child) => {
                write!(out, "BEGIN:{}\r\n", child.component_type.as_str())?;
                for entry in &child.entries {
                    entry.write_to(out)?;
                }
                stack.push(Step::Close(child));
                stack.extend(
                    child
                        .component_ids
                        .iter()
                        .rev()
                        .filter_map(|id| calendar.component_by_id(*id).map(Step::Open)),
                );
            }
            Step::Close(child) => write!(out, "END:{}\r\n", child.component_type.as_str())?,
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Écriture
// ---------------------------------------------------------------------

/// Nouveau VCALENDAR vide (`VERSION`, `PRODID`).
pub(crate) fn new_calendar() -> ICalendar {
    let mut root = ICalendarComponent::new(ICalendarComponentType::VCalendar);
    root.entries = vec![
        ICalendarEntry::new(ICalendarProperty::Version).with_value("2.0".to_owned()),
        ICalendarEntry::new(ICalendarProperty::Prodid).with_value(PRODUCT_ID.to_owned()),
    ];
    ICalendar {
        components: vec![root],
    }
}

/// Ajoute un VEVENT sous le VCALENDAR de `calendar` et rend son numéro.
pub(crate) fn push_event(calendar: &mut ICalendar, input: &EventInput, complete: bool) -> u32 {
    let id = u32::try_from(calendar.components.len()).unwrap_or(u32::MAX);
    let mut component = ICalendarComponent::new(ICalendarComponentType::VEvent);
    component.entries = event_entries(input, complete);
    calendar.components.push(component);
    if let Some(root) = calendar.components.first_mut() {
        root.component_ids.push(id);
    }
    if complete {
        for reminder in &input.reminders {
            let alarm = u32::try_from(calendar.components.len()).unwrap_or(u32::MAX);
            calendar
                .components
                .push(alarm_component(reminder, &input.title));
            if let Some(event) = calendar.components.get_mut(id as usize) {
                event.component_ids.push(alarm);
            }
        }
    }
    if complete && !input.extra.is_empty() {
        append_opaque(calendar, id, input.extra.as_str());
    }
    id
}

/// Recopie sous le VEVENT `id` les propriétés et sous-composants du texte
/// opaque `extra`, relu dans un VEVENT d'emballage : seul le contenu de ce
/// premier VEVENT est repris, si bien qu'un texte opaque ne peut ni fermer
/// l'événement ni en ouvrir un autre.
fn append_opaque(calendar: &mut ICalendar, id: u32, extra: &str) {
    let wrapped =
        format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n{extra}END:VEVENT\r\nEND:VCALENDAR\r\n");
    let Ok(source) = ICalendar::parse(&wrapped) else {
        return;
    };
    let Some(event_id) = top_events(&source).next() else {
        return;
    };
    let Some(event) = source.component_by_id(event_id) else {
        return;
    };
    if let Some(target) = calendar.components.get_mut(id as usize) {
        target.entries.extend(event.entries.iter().cloned());
    }
    let mut queue: VecDeque<(u32, u32)> = event
        .component_ids
        .iter()
        .map(|child| (*child, id))
        .collect();
    while let Some((source_id, parent)) = queue.pop_front() {
        let Some(child) = source.component_by_id(source_id) else {
            continue;
        };
        let new_id = u32::try_from(calendar.components.len()).unwrap_or(u32::MAX);
        calendar.components.push(ICalendarComponent {
            component_type: child.component_type.clone(),
            entries: child.entries.clone(),
            component_ids: Vec::new(),
        });
        if let Some(parent) = calendar.components.get_mut(parent as usize) {
            parent.component_ids.push(new_id);
        }
        queue.extend(
            child
                .component_ids
                .iter()
                .map(|grandchild| (*grandchild, new_id)),
        );
    }
}

pub(crate) fn encode(objects: &[CalendarObject]) -> Result<Vec<u8>, CalendarCodecError> {
    let events: usize = objects
        .iter()
        .map(|o| usize::from(o.master().is_some()) + o.overrides().len())
        .sum();
    if events > MAX_ICALENDAR_EVENTS {
        return Err(CalendarCodecError::TooManyEvents);
    }
    let mut calendar = new_calendar();
    for object in objects {
        for event in object.master().into_iter().chain(object.overrides()) {
            push_event(&mut calendar, event.input(), true);
        }
    }
    calendar.add_missing_timezones();
    let mut out = String::new();
    calendar
        .write_to(&mut out)
        .map_err(|_| CalendarCodecError::NotICalendar)?;
    Ok(out.into_bytes())
}
