//! Tâches (VTODO) hostiles ou hors du modèle lues par `calcard-next` :
//! ce que le modèle ne lit pas reste opaque, ce qui n'a pas sa place dans
//! une tâche est écarté, le nombre de tâches est borné.
#![allow(clippy::unwrap_used)]

use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::codec::MAX_ICALENDAR_TASKS;
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::CalendarCodec;
use norelly_domain::tasks::task::TaskStatus;

fn calendar(body: &str) -> Vec<u8> {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//T//T//FR\r\n{body}END:VCALENDAR\r\n")
        .into_bytes()
}

#[test]
fn valeurs_hors_du_modele_gardees_opaques() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nSUMMARY:Premier\r\nSUMMARY:Second\r\n\
             STATUS:X-BLOQUEE\r\nCOMPLETED;TZID=Europe/Paris:20250601T100000\r\n\
             RRULE:FREQ=WEEKLY\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let [task] = decoded.tasks.tasks.as_slice() else {
        panic!("une tâche : {decoded:?}");
    };
    let input = task.input();
    assert_eq!(input.title, "Premier", "seul le premier titre compte");
    assert_eq!(input.status, None);
    assert_eq!(input.completed, None);
    let extra = input.extra.as_str();
    assert!(extra.contains("STATUS:X-BLOQUEE"), "{extra}");
    assert!(extra.contains("COMPLETED"), "{extra}");
    assert!(extra.contains("RRULE:FREQ=WEEKLY"), "{extra}");
    assert!(!extra.contains("Second"), "{extra}");

    // Réécrite, la tâche garde ces valeurs sans doubler l'état.
    let written = String::from_utf8(
        ICalendarCodec
            .encode_task(task, Instant::from_unix_seconds(0).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(written.matches("STATUS").count(), 1, "{written}");
    assert!(written.contains("RRULE:FREQ=WEEKLY"), "{written}");
}

#[test]
fn composant_imbrique_hors_de_place_ecarte() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nSUMMARY:Tâche\r\n\
             BEGIN:VEVENT\r\nUID:cache@t\r\nDTSTART:20250601T100000Z\r\nEND:VEVENT\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\n\
             BEGIN:VTODO\r\nUID:cachee@t\r\nEND:VTODO\r\nEND:VALARM\r\n\
             END:VTODO\r\n",
        ))
        .unwrap();
    assert_eq!(decoded.objects, vec![], "aucun événement caché lu");
    let [task] = decoded.tasks.tasks.as_slice() else {
        panic!("une tâche : {decoded:?}");
    };
    let extra = task.input().extra.as_str();
    assert!(extra.contains("BEGIN:VALARM"), "{extra}");
    assert!(!extra.contains("VEVENT"), "{extra}");
    assert!(!extra.contains("cachee"), "{extra}");
}

#[test]
fn etats_et_textes_nettoyes() {
    let decoded = ICalendarCodec
        .decode(&calendar(
            "BEGIN:VTODO\r\nUID:a@t\r\nSUMMARY:Titre\\nsur deux lignes\u{202E}\r\n\
             STATUS:in-process\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:b@t\r\nSTATUS:CANCELLED\r\nEND:VTODO\r\n\
             BEGIN:VTODO\r\nUID:c@t\r\nDUE:pas une date\r\nEND:VTODO\r\n",
        ))
        .unwrap();
    let tasks = &decoded.tasks.tasks;
    assert_eq!(tasks.len(), 2, "{decoded:?}");
    assert_eq!(tasks[0].input().title, "Titre sur deux lignes");
    assert_eq!(tasks[0].input().status, Some(TaskStatus::InProcess));
    assert_eq!(tasks[1].input().status, Some(TaskStatus::Cancelled));
    assert_eq!(decoded.tasks.skipped, 1, "échéance illisible écartée");
}

#[test]
fn nombre_de_taches_borne() {
    let body: String = (0..=MAX_ICALENDAR_TASKS)
        .map(|i| format!("BEGIN:VTODO\r\nUID:{i}@t\r\nEND:VTODO\r\n"))
        .collect();
    let decoded = ICalendarCodec.decode(&calendar(&body)).unwrap();
    assert_eq!(decoded.tasks.tasks.len(), MAX_ICALENDAR_TASKS);
    assert_eq!(decoded.tasks.skipped, 1);
}
