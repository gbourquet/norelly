//! Tâches (VTODO, RFC 5545 § 3.6.2) : lecture et écriture par
//! `calcard-next`. Le modèle lit l'`UID`, le titre, les notes, l'échéance,
//! l'état, l'instant de fin, la priorité, l'avancement, la tâche
//! parente (`RELATED-TO;RELTYPE=PARENT`), la répétition et les rappels
//! affichés rapportés à l'échéance (`RELATED=END`) ou à un instant fixé ;
//! le reste (horodatage, rappels rapportés au début, autres liens…) est
//! gardé en données opaques et réécrit tel quel.
//!
//! La répétition (`RRULE`) n'est lue que si elle part de l'échéance : une
//! tâche sans début (`DTSTART`) et avec une échéance, que la règle accepte
//! ([`check_rule_fits`]). Sinon elle reste opaque, réécrite telle quelle.
//! Une tâche répétée dans Norelly n'écrit ni le début ni l'ancienne règle
//! opaques : sa règle part de l'échéance.

use std::collections::{HashSet, VecDeque};

use calcard_next::icalendar::timezone::TzResolver;
use calcard_next::icalendar::{
    ICalendar, ICalendarComponent, ICalendarComponentType, ICalendarEntry, ICalendarParameter,
    ICalendarParameterName, ICalendarParameterValue, ICalendarProperty, ICalendarRelationshipType,
    ICalendarStatus, ICalendarValue,
};
use norelly_domain::calendar::codec::{CalendarCodecError, DecodedTasks, MAX_ICALENDAR_TASKS};
use norelly_domain::calendar::event::{
    EventTime, OpaqueProperties, check_rule_fits, clean_multi_line, clean_single_line,
};
use norelly_domain::calendar::recurrence::{RecurrenceEnd, RecurrenceRule};
use norelly_domain::calendar::reminder::{
    MAX_REMINDERS_PER_EVENT, Reminder, ReminderAnchor, ReminderTrigger,
};
use norelly_domain::calendar::time::Instant;
use norelly_domain::tasks::list::TaskListName;
use norelly_domain::tasks::priority::{TaskPercent, TaskPriority};
use norelly_domain::tasks::task::{
    MAX_TASK_NOTES_CHARS, MAX_TASK_TITLE_CHARS, Task, TaskInput, TaskStatus, received_parent,
};

use crate::JiffTimeZones;
use crate::codec::{
    CALENDAR_NAME_PROPERTY, is_mail_link, nestable, new_calendar, read_reminder, restamp,
    set_last_modified, single_valued, stamp_if_missing, text_of, write_subcomponents,
};
use crate::convert::{
    alarm_component, normalize_until, read_rule, read_time, rule_value, time_entry,
};

// ---------------------------------------------------------------------
// Lecture
// ---------------------------------------------------------------------

/// VTODO directement sous le VCALENDAR.
fn top_todos(calendar: &ICalendar) -> impl Iterator<Item = u32> + '_ {
    calendar
        .components
        .first()
        .map_or(&[][..], |root| root.component_ids.as_slice())
        .iter()
        .copied()
        .filter(|id| {
            calendar
                .component_by_id(*id)
                .is_some_and(|c| c.component_type == ICalendarComponentType::VTodo)
        })
}

/// Tâches des VCALENDAR `calendars`, une par `UID` (la première), dans
/// l'ordre ; une tâche refusée, en double, occurrence modifiée d'une tâche
/// répétée (`RECURRENCE-ID`, pas encore lue) ou au-delà de
/// [`MAX_ICALENDAR_TASKS`] est écartée et comptée.
pub(crate) fn read_tasks(calendars: &[ICalendar]) -> DecodedTasks {
    let mut decoded = DecodedTasks::default();
    let mut seen = HashSet::new();
    for calendar in calendars {
        let resolver = calendar.build_tz_resolver();
        for id in top_todos(calendar) {
            if decoded.tasks.len() >= MAX_ICALENDAR_TASKS {
                decoded.skipped += 1;
                continue;
            }
            let task = read_task(calendar, id, &resolver)
                .and_then(|input| Task::new(input, &JiffTimeZones).ok());
            match task {
                Some(task) if seen.insert(task.uid().to_owned()) => decoded.tasks.push(task),
                _ => decoded.skipped += 1,
            }
        }
    }
    decoded
}

/// Clé d'une propriété qui ne peut figurer qu'une fois dans un VTODO
/// (celles d'un VEVENT, plus `COMPLETED` et `PERCENT-COMPLETE` ; `DUE` et
/// `DURATION`, l'un ou l'autre, une fois).
fn todo_single_valued(name: &ICalendarProperty) -> Option<ICalendarProperty> {
    match name {
        ICalendarProperty::Due => Some(ICalendarProperty::Dtend),
        ICalendarProperty::Completed | ICalendarProperty::PercentComplete => Some(name.clone()),
        _ => single_valued(name),
    }
}

/// Propriété que le modèle de la tâche lit et réécrit lui-même : jamais
/// reprise du texte opaque. Le lien vers un mail, propre au poste, n'est
/// jamais lu d'un fichier ni écrit.
fn todo_model_owned(name: &ICalendarProperty) -> bool {
    is_mail_link(name)
        || matches!(
            name,
            ICalendarProperty::Uid
                | ICalendarProperty::Summary
                | ICalendarProperty::Description
                | ICalendarProperty::Due
                | ICalendarProperty::RecurrenceId
        )
}

/// Lien de parenté (`RELATED-TO`, `RELTYPE=PARENT` ou sans `RELTYPE`,
/// RFC 5545 § 3.2.15) : celui du modèle d'une sous-tâche.
fn is_parent_link(entry: &ICalendarEntry) -> bool {
    entry.name == ICalendarProperty::RelatedTo
        && match entry.parameter(&ICalendarParameterName::Reltype) {
            None => true,
            Some(ICalendarParameterValue::Reltype(ICalendarRelationshipType::Parent)) => true,
            Some(ICalendarParameterValue::Text(text)) => text.eq_ignore_ascii_case("PARENT"),
            Some(_) => false,
        }
}

/// Règle de l'entrée `entry` (`RRULE`) appliquée à l'échéance `due` :
/// `UNTIL` ramené à la forme de l'échéance, règle validée et acceptée pour
/// elle ; `None` sinon.
fn due_rule(entry: &ICalendarEntry, due: &EventTime) -> Option<RecurrenceRule> {
    let Some(ICalendarValue::RecurrenceRule(value)) = entry.values.first() else {
        return None;
    };
    let mut input = read_rule(value)?;
    if let RecurrenceEnd::Until(until) = input.end {
        input.end = RecurrenceEnd::Until(normalize_until(until, due));
    }
    let rule = RecurrenceRule::new(input).ok()?;
    check_rule_fits(&rule, due).is_ok().then_some(rule)
}

fn read_status(entry: &ICalendarEntry) -> Option<TaskStatus> {
    let raw = entry.values.first()?.as_text()?.trim().to_ascii_uppercase();
    match raw.as_str() {
        "NEEDS-ACTION" => Some(TaskStatus::NeedsAction),
        "IN-PROCESS" => Some(TaskStatus::InProcess),
        "COMPLETED" => Some(TaskStatus::Completed),
        "CANCELLED" => Some(TaskStatus::Cancelled),
        _ => None,
    }
}

/// Valeur entière d'une propriété (`PRIORITY`, `PERCENT-COMPLETE`), de 0
/// à 255.
fn small_integer(value: Option<&ICalendarValue>) -> Option<u8> {
    match value? {
        ICalendarValue::Integer(n) => u8::try_from(*n).ok(),
        _ => None,
    }
}

/// Instant de fin (`COMPLETED`), s'il est en UTC comme le veut RFC 5545
/// (§ 3.8.2.1).
fn completed_at(entry: &ICalendarEntry, resolver: &TzResolver<&str>) -> Option<Instant> {
    match read_time(entry.values.first()?, entry.tz_id(), resolver)? {
        EventTime::Utc(utc) => Some(Instant::from_utc(utc)),
        _ => None,
    }
}

/// Rappel qu'une tâche garde dans son modèle : rapporté à l'échéance
/// (`RELATED=END`) ou à un instant fixé, pas au début (`DTSTART`).
fn due_anchored(reminder: &Reminder) -> bool {
    !matches!(
        reminder.trigger(),
        ReminderTrigger::Relative {
            anchor: ReminderAnchor::Start,
            ..
        }
    )
}

/// Tâche lue d'un VTODO, non validée ; `None` s'il lui manque son `UID`,
/// si c'est une occurrence modifiée, ou si son échéance est illisible. Seul
/// le premier lien de parenté compte ; une parente que le domaine écarte
/// ([`received_parent`]) laisse la tâche sans parente.
fn read_task(calendar: &ICalendar, id: u32, resolver: &TzResolver<&str>) -> Option<TaskInput> {
    let component = calendar.component_by_id(id)?;
    let mut uid = None;
    let mut input = TaskInput::new("");
    let mut extra = String::new();
    let mut seen = HashSet::new();
    let mut parent: Option<Option<String>> = None;
    let starts = component
        .entries
        .iter()
        .any(|entry| entry.name == ICalendarProperty::Dtstart);
    let mut rule_entry = None;
    for entry in &component.entries {
        if is_parent_link(entry) {
            parent.get_or_insert_with(|| Some(text_of(entry)));
            continue;
        }
        // Une propriété à valeur unique en double est écartée.
        if let Some(key) = todo_single_valued(&entry.name)
            && !seen.insert(key)
        {
            continue;
        }
        let first = entry.values.first();
        match &entry.name {
            ICalendarProperty::Uid => uid = Some(text_of(entry)),
            ICalendarProperty::RecurrenceId => return None,
            ICalendarProperty::Summary => {
                input.title = clean_single_line(&text_of(entry), MAX_TASK_TITLE_CHARS);
            }
            ICalendarProperty::Description => {
                input.notes = clean_multi_line(&text_of(entry), MAX_TASK_NOTES_CHARS);
            }
            ICalendarProperty::Due => {
                input.due = Some(read_time(first?, entry.tz_id(), resolver)?);
            }
            // État et fin hors du modèle (valeur inconnue, heure qui n'est
            // pas en UTC) restent parmi les propriétés inconnues.
            ICalendarProperty::Status if read_status(entry).is_some() => {
                input.status = read_status(entry);
            }
            ICalendarProperty::Completed if completed_at(entry, resolver).is_some() => {
                input.completed = completed_at(entry, resolver);
            }
            name if is_mail_link(name) => {}
            // Priorité et avancement hors bornes : parmi les propriétés
            // inconnues, réécrits tels quels.
            ICalendarProperty::Priority
                if small_integer(first).and_then(TaskPriority::new).is_some() =>
            {
                input.priority = small_integer(first).and_then(TaskPriority::new);
            }
            ICalendarProperty::PercentComplete
                if small_integer(first).and_then(TaskPercent::new).is_some() =>
            {
                input.percent = small_integer(first).and_then(TaskPercent::new);
            }
            // La première règle, si la tâche n'a pas de début : lue après
            // l'échéance, qui peut la suivre.
            ICalendarProperty::Rrule if !starts && rule_entry.is_none() => {
                rule_entry = Some(entry);
            }
            _ => entry.write_to(&mut extra).ok()?,
        }
    }
    if let Some(entry) = rule_entry {
        match input.due.as_ref().and_then(|due| due_rule(entry, due)) {
            Some(rule) => input.rule = Some(rule),
            None => entry.write_to(&mut extra).ok()?,
        }
    }
    // Rappels de l'échéance ou d'un instant fixé dans le modèle (au plus
    // la borne du domaine) ; les autres sous-composants admis restent
    // opaques.
    let mut opaque = Vec::new();
    for child in component.component_ids.iter().copied() {
        let Some(sub) = calendar
            .component_by_id(child)
            .filter(|c| nestable(&c.component_type))
        else {
            continue;
        };
        match read_reminder(sub, resolver).filter(due_anchored) {
            Some(reminder) if input.reminders.len() < MAX_REMINDERS_PER_EVENT => {
                input.reminders.push(reminder);
            }
            _ => opaque.push(child),
        }
    }
    write_subcomponents(calendar, &opaque, &mut extra).ok()?;
    input.uid = uid?;
    input.parent = parent
        .flatten()
        .and_then(|raw| received_parent(&input.uid, &raw));
    input.extra = OpaqueProperties::new(extra).ok()?;
    Some(input)
}

// ---------------------------------------------------------------------
// Écriture
// ---------------------------------------------------------------------

fn status_value(status: TaskStatus) -> ICalendarStatus {
    match status {
        TaskStatus::NeedsAction => ICalendarStatus::NeedsAction,
        TaskStatus::InProcess => ICalendarStatus::InProcess,
        TaskStatus::Completed => ICalendarStatus::Completed,
        TaskStatus::Cancelled => ICalendarStatus::Cancelled,
    }
}

/// Propriétés du modèle d'une tâche.
fn task_entries(input: &TaskInput) -> Vec<ICalendarEntry> {
    let mut entries =
        vec![ICalendarEntry::new(ICalendarProperty::Uid).with_value(input.uid.clone())];
    for (name, text) in [
        (ICalendarProperty::Summary, &input.title),
        (ICalendarProperty::Description, &input.notes),
    ] {
        if !text.is_empty() {
            entries.push(ICalendarEntry::new(name).with_value(text.clone()));
        }
    }
    if let Some(due) = &input.due {
        entries.push(time_entry(ICalendarProperty::Due, due));
    }
    if let Some(status) = input.status {
        entries
            .push(ICalendarEntry::new(ICalendarProperty::Status).with_value(status_value(status)));
    }
    if let Some(parent) = &input.parent {
        entries.push(
            ICalendarEntry::new(ICalendarProperty::RelatedTo)
                .with_param(ICalendarParameter::reltype(
                    ICalendarRelationshipType::Parent,
                ))
                .with_value(parent.clone()),
        );
    }
    if let Some(completed) = input.completed {
        entries.push(time_entry(
            ICalendarProperty::Completed,
            &EventTime::Utc(completed.to_utc()),
        ));
    }
    if let Some(priority) = input.priority {
        entries.push(
            ICalendarEntry::new(ICalendarProperty::Priority)
                .with_value(ICalendarValue::Integer(i64::from(priority.get()))),
        );
    }
    if let Some(percent) = input.percent {
        entries.push(
            ICalendarEntry::new(ICalendarProperty::PercentComplete)
                .with_value(ICalendarValue::Integer(i64::from(percent.get()))),
        );
    }
    if let Some(rule) = &input.rule {
        entries.push(
            ICalendarEntry::new(ICalendarProperty::Rrule)
                .with_value(ICalendarValue::RecurrenceRule(Box::new(rule_value(rule)))),
        );
    }
    entries
}

/// Ajoute un VTODO sous le VCALENDAR de `calendar` et rend son numéro.
fn push_task(calendar: &mut ICalendar, task: &Task) -> u32 {
    let id = u32::try_from(calendar.components.len()).unwrap_or(u32::MAX);
    let mut component = ICalendarComponent::new(ICalendarComponentType::VTodo);
    component.entries = task_entries(task.input());
    calendar.components.push(component);
    if let Some(root) = calendar.components.first_mut() {
        root.component_ids.push(id);
    }
    for reminder in &task.input().reminders {
        let alarm = u32::try_from(calendar.components.len()).unwrap_or(u32::MAX);
        calendar
            .components
            .push(alarm_component(reminder, &task.input().title));
        if let Some(todo) = calendar.components.get_mut(id as usize) {
            todo.component_ids.push(alarm);
        }
    }
    if !task.input().extra.is_empty() {
        append_opaque(calendar, id, task.input().extra.as_str());
    }
    id
}

/// Recopie sous le VTODO `id` les propriétés et sous-composants du texte
/// opaque `extra`, relu dans un VTODO d'emballage : seul le contenu de ce
/// premier VTODO est repris (un texte opaque ne peut ni fermer la tâche ni
/// en ouvrir une autre), sans les propriétés du modèle, ni une propriété à
/// valeur unique déjà présente, ni un lien de parenté (celui du modèle
/// seul), ni un sous-composant qui n'a pas sa place
/// dans une tâche.
fn append_opaque(calendar: &mut ICalendar, id: u32, extra: &str) {
    let wrapped =
        format!("BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\n{extra}END:VTODO\r\nEND:VCALENDAR\r\n");
    let Ok(source) = ICalendar::parse(&wrapped) else {
        return;
    };
    let Some(todo) = top_todos(&source)
        .next()
        .and_then(|todo| source.component_by_id(todo))
    else {
        return;
    };
    if let Some(target) = calendar.components.get_mut(id as usize) {
        let mut seen: HashSet<ICalendarProperty> = target
            .entries
            .iter()
            .filter_map(|entry| todo_single_valued(&entry.name))
            .collect();
        // Une règle du modèle part de l'échéance : ni début ni autre règle
        // opaques avec elle.
        let repeats = target
            .entries
            .iter()
            .any(|entry| entry.name == ICalendarProperty::Rrule);
        target.entries.extend(
            todo.entries
                .iter()
                .filter(|entry| {
                    !todo_model_owned(&entry.name)
                        && !is_parent_link(entry)
                        && !(repeats
                            && matches!(
                                entry.name,
                                ICalendarProperty::Rrule | ICalendarProperty::Dtstart
                            ))
                        && todo_single_valued(&entry.name).is_none_or(|key| seen.insert(key))
                })
                .cloned(),
        );
    }
    let mut queue: VecDeque<(u32, u32)> = todo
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

/// Texte iCalendar de `calendar`, avec la description de chaque fuseau
/// utilisé.
fn finish(mut calendar: ICalendar) -> Result<Vec<u8>, CalendarCodecError> {
    calendar.add_missing_timezones();
    let mut out = String::new();
    calendar
        .write_to(&mut out)
        .map_err(|_| CalendarCodecError::NotICalendar)?;
    Ok(out.into_bytes())
}

/// Ressource d'une tâche, horodatée et datée de modification `stamp`.
pub(crate) fn encode_task(task: &Task, stamp: Instant) -> Result<Vec<u8>, CalendarCodecError> {
    let mut calendar = new_calendar();
    let id = push_task(&mut calendar, task);
    restamp(&mut calendar, id, stamp);
    set_last_modified(&mut calendar, id, stamp);
    finish(calendar)
}

/// Export d'une liste de tâches nommée `name` ; une tâche sans
/// horodatage reçoit `stamp`.
pub(crate) fn encode_task_list(
    name: &TaskListName,
    tasks: &[Task],
    stamp: Instant,
) -> Result<Vec<u8>, CalendarCodecError> {
    if tasks.len() > MAX_ICALENDAR_TASKS {
        return Err(CalendarCodecError::TooManyEvents);
    }
    let mut calendar = new_calendar();
    if let Some(root) = calendar.components.first_mut() {
        root.entries.push(
            ICalendarEntry::new(ICalendarProperty::Other(CALENDAR_NAME_PROPERTY.to_owned()))
                .with_value(name.as_str().to_owned()),
        );
    }
    for task in tasks {
        let id = push_task(&mut calendar, task);
        stamp_if_missing(&mut calendar, id, stamp);
    }
    finish(calendar)
}
