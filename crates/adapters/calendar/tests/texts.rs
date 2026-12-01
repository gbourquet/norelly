//! Textes et identifiants d'événement lus par `calcard-next` : les
//! liants des émojis et des écritures qui en ont besoin sont conservés,
//! les caractères qui maquillent le texte retirés, l'`UID` jamais
//! réécrit.
#![allow(clippy::unwrap_used)]

use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::event::EventInput;
use norelly_domain::ports::CalendarCodec;

const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
const FLAG: &str = "\u{1F1EB}\u{1F1F7}";
const PERSIAN: &str = "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}";
const DEVANAGARI: &str = "\u{0915}\u{094D}\u{200D}\u{0937}";

fn event(uid: &str, summary: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Tests//FR\r\nBEGIN:VEVENT\r\n\
         UID:{uid}\r\nDTSTART:20250602T080000Z\r\nDTEND:20250602T090000Z\r\n\
         SUMMARY:{summary}\r\nLOCATION:{summary}\r\nDESCRIPTION:{summary}\r\n\
         END:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

fn decoded(text: &str) -> (Vec<EventInput>, usize) {
    let decoded = ICalendarCodec.decode(text.as_bytes()).unwrap();
    let inputs = decoded
        .objects
        .iter()
        .map(|object| object.master().unwrap().input().clone())
        .collect();
    (inputs, decoded.skipped)
}

#[test]
fn textes_avec_liants_conserves_a_la_reception() {
    for text in [FAMILY, FLAG, PERSIAN, DEVANAGARI] {
        let summary = format!("Anniversaire {text}");
        let (inputs, skipped) = decoded(&event(&format!("{text}@norelly.test"), &summary));
        assert_eq!(skipped, 0);
        assert_eq!(inputs[0].uid, format!("{text}@norelly.test"));
        assert_eq!(inputs[0].title, summary);
        assert_eq!(inputs[0].location, summary);
        assert_eq!(inputs[0].description, summary);
    }
}

#[test]
fn texte_retourne_nettoye_a_la_reception() {
    let (inputs, skipped) = decoded(&event("ok@norelly.test", "\u{202E}Facture gpj.exe"));
    assert_eq!(skipped, 0);
    assert_eq!(inputs[0].title, "Facture gpj.exe");
}

#[test]
fn uid_jamais_reecrit() {
    // Un UID gardé tel quel désigne le même événement que sur le serveur.
    let (inputs, skipped) = decoded(&event(" abc@norelly.test ", "Réunion"));
    assert_eq!(skipped, 0);
    assert_eq!(inputs[0].uid, " abc@norelly.test ");
    // Un UID qui contient un caractère de mise en forme ne peut pas être
    // gardé : l'événement est écarté plutôt que rattaché à un autre UID.
    for uid in ["abc\u{202E}@norelly.test", "abc\u{200B}@norelly.test"] {
        let (inputs, skipped) = decoded(&event(uid, "Réunion"));
        assert!(inputs.is_empty(), "{uid:?}");
        assert_eq!(skipped, 1, "{uid:?}");
    }
}
