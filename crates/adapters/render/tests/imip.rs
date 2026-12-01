//! Messages iMIP (RFC 6047) construits par `lettre` : contrat du port, et
//! relecture par l'extracteur des invitations reçues.
#![allow(clippy::unwrap_used)]

use norelly_domain::calendar::imip::{ItipMail, itip_recipients};
use norelly_domain::calendar::itip::Method;
use norelly_domain::compose::draft::Recipient;
use norelly_domain::ports::{CalendarPartExtractor, FetchedBody, ItipComposer, ItipComposition};
use norelly_render::calendar_part::MimeCalendarExtractor;
use norelly_render::compose::MimeComposer;
use norelly_test_support::imip_contracts::{itip_composer_contract, sample_meeting};

#[test]
fn constructeur_lettre_respecte_le_contrat() {
    itip_composer_contract(&MimeComposer);
}

fn request(icalendar: &[u8]) -> ItipComposition {
    let object = sample_meeting();
    let alice = Recipient::new(
        "Alice Martin",
        norelly_domain::address::EmailAddress::parse("alice@example.com").unwrap(),
    );
    let to = itip_recipients(Method::Request, &object, alice.address());
    ItipComposition {
        mail: ItipMail::new(Method::Request, &object, alice, to, "Invitation", "Texte").unwrap(),
        icalendar: icalendar.to_vec(),
        date: 1_796_117_400,
    }
}

#[test]
fn invitation_envoyee_relue_comme_une_invitation_recue() {
    let icalendar = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n";
    let built = MimeComposer.compose_itip(&request(icalendar)).unwrap();
    assert_eq!(
        MimeCalendarExtractor.calendar_part(&FetchedBody::Full(built.outgoing.raw), None),
        Some(icalendar.to_vec())
    );
}

#[test]
fn lignes_du_message_sous_la_limite_smtp() {
    // Ligne iCalendar bien plus longue que 998 octets (RFC 5322 § 2.1.1) :
    // encodée, jamais transmise telle quelle.
    let long = format!(
        "BEGIN:VCALENDAR\r\nX-LONG:{}\r\nEND:VCALENDAR\r\n",
        "é".repeat(800)
    );
    let built = MimeComposer
        .compose_itip(&request(long.as_bytes()))
        .unwrap();
    let raw = String::from_utf8_lossy(&built.outgoing.raw);
    assert!(raw.split("\r\n").all(|line| line.len() <= 998), "{raw}");
}

#[test]
fn deux_messages_deux_identifiants() {
    let icalendar = b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n";
    let id = |raw: &[u8]| {
        mail_parser::MessageParser::default()
            .parse(raw)
            .and_then(|m| m.message_id().map(str::to_owned))
    };
    let a = MimeComposer.compose_itip(&request(icalendar)).unwrap();
    let b = MimeComposer.compose_itip(&request(icalendar)).unwrap();
    assert!(id(&a.outgoing.raw).is_some_and(|i| i.ends_with("@example.com")));
    assert_ne!(id(&a.outgoing.raw), id(&b.outgoing.raw));
}
