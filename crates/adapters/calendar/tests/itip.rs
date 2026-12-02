//! Invitations (iTIP, RFC 5546) : méthode, organisateur, participants et
//! statut lus dans le modèle et réécrits, paramètres inconnus gardés,
//! marques propres au poste jamais écrites.
#![allow(clippy::unwrap_used)]

use norelly_calendar::ICalendarCodec;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::event::Event;
use norelly_domain::calendar::itip::{
    AttendeeRole, EventStatus, MAX_ATTENDEES, Method, PartStat, ReceivedInvitation,
};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::ports::CalendarCodec;
use norelly_test_support::calendar_contracts::{itip_stamp, without_stamp};

const REQUEST: &str = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Example//Agenda//EN\r\n\
METHOD:REQUEST\r\n\
BEGIN:VEVENT\r\n\
UID:revue@example.com\r\n\
SEQUENCE:1\r\n\
DTSTART;TZID=Europe/Paris:20250602T100000\r\n\
DTEND;TZID=Europe/Paris:20250602T110000\r\n\
SUMMARY:Revue de projet\r\n\
STATUS:CONFIRMED\r\n\
ORGANIZER;CN=Alice Martin:mailto:alice@example.com\r\n\
ATTENDEE;CN=Alice Martin;ROLE=CHAIR;PARTSTAT=ACCEPTED:mailto:alice@example.com\r\n\
ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE;\r\n \
CN=\"Bob\";X-NUM-GUESTS=0:MAILTO:bob@example.org\r\n\
ATTENDEE;ROLE=OPT-PARTICIPANT;PARTSTAT=X-PEUT-ETRE:mailto:carol@example.org\r\n\
ATTENDEE;CUTYPE=ROOM;CN=Salle 3:urn:uuid:salle-3\r\n\
ATTENDEE;CN=Illisible:mailto:pas une adresse\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn master(object: &CalendarObject) -> &Event {
    object.master().unwrap()
}

#[test]
fn methode_lue_du_vcalendar() {
    let decoded = ICalendarCodec.decode(REQUEST.as_bytes()).unwrap();
    assert_eq!(decoded.method, Some(Method::Request));
    let plain = REQUEST.replace("METHOD:REQUEST\r\n", "");
    assert_eq!(
        ICalendarCodec.decode(plain.as_bytes()).unwrap().method,
        None
    );
}

#[test]
fn organisateur_participants_et_statut_dans_le_modele() {
    let decoded = ICalendarCodec.decode(REQUEST.as_bytes()).unwrap();
    let input = master(&decoded.objects[0]).input();
    assert_eq!(input.status, Some(EventStatus::Confirmed));
    let organizer = input.organizer.as_ref().unwrap();
    assert_eq!(organizer.address, address("alice@example.com"));
    assert_eq!(organizer.name, "Alice Martin");

    let people: Vec<_> = input
        .attendees
        .iter()
        .map(|a| {
            (
                a.address.to_string(),
                a.name.as_str(),
                a.role,
                a.partstat,
                a.rsvp,
            )
        })
        .collect();
    assert_eq!(
        people,
        [
            (
                "alice@example.com".to_owned(),
                "Alice Martin",
                AttendeeRole::Chair,
                PartStat::Accepted,
                false
            ),
            (
                "bob@example.org".to_owned(),
                "Bob",
                AttendeeRole::Required,
                PartStat::NeedsAction,
                true
            ),
            (
                "carol@example.org".to_owned(),
                "",
                AttendeeRole::Optional,
                PartStat::NeedsAction,
                false
            ),
        ]
    );
    // Participant sans adresse électronique (salle) ou à l'adresse
    // illisible : gardé tel quel parmi les propriétés inconnues.
    let extra = input.extra.as_str();
    assert!(extra.contains("urn:uuid:salle-3"), "{extra}");
    assert!(extra.contains("pas une adresse"), "{extra}");
    assert!(!extra.contains("bob@example.org"), "{extra}");
    assert!(!extra.contains("ORGANIZER"), "{extra}");
    assert!(!extra.contains("STATUS"), "{extra}");
}

#[test]
fn aller_retour_itip_avec_parametres_inconnus() {
    let decoded = ICalendarCodec.decode(REQUEST.as_bytes()).unwrap();
    let object = &decoded.objects[0];
    let written = ICalendarCodec
        .encode_itip(Method::Reply, object, itip_stamp())
        .unwrap();
    // Lignes repliées (RFC 5545 § 3.1) remises bout à bout.
    let text = String::from_utf8(written.clone())
        .unwrap()
        .replace("\r\n ", "");
    assert!(text.contains("METHOD:REPLY"), "{text}");
    assert!(text.contains("X-NUM-GUESTS=0"), "{text}");
    assert!(text.contains("CUTYPE=INDIVIDUAL"), "{text}");
    assert_eq!(text.matches("ORGANIZER").count(), 1, "{text}");
    assert_eq!(text.matches("ATTENDEE").count(), 5, "{text}");

    let again = ICalendarCodec.decode(&written).unwrap();
    assert_eq!(again.method, Some(Method::Reply));
    assert_eq!(without_stamp(&again.objects[0]), decoded.objects[0]);
}

#[test]
fn fichier_ordinaire_sans_methode() {
    let decoded = ICalendarCodec.decode(REQUEST.as_bytes()).unwrap();
    let written = ICalendarCodec.encode(&decoded.objects).unwrap();
    let text = String::from_utf8(written.clone()).unwrap();
    assert!(!text.contains("METHOD"), "{text}");
    assert_eq!(
        ICalendarCodec.decode(&written).unwrap().objects,
        decoded.objects
    );
}

#[test]
fn marque_d_invitation_jamais_ecrite() {
    let decoded = ICalendarCodec.decode(REQUEST.as_bytes()).unwrap();
    let event = master(&decoded.objects[0]).received(
        ReceivedInvitation::new(Some(address("bob@example.org"))),
        None,
    );
    let marked = CalendarObject::single(event).unwrap();
    let written = ICalendarCodec
        .encode_itip(Method::Request, &marked, itip_stamp())
        .unwrap();
    let again = ICalendarCodec.decode(&written).unwrap();
    assert_eq!(master(&again.objects[0]).input().invitation, None);
    assert_eq!(without_stamp(&again.objects[0]), decoded.objects[0]);
}

#[test]
fn nom_hostile_nettoye() {
    let hostile = REQUEST.replace(
        "ORGANIZER;CN=Alice Martin:",
        "ORGANIZER;CN=\"Alice\u{202E}nitraM\":",
    );
    let decoded = ICalendarCodec.decode(hostile.as_bytes()).unwrap();
    let organizer = master(&decoded.objects[0])
        .input()
        .organizer
        .clone()
        .unwrap();
    assert_eq!(organizer.name, "AlicenitraM");
}

#[test]
fn nom_avec_guillemet_n_ajoute_aucun_parametre() {
    // Guillemet échappé selon RFC 6868 (`^'`) ou à la manière de
    // certains écrivains (`\"`) : le nom lu n'en garde aucun, et sa
    // réécriture ne produit ni paramètre ni valeur supplémentaire.
    for quoted in [
        "CN=\"Bob^';PARTSTAT=ACCEPTED;X-EVIL=1\"",
        "CN=\"Bob\\\";PARTSTAT=ACCEPTED;X-EVIL=1\"",
    ] {
        let hostile = REQUEST
            .replace(
                "ATTENDEE;CN=Alice Martin;ROLE=CHAIR;",
                &format!("ATTENDEE;{quoted};ROLE=CHAIR;"),
            )
            .replace(
                "ORGANIZER;CN=Alice Martin:",
                &format!("ORGANIZER;{quoted}:"),
            );
        let decoded = ICalendarCodec.decode(hostile.as_bytes()).unwrap();
        let input = master(&decoded.objects[0]).input();
        let names: Vec<&str> = input
            .organizer
            .iter()
            .map(|o| o.name.as_str())
            .chain(input.attendees.iter().map(|a| a.name.as_str()))
            .collect();
        assert!(
            names.iter().all(|n| !n.contains(['"', '^'])),
            "{quoted} : {names:?}"
        );
        let alice = &input.attendees[0];
        assert_eq!(alice.address, address("alice@example.com"));
        assert_eq!(alice.partstat, PartStat::Accepted);

        let written = ICalendarCodec
            .encode_itip(Method::Request, &decoded.objects[0], itip_stamp())
            .unwrap();
        let text = String::from_utf8(written.clone())
            .unwrap()
            .replace("\r\n ", "");
        assert!(!text.contains("\\\""), "{text}");
        let line = text
            .lines()
            .find(|l| l.starts_with("ATTENDEE") && l.ends_with("alice@example.com"))
            .unwrap();
        // Le nom tient tout entier entre ses deux guillemets : ce qu'il
        // contient reste la valeur de `CN`.
        assert_eq!(line.matches('"').count(), 2, "{line}");
        assert!(
            line.starts_with(&format!("ATTENDEE;CN=\"{}\";", alice.name)),
            "{line}"
        );
        let again = ICalendarCodec.decode(&written).unwrap();
        assert_eq!(without_stamp(&again.objects[0]), decoded.objects[0]);
    }
}

#[test]
fn participants_au_dela_de_la_borne_gardes_opaques() {
    let many: String = (0..MAX_ATTENDEES + 3)
        .map(|i| format!("ATTENDEE:mailto:p{i}@example.org\r\n"))
        .collect();
    let crowded = REQUEST.replace(
        "STATUS:CONFIRMED\r\n",
        &format!("STATUS:CONFIRMED\r\n{many}"),
    );
    let decoded = ICalendarCodec.decode(crowded.as_bytes()).unwrap();
    let input = master(&decoded.objects[0]).input();
    assert_eq!(input.attendees.len(), MAX_ATTENDEES);
    let written = ICalendarCodec
        .encode_itip(Method::Request, &decoded.objects[0], itip_stamp())
        .unwrap();
    let text = String::from_utf8(written).unwrap();
    // Tous réécrits : ceux du modèle et ceux gardés opaques.
    assert_eq!(text.matches("ATTENDEE").count(), MAX_ATTENDEES + 3 + 5);
}

#[test]
fn horodatage_lu_et_garde_pour_la_reecriture() {
    let stamped = REQUEST.replace(
        "SEQUENCE:1\r\n",
        "SEQUENCE:1\r\nDTSTAMP:20250501T120000Z\r\n",
    );
    let decoded = ICalendarCodec.decode(stamped.as_bytes()).unwrap();
    let input = master(&decoded.objects[0]).input();
    let expected = Instant::from_utc(DateTime::new(
        Date::new(2025, 5, 1).unwrap(),
        Time::new(12, 0, 0).unwrap(),
    ));
    assert_eq!(input.stamp, Some(expected));
    assert!(input.extra.as_str().contains("DTSTAMP:20250501T120000Z"));

    // Réécrit avec le même horodatage : relu à l'identique, une seule
    // fois ; avec un autre (message iTIP sortant), c'est lui qui est relu.
    let written = ICalendarCodec
        .encode_itip(Method::Request, &decoded.objects[0], expected)
        .unwrap();
    let text = String::from_utf8(written.clone()).unwrap();
    assert_eq!(text.matches("DTSTAMP").count(), 1, "{text}");
    assert_eq!(
        ICalendarCodec.decode(&written).unwrap().objects,
        decoded.objects
    );
    let written = ICalendarCodec
        .encode_itip(Method::Request, &decoded.objects[0], itip_stamp())
        .unwrap();
    let again = ICalendarCodec.decode(&written).unwrap();
    assert_eq!(master(&again.objects[0]).input().stamp, Some(itip_stamp()));
    let plain = ICalendarCodec.encode(&decoded.objects).unwrap();
    assert_eq!(
        ICalendarCodec.decode(&plain).unwrap().objects,
        decoded.objects
    );

    // Sans DTSTAMP, ou en heure locale : pas d'horodatage.
    let decoded = ICalendarCodec.decode(REQUEST.as_bytes()).unwrap();
    assert_eq!(master(&decoded.objects[0]).input().stamp, None);
    let local = REQUEST.replace(
        "SEQUENCE:1\r\n",
        "SEQUENCE:1\r\nDTSTAMP:20250501T120000\r\n",
    );
    let decoded = ICalendarCodec.decode(local.as_bytes()).unwrap();
    assert_eq!(master(&decoded.objects[0]).input().stamp, None);
}

#[test]
fn methode_inconnue_ignoree() {
    let odd = REQUEST.replace("METHOD:REQUEST", "METHOD:X-INCONNUE");
    assert_eq!(ICalendarCodec.decode(odd.as_bytes()).unwrap().method, None);
}

#[test]
fn message_itip_horodate_de_l_envoi() {
    // Un horodatage reçu (et gardé) est remplacé par celui de l'envoi.
    let stamped = REQUEST.replace(
        "SEQUENCE:1\r\n",
        "SEQUENCE:1\r\nDTSTAMP:20250101T000000Z\r\n",
    );
    let decoded = ICalendarCodec.decode(stamped.as_bytes()).unwrap();
    let written = ICalendarCodec
        .encode_itip(Method::Request, &decoded.objects[0], itip_stamp())
        .unwrap();
    let text = String::from_utf8(written).unwrap();
    assert_eq!(text.matches("DTSTAMP").count(), 1, "{text}");
    assert!(text.contains("DTSTAMP:20261201T093000Z\r\n"), "{text}");
    // Un fichier ordinaire garde le sien.
    let plain = String::from_utf8(ICalendarCodec.encode(&decoded.objects).unwrap()).unwrap();
    assert!(plain.contains("DTSTAMP:20250101T000000Z"), "{plain}");
}

#[test]
fn commentaire_lu_dans_le_modele_et_reecrit() {
    let counter = REQUEST.replace("METHOD:REQUEST", "METHOD:COUNTER").replace(
        "SUMMARY:Revue de projet\r\n",
        "SUMMARY:Revue de projet\r\nCOMMENT:Plutôt à 14 h\\, si possible\\nMerci\r\n\
COMMENT:Second mot\r\n",
    );
    let decoded = ICalendarCodec.decode(counter.as_bytes()).unwrap();
    let input = master(&decoded.objects[0]).input();
    assert_eq!(input.comment, "Plutôt à 14 h, si possible\nMerci");
    assert!(input.extra.as_str().contains("Second mot"));
    assert!(!input.extra.as_str().contains("14 h"));

    let written = ICalendarCodec
        .encode_itip(Method::Counter, &decoded.objects[0], itip_stamp())
        .unwrap();
    let again = ICalendarCodec.decode(&written).unwrap();
    assert_eq!(without_stamp(&again.objects[0]), decoded.objects[0]);
    let text = String::from_utf8(written).unwrap().replace("\r\n ", "");
    assert_eq!(text.matches("COMMENT").count(), 2, "{text}");
}
