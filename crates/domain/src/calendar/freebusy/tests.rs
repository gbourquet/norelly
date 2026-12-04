#![allow(clippy::unwrap_used)]

use super::*;

const HOUR: i64 = 3600;

/// 2 juin 2026, minuit UTC, plus `seconds`.
fn at(seconds: i64) -> Instant {
    Instant::from_unix_seconds(1_780_358_400 + seconds).unwrap()
}

/// Deux jours à partir du 2 juin 2026, minuit UTC.
fn range() -> ExpansionRange {
    ExpansionRange::new(at(0), at(48 * HOUR)).unwrap()
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn slot(start: i64, end: i64) -> TimeSlot {
    TimeSlot::new(at(start), at(end)).unwrap()
}

fn request(attendees: &[&str]) -> FreeBusyRequest {
    let attendees: Vec<EmailAddress> = attendees.iter().map(|a| address(a)).collect();
    FreeBusyRequest::new(
        "req-1",
        address("moi@exemple.fr"),
        &attendees,
        range(),
        at(-HOUR),
    )
    .unwrap()
}

fn reply(lines: &[&str]) -> String {
    let mut text = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Serveur//FR\r\nMETHOD:REPLY\r\nBEGIN:VFREEBUSY\r\nUID:req-1\r\nDTSTART:20260602T000000Z\r\nDTEND:20260604T000000Z\r\n",
    );
    for line in lines {
        text.push_str(line);
        text.push_str("\r\n");
    }
    text.push_str("END:VFREEBUSY\r\nEND:VCALENDAR\r\n");
    text
}

/// Lignes logiques d'un texte iCalendar (pliage défait).
fn unfolded(text: &str) -> Vec<String> {
    text.replace("\r\n ", "")
        .split("\r\n")
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn requete_sans_doublon_ni_organisateur() {
    let r = request(&[
        "ana@exemple.fr",
        "MOI@EXEMPLE.FR",
        "ana@EXEMPLE.fr",
        "bob@exemple.fr",
    ]);
    assert_eq!(
        r.attendees(),
        [address("ana@exemple.fr"), address("bob@exemple.fr")]
    );
    assert_eq!(r.organizer(), &address("moi@exemple.fr"));
}

#[test]
fn requete_refusee() {
    let new = |id: &str, attendees: &[EmailAddress]| {
        FreeBusyRequest::new(id, address("moi@exemple.fr"), attendees, range(), at(0))
    };
    assert_eq!(
        new("req", &[address("moi@exemple.fr")]),
        Err(FreeBusyError::NoAttendee)
    );
    assert_eq!(new("req", &[]), Err(FreeBusyError::NoAttendee));
    let ana = [address("ana@exemple.fr")];
    assert_eq!(new("", &ana), Err(FreeBusyError::InvalidId));
    assert_eq!(new("a\r\nX:1", &ana), Err(FreeBusyError::InvalidId));
    assert_eq!(
        new(&"a".repeat(MAX_REQUEST_ID_CHARS + 1), &ana),
        Err(FreeBusyError::InvalidId)
    );
    assert!(new(&"a".repeat(MAX_REQUEST_ID_CHARS), &ana).is_ok());
}

#[test]
fn nombre_de_participants_borne() {
    let many: Vec<EmailAddress> = (0..MAX_FREEBUSY_ATTENDEES + 5)
        .map(|i| address(&format!("p{i}@exemple.fr")))
        .collect();
    let r = FreeBusyRequest::new("req", address("moi@exemple.fr"), &many, range(), at(0)).unwrap();
    assert_eq!(r.attendees().len(), MAX_FREEBUSY_ATTENDEES);
}

#[test]
fn requete_en_icalendar() {
    let text = request(&["ana@exemple.fr", "bob@exemple.fr"]).to_ical();
    assert!(text.ends_with("\r\n"));
    assert_eq!(
        unfolded(&text),
        [
            "BEGIN:VCALENDAR",
            "VERSION:2.0",
            "PRODID:-//Norelly//Norelly//FR",
            "METHOD:REQUEST",
            "BEGIN:VFREEBUSY",
            "UID:req-1",
            "DTSTAMP:20260601T230000Z",
            "DTSTART:20260602T000000Z",
            "DTEND:20260604T000000Z",
            "ORGANIZER:mailto:moi@exemple.fr",
            "ATTENDEE:mailto:ana@exemple.fr",
            "ATTENDEE:mailto:bob@exemple.fr",
            "END:VFREEBUSY",
            "END:VCALENDAR",
        ]
    );
}

#[test]
fn lignes_longues_pliees() {
    let long = format!("{}@exemple.fr", "é".repeat(30));
    let text = request(&[&long]).to_ical();
    for line in text.split("\r\n") {
        assert!(line.len() <= 75, "{line}");
    }
    assert!(unfolded(&text).contains(&format!("ATTENDEE:mailto:{long}")));
}

#[test]
fn periodes_occupees_lues() {
    let busy = parse_free_busy(
        &reply(&[
            "FREEBUSY;FBTYPE=BUSY:20260602T090000Z/20260602T100000Z",
            "FREEBUSY:20260602T140000Z/PT1H30M,20260603T080000Z/P1D",
            "FREEBUSY;FBTYPE=BUSY-TENTATIVE:20260602T093000Z/20260602T110000Z",
            "FREEBUSY;FBTYPE=BUSY-UNAVAILABLE:20260602T200000Z/20260602T210000Z",
            "FREEBUSY;FBTYPE=FREE:20260602T120000Z/20260602T130000Z",
        ]),
        range(),
    )
    .unwrap();
    assert_eq!(
        busy,
        vec![
            slot(9 * HOUR, 11 * HOUR),
            slot(14 * HOUR, 15 * HOUR + 1800),
            slot(20 * HOUR, 21 * HOUR),
            // Jusqu'à la fin de la période demandée.
            slot(32 * HOUR, 48 * HOUR),
        ]
    );
}

#[test]
fn lignes_pliees_et_hors_periode() {
    let busy = parse_free_busy(
        &reply(&[
            "FREEBUSY;FBTYPE=BUSY:20260601T220000Z/2026060",
            " 2T010000Z",
            "FREEBUSY:20260610T090000Z/20260610T100000Z",
        ]),
        range(),
    )
    .unwrap();
    assert_eq!(busy, vec![slot(0, HOUR)]);
}

#[test]
fn libre_partout() {
    assert_eq!(parse_free_busy(&reply(&[]), range()), Some(Vec::new()));
}

#[test]
fn reponse_illisible_refusee() {
    for line in [
        // Heure locale : FREEBUSY est toujours en UTC.
        "FREEBUSY:20260602T090000/20260602T100000",
        "FREEBUSY:20260602T090000Z/20260602T080000Z",
        "FREEBUSY:20260632T090000Z/PT1H",
        "FREEBUSY:20260602T090000Z/-PT1H",
        "FREEBUSY:20260602T090000Z",
        "FREEBUSY:n'importe quoi",
    ] {
        assert_eq!(parse_free_busy(&reply(&[line]), range()), None, "{line}");
    }
    assert_eq!(
        parse_free_busy("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n", range()),
        None
    );
}

#[test]
fn reponse_bornee() {
    let many: Vec<String> = (0..=MAX_BUSY_PERIODS)
        .map(|_| "FREEBUSY:20260602T090000Z/PT1M".to_owned())
        .collect();
    let lines: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(parse_free_busy(&reply(&lines), range()), None);
    let big = reply(&[&format!("X-PAD:{}", "a".repeat(MAX_FREEBUSY_DATA_BYTES))]);
    assert_eq!(parse_free_busy(&big, range()), None);
}

#[test]
fn freebusy_hors_vfreebusy_ignore() {
    let text = "BEGIN:VCALENDAR\r\nFREEBUSY:20260602T090000Z/PT1H\r\nBEGIN:VFREEBUSY\r\nEND:VFREEBUSY\r\nEND:VCALENDAR\r\n";
    assert_eq!(parse_free_busy(text, range()), Some(Vec::new()));
}

fn answer(recipient: &str, status: &str, data: Option<String>) -> FreeBusyAnswer {
    FreeBusyAnswer {
        recipient: recipient.to_owned(),
        status: status.to_owned(),
        data,
    }
}

#[test]
fn reponses_par_participant() {
    let wanted = [
        address("ana@exemple.fr"),
        address("bob@exemple.fr"),
        address("cy@exemple.fr"),
        address("dan@exemple.fr"),
        address("eve@exemple.fr"),
    ];
    let busy = reply(&["FREEBUSY:20260602T090000Z/PT1H"]);
    let answers = [
        answer("MAILTO:ana@EXEMPLE.fr", "2.0;Success", Some(busy.clone())),
        answer("mailto:bob@exemple.fr", "3.7;Invalid calendar user", None),
        answer(
            "mailto:cy@exemple.fr",
            "2.0;Success",
            Some("illisible".into()),
        ),
        answer("mailto:eve@exemple.fr", "2.0", Some(reply(&[]))),
        answer("mailto:zoe@exemple.fr", "2.0;Success", Some(busy)),
    ];
    assert_eq!(
        read_answers(&wanted, &answers, range()),
        vec![
            (
                address("ana@exemple.fr"),
                ParticipantBusy::Known(vec![slot(9 * HOUR, 10 * HOUR)])
            ),
            (address("bob@exemple.fr"), ParticipantBusy::Unknown),
            (address("cy@exemple.fr"), ParticipantBusy::Unknown),
            (address("dan@exemple.fr"), ParticipantBusy::Unknown),
            (
                address("eve@exemple.fr"),
                ParticipantBusy::Known(Vec::new())
            ),
        ]
    );
}

#[test]
fn occupation_commune_de_la_reunion() {
    let own = [slot(8 * HOUR, 9 * HOUR)];
    let attendees = [
        (
            address("ana@exemple.fr"),
            ParticipantBusy::Known(vec![slot(9 * HOUR, 10 * HOUR), slot(14 * HOUR, 15 * HOUR)]),
        ),
        (address("bob@exemple.fr"), ParticipantBusy::Unknown),
        (
            address("cy@exemple.fr"),
            ParticipantBusy::Known(vec![slot(14 * HOUR + 1800, 16 * HOUR)]),
        ),
    ];
    assert_eq!(
        combined_busy(&own, &attendees),
        vec![slot(8 * HOUR, 10 * HOUR), slot(14 * HOUR, 16 * HOUR)]
    );
}
