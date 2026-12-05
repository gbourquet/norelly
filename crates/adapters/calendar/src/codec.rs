//! Lecture et écriture iCalendar par `calcard-next`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

use calcard_next::icalendar::timezone::TzResolver;
use calcard_next::icalendar::{
    ICalendar, ICalendarAction, ICalendarComponent, ICalendarComponentType, ICalendarEntry,
    ICalendarParameter, ICalendarParameterName, ICalendarParameterValue, ICalendarProperty,
    ICalendarRelated, ICalendarScheduleAgentValue, ICalendarTransparency, ICalendarValue,
};
use calcard_next::{Entry, Parser};
use norelly_domain::calendar::agenda::CalendarName;
use norelly_domain::calendar::codec::{
    CalendarCodecError, DecodedCalendar, MAX_ICALENDAR_BYTES, MAX_ICALENDAR_EVENTS,
};
use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::event::{
    Event, EventEnd, EventInput, MAX_EVENT_COMMENT_CHARS, MAX_EVENT_DESCRIPTION_CHARS,
    MAX_EVENT_LINK_CHARS, MAX_EVENT_LOCATION_CHARS, MAX_EVENT_TITLE_CHARS, OpaqueProperties,
    Transparency, clean_multi_line, clean_single_line,
};
use norelly_domain::calendar::itip::{MAX_ATTENDEES, Method};
use norelly_domain::calendar::object::{CalendarObject, MAX_OVERRIDES};
use norelly_domain::calendar::recurrence::{RecurrenceEnd, RecurrenceRule};
use norelly_domain::calendar::reminder::{
    MAX_REMINDERS_PER_EVENT, Reminder, ReminderAnchor, ReminderTrigger,
};
use norelly_domain::calendar::remote::ScheduleAgent;
use norelly_domain::calendar::time::Instant;

use crate::JiffTimeZones;
use crate::convert::{
    alarm_component, event_entries, normalize_until, read_duration, read_rule, read_time,
    time_entry,
};
use crate::itip::{method_entry, read_attendee, read_organizer, read_status};

/// Identifiant du produit écrit dans `PRODID`.
const PRODUCT_ID: &str = "-//Norelly//Norelly//FR";

/// Propriété propre à Norelly, autrefois porteuse du lien vers le mail
/// d'origine. Ce lien ne passe jamais par un fichier (il désignerait un
/// mail du poste choisi par l'expéditeur) : la propriété est écartée à la
/// lecture, sans être gardée parmi les propriétés inconnues.
const MAIL_LINK_PROPERTY: &str = "X-NORELLY-MAIL";

/// `name` est [`MAIL_LINK_PROPERTY`].
pub(crate) fn is_mail_link(name: &ICalendarProperty) -> bool {
    matches!(name, ICalendarProperty::Other(name) if name.eq_ignore_ascii_case(MAIL_LINK_PROPERTY))
}

/// Clé d'une propriété qui ne peut figurer qu'une fois dans un VEVENT,
/// `None` pour une propriété qui peut se répéter. RFC 5545 § 3.6.1 :
/// `DTSTAMP`, `UID` (obligatoires, une fois) ; `CLASS`, `CREATED`,
/// `DESCRIPTION`, `DTSTART`, `GEO`, `LAST-MODIFIED`, `LOCATION`,
/// `ORGANIZER`, `PRIORITY`, `SEQUENCE`, `STATUS`, `SUMMARY`, `TRANSP`,
/// `URL`, `RECURRENCE-ID` (une fois au plus) ; `RRULE` (« SHOULD NOT »
/// plus d'une fois : une seconde règle, que le modèle ne garde pas, serait
/// développée par d'autres clients) ; `DTEND` ou `DURATION`, l'un ou
/// l'autre, une fois (même clé). RFC 7986 § 5.9 : `COLOR`. Se répètent
/// légitimement, et ne sont donc pas ici : `ATTACH`, `ATTENDEE`,
/// `CATEGORIES`, `COMMENT`, `CONTACT`, `EXDATE`, `RDATE`,
/// `REQUEST-STATUS`, `RELATED-TO`, `RESOURCES`, `CONFERENCE`, `IMAGE`, les
/// propriétés `X-` et inconnues.
pub(crate) fn single_valued(name: &ICalendarProperty) -> Option<ICalendarProperty> {
    use ICalendarProperty as P;
    match name {
        P::Duration => Some(P::Dtend),
        P::Dtstamp
        | P::Uid
        | P::Class
        | P::Created
        | P::Description
        | P::Dtstart
        | P::Geo
        | P::LastModified
        | P::Location
        | P::Organizer
        | P::Priority
        | P::Sequence
        | P::Status
        | P::Summary
        | P::Transp
        | P::Url
        | P::RecurrenceId
        | P::Rrule
        | P::Dtend
        | P::Color => Some(name.clone()),
        _ => None,
    }
}

/// Propriété que le modèle lit et réécrit lui-même : jamais reprise du
/// texte opaque, où elle doublerait (ou contredirait) celle du modèle.
/// `CONFERENCE` n'en est pas : seul le premier lien est dans le modèle,
/// les suivants (téléphone…) restent opaques.
fn model_owned(name: &ICalendarProperty) -> bool {
    use ICalendarProperty as P;
    is_mail_link(name)
        || matches!(
            name,
            P::Uid
                | P::Dtstart
                | P::Dtend
                | P::Duration
                | P::Sequence
                | P::RecurrenceId
                | P::Rrule
                | P::Rdate
                | P::Exdate
                | P::Summary
                | P::Location
                | P::Description
                | P::Url
                | P::Transp
        )
}

/// Sous-composant admis dans un VEVENT (et dans ses sous-composants) :
/// `VALARM` (RFC 5545 § 3.6.1), `PARTICIPANT`, `VLOCATION`, `VRESOURCE`
/// (RFC 9073). Un VEVENT, VTODO, VJOURNAL, VFREEBUSY, VTIMEZONE ou
/// VCALENDAR imbriqué, ou un composant inconnu, est écarté : réécrit, il
/// ferait lire à d'autres clients un objet que Norelly n'a pas validé.
pub(crate) fn nestable(kind: &ICalendarComponentType) -> bool {
    matches!(
        kind,
        ICalendarComponentType::VAlarm
            | ICalendarComponentType::Participant
            | ICalendarComponentType::VLocation
            | ICalendarComponentType::VResource
    )
}

// ---------------------------------------------------------------------
// Lecture
// ---------------------------------------------------------------------

pub(crate) fn decode(bytes: &[u8]) -> Result<DecodedCalendar, CalendarCodecError> {
    decode_bounded(bytes, MAX_ICALENDAR_BYTES)
}

/// [`decode`] avec la borne `limit` en octets.
fn decode_bounded(bytes: &[u8], limit: usize) -> Result<DecodedCalendar, CalendarCodecError> {
    if bytes.len() > limit {
        return Err(CalendarCodecError::TooLarge);
    }
    // vCalendar 1.0 : traduit en iCalendar, puis lu comme lui.
    if let Some(text) = vcalendar_1_text(bytes) {
        let translated = crate::vcal::translate(&text)?;
        // La traduction peut grossir le fichier (échappements doublés,
        // Windows-1252 relu en UTF-8) : le texte remis à `calcard` est
        // borné comme un fichier iCalendar.
        if translated.text.len() > limit {
            return Err(CalendarCodecError::TooLarge);
        }
        let mut decoded = decode_text(&translated.text)?;
        decoded.skipped += translated.skipped;
        return Ok(decoded);
    }
    decode_text(&String::from_utf8_lossy(bytes))
}

/// Texte de `bytes` s'il s'agit d'un fichier vCalendar 1.0, `None`
/// sinon. Seul un fichier UTF-16 est converti avant d'être reconnu ; un
/// fichier iCalendar 2.0 en UTF-8 n'est pas recopié.
fn vcalendar_1_text(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let text = crate::text::file_text(bytes)?;
        return crate::vcal::is_vcalendar_1(text.as_bytes()).then_some(text);
    }
    if crate::vcal::is_vcalendar_1(bytes) {
        crate::text::file_text(bytes)
    } else {
        None
    }
}

/// Lecture d'un texte iCalendar, de taille déjà bornée.
fn decode_text(text: &str) -> Result<DecodedCalendar, CalendarCodecError> {
    let mut parser = Parser::new(text);
    let mut calendars = Vec::new();
    // Chaque entrée consomme au moins un octet : la boucle est bornée.
    for _ in 0..=text.len() {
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

    // Méthode iTIP du premier VCALENDAR : un message iTIP n'en porte
    // qu'un (RFC 6047 § 2.4).
    let method = calendars.first().and_then(|calendar| {
        calendar
            .components
            .first()?
            .entries
            .iter()
            .find(|entry| entry.name == ICalendarProperty::Method)
            .and_then(crate::itip::read_method)
    });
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
    let mut decoded = grouped.finish();
    decoded.method = method;
    decoded.tasks = crate::todo::read_tasks(&calendars);
    Ok(decoded)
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
            tasks: Default::default(),
            method: None,
            objects,
            skipped: self.skipped,
        }
    }
}

/// Texte d'une propriété (valeurs jointes par une virgule).
pub(crate) fn text_of(entry: &ICalendarEntry) -> String {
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
    let mut stamp = None;
    let mut title = String::new();
    let mut location = String::new();
    let mut description = String::new();
    let mut comment = String::new();
    let mut conference = String::new();
    let mut url = String::new();
    let mut transparency = Transparency::Busy;
    let mut rule = None;
    let mut rdates = Vec::new();
    let mut exdates = Vec::new();
    let mut recurrence_id = None;
    let mut reminders = Vec::new();
    let mut status = None;
    let mut organizer = None;
    let mut attendees = Vec::new();
    let mut extra = String::new();
    let mut seen = HashSet::new();

    for entry in &component.entries {
        // Une propriété à valeur unique en double est écartée, ni lue ni
        // gardée : seule la première compte.
        if let Some(key) = single_valued(&entry.name)
            && !seen.insert(key)
        {
            continue;
        }
        let tz_id = entry.tz_id();
        let first = entry.values.first();
        match &entry.name {
            ICalendarProperty::Uid => {
                // Gardé tel quel : réécrit, il ne désignerait plus le
                // même événement sur le serveur. Un UID que refuse
                // `check_uid` (contrôle, mise en forme, longueur) fait
                // écarter l'événement par `Event::new`.
                uid = Some(text_of(entry));
            }
            ICalendarProperty::Dtstart => {
                start = Some(read_time(first?, tz_id, resolver)?);
            }
            ICalendarProperty::Dtend => {
                end = Some(EventEnd::At(read_time(first?, tz_id, resolver)?));
            }
            ICalendarProperty::Duration => match first? {
                ICalendarValue::Duration(duration) => {
                    end = Some(EventEnd::Duration(read_duration(duration)?));
                }
                _ => return None,
            },
            ICalendarProperty::Sequence => match first {
                Some(ICalendarValue::Integer(n)) => sequence = u32::try_from(*n).unwrap_or(0),
                _ => sequence = 0,
            },
            // Lu dans le modèle et gardé parmi les propriétés inconnues,
            // d'où il est réécrit ; une heure qui n'est pas en UTC
            // (contraire à RFC 5545 § 3.8.7.2) ne date pas la version.
            ICalendarProperty::Dtstamp => {
                stamp = match first.and_then(|value| read_time(value, tz_id, resolver)) {
                    Some(EventTime::Utc(utc)) => Some(Instant::from_utc(utc)),
                    _ => None,
                };
                entry.write_to(&mut extra).ok()?;
            }
            ICalendarProperty::Summary => {
                title = clean_single_line(&text_of(entry), MAX_EVENT_TITLE_CHARS);
            }
            ICalendarProperty::Location => {
                location = clean_single_line(&text_of(entry), MAX_EVENT_LOCATION_CHARS);
            }
            ICalendarProperty::Description => {
                description = clean_multi_line(&text_of(entry), MAX_EVENT_DESCRIPTION_CHARS);
            }
            // Le premier commentaire (le mot d'une réponse ou d'une
            // proposition d'horaire) ; les suivants restent en propriétés
            // inconnues.
            ICalendarProperty::Comment if comment.is_empty() => {
                comment = clean_multi_line(&text_of(entry), MAX_EVENT_COMMENT_CHARS);
                if comment.is_empty() {
                    entry.write_to(&mut extra).ok()?;
                }
            }
            // Le premier lien de visioconférence (RFC 7986) ; les autres
            // (téléphone…) restent en propriétés inconnues.
            ICalendarProperty::Conference if conference.is_empty() => {
                conference = clean_single_line(&text_of(entry), MAX_EVENT_LINK_CHARS);
            }
            ICalendarProperty::Url => {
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
            ICalendarProperty::Rrule => match first? {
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
            ICalendarProperty::RecurrenceId => {
                recurrence_id = Some(read_time(first?, tz_id, resolver)?);
            }
            // Statut, organisateur et participants hors du modèle (valeur
            // inconnue, sans adresse électronique, au-delà de la borne)
            // restent parmi les propriétés inconnues.
            ICalendarProperty::Status if read_status(entry).is_some() => {
                status = read_status(entry);
            }
            ICalendarProperty::Organizer if read_organizer(entry).is_some() => {
                organizer = read_organizer(entry);
            }
            ICalendarProperty::Attendee if attendees.len() < MAX_ATTENDEES => {
                match read_attendee(entry) {
                    Some(attendee) => attendees.push(attendee),
                    None => entry.write_to(&mut extra).ok()?,
                }
            }
            name if is_mail_link(name) => {}
            _ => entry.write_to(&mut extra).ok()?,
        }
    }
    // Rappels affichés dans le modèle (au plus la borne du domaine) ; les
    // autres sous-composants admis dans un VEVENT restent opaques.
    let mut opaque = Vec::new();
    for id in &component.component_ids {
        let Some(child) = calendar.component_by_id(*id) else {
            continue;
        };
        if !nestable(&child.component_type) {
            continue;
        }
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
    input.stamp = stamp;
    input.end = end;
    input.title = title;
    input.location = location;
    input.description = description;
    input.comment = comment;
    input.conference = conference;
    input.url = url;
    input.transparency = transparency;
    input.rule = rule;
    input.rdates = rdates;
    input.exdates = exdates;
    input.recurrence_id = recurrence_id;
    input.reminders = reminders;
    input.status = status;
    input.organizer = organizer;
    input.attendees = attendees;
    input.extra = OpaqueProperties::new(extra).ok()?;
    Some(input)
}

/// Rappel du modèle lu d'un VALARM : `ACTION:DISPLAY`, un seul `TRIGGER`
/// (durée, rapportée au début ou à la fin, ou heure UTC), et sinon
/// seulement un texte (`DESCRIPTION`) ou des identifiants (`UID`,
/// `X-WR-ALARMUID`), que le modèle ne garde pas. Tout autre VALARM
/// (courriel, son, répétition, propriété inconnue) reste opaque : `None`.
pub(crate) fn read_reminder(
    component: &ICalendarComponent,
    resolver: &TzResolver<&str>,
) -> Option<Reminder> {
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
/// (imbrication hostile) ; ceux qui n'ont pas leur place dans un VEVENT
/// sont écartés avec leur contenu, à toute profondeur.
pub(crate) fn write_subcomponents(
    calendar: &ICalendar,
    ids: &[u32],
    out: &mut String,
) -> std::fmt::Result {
    enum Step<'a> {
        Open(&'a ICalendarComponent),
        Close(&'a ICalendarComponent),
    }
    let open = |id: &u32| {
        calendar
            .component_by_id(*id)
            .filter(|c| nestable(&c.component_type))
            .map(Step::Open)
    };
    let mut stack: Vec<Step<'_>> = ids.iter().rev().filter_map(open).collect();
    while let Some(step) = stack.pop() {
        match step {
            Step::Open(child) => {
                write!(out, "BEGIN:{}\r\n", child.component_type.as_str())?;
                for entry in &child.entries {
                    entry.write_to(out)?;
                }
                stack.push(Step::Close(child));
                stack.extend(child.component_ids.iter().rev().filter_map(open));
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
/// l'événement ni en ouvrir un autre. N'en sont repris ni les propriétés
/// du modèle, ni une propriété à valeur unique déjà présente, ni un
/// sous-composant qui n'a pas sa place dans un VEVENT : quelle que soit
/// l'origine du texte opaque, l'événement écrit reste celui du modèle.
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
        let mut seen: HashSet<ICalendarProperty> = target
            .entries
            .iter()
            .filter_map(|entry| single_valued(&entry.name))
            .collect();
        target.entries.extend(
            event
                .entries
                .iter()
                .filter(|entry| {
                    !model_owned(&entry.name)
                        && single_valued(&entry.name).is_none_or(|key| seen.insert(key))
                })
                .cloned(),
        );
    }
    let mut queue: VecDeque<(u32, u32)> = event
        .component_ids
        .iter()
        .map(|child| (*child, id))
        .collect();
    while let Some((source_id, parent)) = queue.pop_front() {
        let Some(child) = source
            .component_by_id(source_id)
            .filter(|c| nestable(&c.component_type))
        else {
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

/// Message iTIP : un VCALENDAR de méthode `method` portant `object`,
/// horodaté `stamp`.
pub(crate) fn encode_itip(
    method: Method,
    object: &CalendarObject,
    stamp: Instant,
) -> Result<Vec<u8>, CalendarCodecError> {
    write(&Mode::Itip(method, stamp), std::slice::from_ref(object))
}

/// Ressource d'un agenda en ligne portant `object`, horodatée et datée de
/// modification `stamp`, invitations envoyées selon `agent`.
pub(crate) fn encode_resource(
    object: &CalendarObject,
    stamp: Instant,
    agent: ScheduleAgent,
) -> Result<Vec<u8>, CalendarCodecError> {
    write(&Mode::Resource(stamp, agent), std::slice::from_ref(object))
}

pub(crate) fn encode(objects: &[CalendarObject]) -> Result<Vec<u8>, CalendarCodecError> {
    write(&Mode::File, objects)
}

/// Export d'un agenda entier nommé `name`, horodaté `stamp`.
pub(crate) fn encode_calendar(
    name: &CalendarName,
    objects: &[CalendarObject],
    stamp: Instant,
) -> Result<Vec<u8>, CalendarCodecError> {
    write(&Mode::Export(name, stamp), objects)
}

/// Forme d'un fichier écrit.
enum Mode<'a> {
    /// Fichier simple, événements tels qu'ils sont.
    File,
    /// Message iTIP de cette méthode, chaque événement horodaté de l'envoi.
    Itip(Method, Instant),
    /// Export d'un agenda de ce nom, un événement sans horodatage horodaté
    /// de l'export.
    Export(&'a CalendarName, Instant),
    /// Ressource d'un agenda en ligne : chaque événement horodaté et daté
    /// de modification, invitations envoyées selon l'agent.
    Resource(Instant, ScheduleAgent),
}

/// Nom d'agenda que lisent Google, Outlook et Apple à l'import.
pub(crate) const CALENDAR_NAME_PROPERTY: &str = "X-WR-CALNAME";

/// Horodate le VEVENT `id` de `stamp` (`DTSTAMP`, juste après l'`UID`)
/// s'il ne l'est pas déjà.
pub(crate) fn stamp_if_missing(calendar: &mut ICalendar, id: u32, stamp: Instant) {
    let stamped = calendar.components.get(id as usize).is_some_and(|event| {
        event
            .entries
            .iter()
            .any(|entry| entry.name == ICalendarProperty::Dtstamp)
    });
    if !stamped {
        restamp(calendar, id, stamp);
    }
}

/// Horodate le VEVENT `id` de `stamp` (`DTSTAMP`, juste après l'`UID`), à
/// la place de l'horodatage qu'il portait.
pub(crate) fn restamp(calendar: &mut ICalendar, id: u32, stamp: Instant) {
    if let Some(event) = calendar.components.get_mut(id as usize) {
        event
            .entries
            .retain(|entry| entry.name != ICalendarProperty::Dtstamp);
        let at = usize::from(!event.entries.is_empty());
        event.entries.insert(
            at,
            time_entry(ICalendarProperty::Dtstamp, &EventTime::Utc(stamp.to_utc())),
        );
    }
}

/// Date de modification du VEVENT `id` : `stamp` (`LAST-MODIFIED`, juste
/// après l'horodatage), à la place de celle qu'il portait.
pub(crate) fn set_last_modified(calendar: &mut ICalendar, id: u32, stamp: Instant) {
    if let Some(event) = calendar.components.get_mut(id as usize) {
        event
            .entries
            .retain(|entry| entry.name != ICalendarProperty::LastModified);
        let at = event
            .entries
            .iter()
            .position(|entry| entry.name == ICalendarProperty::Dtstamp)
            .map_or(0, |i| i + 1);
        event.entries.insert(
            at,
            time_entry(
                ICalendarProperty::LastModified,
                &EventTime::Utc(stamp.to_utc()),
            ),
        );
    }
}

/// Paramètres d'envoi par le serveur (RFC 6638) de l'organisateur et des
/// participants du VEVENT `id` : ceux reçus d'un serveur sont retirés ;
/// avec `Some(Client)`, `SCHEDULE-AGENT=CLIENT` est écrit (le serveur
/// n'envoie aucune invitation) ; avec `Some(Server)`, aucun (le serveur
/// les envoie). Un message iTIP n'en porte aucun.
fn set_schedule_agent(calendar: &mut ICalendar, id: u32, agent: Option<ScheduleAgent>) {
    let Some(event) = calendar.components.get_mut(id as usize) else {
        return;
    };
    for entry in &mut event.entries {
        if !matches!(
            entry.name,
            ICalendarProperty::Organizer | ICalendarProperty::Attendee
        ) {
            continue;
        }
        entry.params.retain(|param| {
            !matches!(
                param.name,
                ICalendarParameterName::ScheduleAgent
                    | ICalendarParameterName::ScheduleStatus
                    | ICalendarParameterName::ScheduleForceSend
            )
        });
        if agent == Some(ScheduleAgent::Client) {
            entry.params.push(ICalendarParameter::schedule_agent(
                ICalendarScheduleAgentValue::Client,
            ));
        }
    }
}

/// Fichier iCalendar portant `objects`, de la forme `mode`.
fn write(mode: &Mode<'_>, objects: &[CalendarObject]) -> Result<Vec<u8>, CalendarCodecError> {
    let events: usize = objects
        .iter()
        .map(|o| usize::from(o.master().is_some()) + o.overrides().len())
        .sum();
    if events > MAX_ICALENDAR_EVENTS {
        return Err(CalendarCodecError::TooManyEvents);
    }
    let mut calendar = new_calendar();
    if let Some(root) = calendar.components.first_mut() {
        match mode {
            Mode::File | Mode::Resource(..) => {}
            Mode::Itip(method, _) => root.entries.push(method_entry(*method)),
            Mode::Export(name, _) => root.entries.push(
                ICalendarEntry::new(ICalendarProperty::Other(CALENDAR_NAME_PROPERTY.to_owned()))
                    .with_value(name.as_str().to_owned()),
            ),
        }
    }
    for object in objects {
        for event in object.master().into_iter().chain(object.overrides()) {
            let id = push_event(&mut calendar, event.input(), true);
            match mode {
                Mode::File => {}
                Mode::Itip(_, stamp) => {
                    restamp(&mut calendar, id, *stamp);
                    set_schedule_agent(&mut calendar, id, None);
                }
                Mode::Export(_, stamp) => stamp_if_missing(&mut calendar, id, *stamp),
                Mode::Resource(stamp, agent) => {
                    restamp(&mut calendar, id, *stamp);
                    set_last_modified(&mut calendar, id, *stamp);
                    set_schedule_agent(&mut calendar, id, Some(*agent));
                }
            }
        }
    }
    calendar.add_missing_timezones();
    let mut out = String::new();
    calendar
        .write_to(&mut out)
        .map_err(|_| CalendarCodecError::NotICalendar)?;
    Ok(out.into_bytes())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// vCalendar 1.0 quelconque sous la borne en octets : sa
        /// traduction n'est lue que si elle tient elle aussi sous la
        /// borne, refusée (`TooLarge`) sinon.
        #[test]
        fn translation_is_bounded_like_a_file(
            value in "[a-z;,\\\\é€\u{80}-\u{9F}]{0,200}",
            limit in 120_usize..700,
        ) {
            let text = format!(
                "BEGIN:VCALENDAR\r\nVERSION:1.0\r\nBEGIN:VEVENT\r\nUID:a\r\n\
                 DTSTART:20240105\r\nX-PAD:{value}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
            );
            prop_assume!(text.len() <= limit);
            let translated = crate::vcal::translate(&text).map(|t| t.text.len());
            let decoded = decode_bounded(text.as_bytes(), limit);
            match translated {
                Ok(len) if len > limit => {
                    prop_assert_eq!(decoded, Err(CalendarCodecError::TooLarge));
                }
                _ => prop_assert_ne!(decoded, Err(CalendarCodecError::TooLarge)),
            }
        }
    }
}
