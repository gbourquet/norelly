//! Fichier iCalendar (ou vCalendar 1.0) reçu (import, invitation, CalDAV) : lecture sans
//! panique, bornes respectées, réécriture relisible ; un VEVENT ou un
//! VTODO réécrit n'a ni propriété à valeur unique en double, ni composant
//! imbriqué qui n'a pas sa place dans un objet d'agenda, ni lien vers un
//! mail ; les tâches réécrites sont relues en même nombre, sans événement
//! ni tâche ajoutés par leurs propriétés inconnues.
#![no_main]

use libfuzzer_sys::fuzz_target;
use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::codec::{MAX_ICALENDAR_EVENTS, MAX_ICALENDAR_TASKS};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::CalendarCodec;
use norelly_domain::tasks::list::TaskListName;
use norelly_domain::tasks::task::Task;

/// Propriétés à valeur unique d'un VEVENT (RFC 5545 § 3.6.1, RFC 7986
/// § 5.9) ; `DTEND` et `DURATION` comptent ensemble.
const SINGLE_VALUED: &[&str] = &[
    "DTSTAMP",
    "UID",
    "CLASS",
    "CREATED",
    "DESCRIPTION",
    "DTSTART",
    "GEO",
    "LAST-MODIFIED",
    "LOCATION",
    "ORGANIZER",
    "PRIORITY",
    "SEQUENCE",
    "STATUS",
    "SUMMARY",
    "TRANSP",
    "URL",
    "RECURRENCE-ID",
    "RRULE",
    "DTEND",
    "COLOR",
];

/// Propriétés à valeur unique propres à un VTODO (RFC 5545 § 3.6.2) ;
/// `DUE` compte avec `DTEND` et `DURATION`.
const TODO_SINGLE_VALUED: &[&str] = &["COMPLETED", "PERCENT-COMPLETE"];

/// Composants d'agenda que le codec réécrit : un seul niveau, sous le
/// VCALENDAR.
const OBJECTS: &[&str] = &["VEVENT", "VTODO"];

/// Sous-composants admis dans un VEVENT ou un VTODO, à toute profondeur.
const NESTABLE: &[&str] = &["VALARM", "PARTICIPANT", "VLOCATION", "VRESOURCE"];

/// Composants écrits sous le VCALENDAR, par type.
#[derive(Default)]
struct WrittenCounts {
    events: usize,
    todos: usize,
}

/// Vérifie l'écriture `text`, analysée à la main (indépendamment de
/// l'analyseur du codec), et rend le nombre de VEVENT et de VTODO écrits
/// sous le VCALENDAR.
fn check_written(text: &str) -> WrittenCounts {
    let mut counts = WrittenCounts::default();
    // Composants ouverts ; pour un VEVENT ou un VTODO, les propriétés
    // uniques vues.
    let mut stack: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.split("\r\n") {
        // Ligne de continuation (repliée) : pas une nouvelle propriété.
        if line.is_empty() || line.starts_with([' ', '\t']) {
            continue;
        }
        let name_end = line.find([';', ':']).unwrap_or(line.len());
        let name = line[..name_end].to_ascii_uppercase();
        let value = line.get(name_end + 1..).unwrap_or("").to_ascii_uppercase();
        let in_object = stack
            .iter()
            .any(|(kind, _)| OBJECTS.contains(&kind.as_str()));
        match name.as_str() {
            "BEGIN" => {
                if in_object {
                    assert!(
                        NESTABLE.contains(&value.as_str()),
                        "{value} imbriqué dans un objet d'agenda : {text}"
                    );
                } else if stack.len() == 1 {
                    match value.as_str() {
                        "VEVENT" => counts.events += 1,
                        "VTODO" => counts.todos += 1,
                        _ => {}
                    }
                }
                stack.push((value, Vec::new()));
            }
            "END" => {
                let (kind, _) = stack.pop().expect("END sans BEGIN");
                assert_eq!(kind, value, "{text}");
            }
            _ => {
                assert_ne!(name, "X-NORELLY-MAIL", "lien vers un mail écrit : {text}");
                let Some((kind, seen)) = stack.last_mut() else {
                    continue;
                };
                let todo = kind == "VTODO";
                if !todo && kind != "VEVENT" {
                    continue;
                }
                let key = if name == "DURATION" || (todo && name == "DUE") {
                    "DTEND".to_owned()
                } else {
                    name
                };
                if SINGLE_VALUED.contains(&key.as_str())
                    || (todo && TODO_SINGLE_VALUED.contains(&key.as_str()))
                {
                    assert!(!seen.contains(&key), "{key} en double : {text}");
                    seen.push(key);
                }
            }
        }
    }
    assert!(stack.is_empty(), "composant non fermé : {text}");
    counts
}

/// En-tête d'un fichier vCalendar 1.0, ajouté devant l'entrée pour que le
/// fuzzing parcoure aussi la traduction vers iCalendar.
const VCALENDAR_1_HEADER: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:1.0\r\n";

fuzz_target!(|bytes: &[u8]| {
    check(bytes);
    check(&[VCALENDAR_1_HEADER, bytes].concat());
});

/// Lecture de `bytes`, puis réécriture et relecture.
fn check(bytes: &[u8]) {
    let Ok(decoded) = ICalendarCodec.decode(bytes) else {
        return;
    };
    let events: usize = decoded
        .objects
        .iter()
        .map(|o| usize::from(o.master().is_some()) + o.overrides().len())
        .sum();
    assert!(events + decoded.skipped <= MAX_ICALENDAR_EVENTS);
    assert!(
        decoded
            .objects
            .iter()
            .flat_map(|o| o.master().into_iter().chain(o.overrides()))
            .all(|e| e.input().mail_link.is_none()),
        "lien vers un mail lu d'un fichier"
    );
    let written = ICalendarCodec
        .encode(&decoded.objects)
        .expect("objets lus réécrits");
    check_written(std::str::from_utf8(&written).expect("écriture en UTF-8"));
    let again = ICalendarCodec.decode(&written).expect("fichier écrit relu");
    assert_eq!(again.objects.len(), decoded.objects.len());
    check_tasks(&decoded.tasks.tasks);
}

/// Réécriture des tâches lues `tasks` (export d'une liste, ressource
/// d'une tâche), puis relecture : autant de tâches, ni événement ni tâche
/// ajoutés par leurs propriétés inconnues ou leur texte opaque, aucun lien
/// vers un mail.
fn check_tasks(tasks: &[Task]) {
    assert!(tasks.len() <= MAX_ICALENDAR_TASKS);
    assert!(
        tasks.iter().all(|t| t.input().mail_link.is_none()),
        "lien vers un mail lu d'un fichier"
    );
    let stamp = Instant::from_unix_seconds(0).expect("instant représentable");
    let name = TaskListName::new("Tâches").expect("nom de liste valide");
    let written = ICalendarCodec
        .encode_task_list(&name, tasks, stamp)
        .expect("tâches lues réécrites");
    check_written_tasks(&written, tasks.len());
    for task in tasks {
        let written = ICalendarCodec
            .encode_task(task, stamp)
            .expect("tâche lue réécrite");
        check_written_tasks(&written, 1);
    }
}

/// Vérifie l'écriture `written` de `count` tâches, puis sa relecture.
fn check_written_tasks(written: &[u8], count: usize) {
    let text = std::str::from_utf8(written).expect("écriture en UTF-8");
    let counts = check_written(text);
    assert_eq!(counts.todos, count, "VTODO ajouté ou perdu : {text}");
    assert_eq!(counts.events, 0, "VEVENT écrit avec des tâches : {text}");
    let again = ICalendarCodec
        .decode(written)
        .expect("tâches écrites relues");
    assert_eq!(again.tasks.tasks.len(), count, "{text}");
    assert_eq!(again.tasks.skipped, 0, "{text}");
    assert!(again.objects.is_empty(), "{text}");
}
