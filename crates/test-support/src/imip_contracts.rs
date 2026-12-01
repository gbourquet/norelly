//! Suite de contrat de [`ItipComposer`] (messages iMIP, RFC 6047),
//! exécutée contre le faux ([`FakeItipComposer`]) et contre l'adaptateur
//! `render`.

use mail_parser::{Message, MessageParser, MimeHeaders, PartType};
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::event::{Event, EventEnd, EventInput, EventTime};
use norelly_domain::calendar::imip::{ItipMail, itip_recipients};
use norelly_domain::calendar::itip::{Attendee, Method, Organizer};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::time::{Date, DateTime, Time};
use norelly_domain::compose::draft::Recipient;
use norelly_domain::ports::{
    ComposeBuildError, ComposedMessage, ITIP_FILE_NAME, ItipComposer, ItipComposition,
    OutgoingMessage,
};

use crate::calendar_contracts::FakeTimeZones;

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|_| panic!("{raw}"))
}

/// Réunion organisée par Alice, avec Bob et Carol.
#[must_use]
pub fn sample_meeting() -> CalendarObject {
    let day = Date::new(2026, 12, 7).unwrap_or_else(|_| panic!("date"));
    let at = |hour| {
        EventTime::Utc(DateTime::new(
            day,
            Time::new(hour, 0, 0).unwrap_or_else(|_| panic!("heure")),
        ))
    };
    let mut input = EventInput::new("reunion@norelly", at(9));
    input.end = Some(EventEnd::At(at(10)));
    input.title = "Réunion d'été".to_owned();
    let mut organizer = Organizer::new(address("alice@example.com"));
    organizer.name = "Alice Martin".to_owned();
    input.organizer = Some(organizer);
    input.attendees = ["bob@example.org", "carol@example.net"]
        .into_iter()
        .map(|a| {
            let mut attendee = Attendee::new(address(a));
            attendee.rsvp = true;
            attendee
        })
        .collect();
    let event = Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}"));
    CalendarObject::single(event).unwrap_or_else(|e| panic!("{e}"))
}

/// Fichier iCalendar d'exemple : non ASCII, ligne repliée.
fn sample_icalendar(method: Method) -> Vec<u8> {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Norelly//Tests//FR\r\n\
METHOD:{}\r\nBEGIN:VEVENT\r\nUID:reunion@norelly\r\nSUMMARY:Réunion d'été\\, \
budget et suite du projet de l'année prochaine pour toute l'équ\r\n ipe\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n",
        method.as_str()
    )
    .into_bytes()
}

fn composition(method: Method, from: &str, text: &str) -> ItipComposition {
    let object = sample_meeting();
    let sender = Recipient::new(
        if from.starts_with("alice") {
            "Alice Martin"
        } else {
            "Bob"
        },
        address(from),
    );
    let to = itip_recipients(method, &object, sender.address());
    let mail = ItipMail::new(
        method,
        &object,
        sender,
        to,
        "Invitation : Réunion d'été",
        text,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    ItipComposition {
        mail,
        icalendar: sample_icalendar(method),
        date: 1_796_117_400,
    }
}

fn normalized(text: &str) -> String {
    text.replace("\r\n", "\n").trim_end().to_owned()
}

/// Contrat : un message de l'organisateur (`REQUEST`, `CANCEL`) ou d'un
/// participant (`REPLY`) se relit avec ses adresses, son sujet, son texte
/// lisible, sa partie `text/calendar` de même méthode dans une
/// alternative avec le texte, et le fichier joint ; l'enveloppe porte
/// l'expéditeur et les destinataires ; la copie locale est le message
/// transmis.
pub fn itip_composer_contract(composer: &impl ItipComposer) {
    for (method, from) in [
        (Method::Request, "alice@example.com"),
        (Method::Cancel, "alice@example.com"),
        (Method::Reply, "bob@example.org"),
    ] {
        let text =
            "Réunion d'été\nlundi 7 décembre 2026, 9:00 – 10:00 (UTC)\n\nOrdre du jour : budget";
        let c = composition(method, from, text);
        let built = composer
            .compose_itip(&c)
            .unwrap_or_else(|e| panic!("{method:?} : {e}"));
        let expected_to: Vec<String> = c
            .mail
            .to()
            .iter()
            .map(|r| r.address().to_string())
            .collect();
        assert_eq!(built.outgoing.from, from, "{method:?}");
        assert_eq!(built.outgoing.recipients, expected_to, "{method:?}");
        assert_eq!(built.local_copy, built.outgoing.raw, "{method:?}");

        let message = MessageParser::default()
            .parse(&built.outgoing.raw)
            .unwrap_or_else(|| panic!("{method:?} : message illisible"));
        assert_eq!(
            message
                .from()
                .and_then(|a| a.first())
                .and_then(|a| a.address()),
            Some(from)
        );
        let to: Vec<String> = message
            .to()
            .map(|a| {
                a.iter()
                    .filter_map(|p| p.address())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(to, expected_to, "{method:?}");
        assert_eq!(message.subject(), Some("Invitation : Réunion d'été"));
        assert!(message.message_id().is_some_and(|id| !id.is_empty()));
        assert!(message.date().is_some());
        check_structure(&message, method, &c.icalendar, text);
    }
}

/// `multipart/mixed` [ `multipart/alternative` [ texte, calendrier ],
/// fichier joint ].
fn check_structure(message: &Message<'_>, method: Method, icalendar: &[u8], text: &str) {
    let media = |id: u32| {
        message
            .part(id)
            .and_then(|p| p.content_type())
            .map(|ct| {
                format!(
                    "{}/{}",
                    ct.ctype().to_ascii_lowercase(),
                    ct.subtype().unwrap_or_default().to_ascii_lowercase()
                )
            })
            .unwrap_or_default()
    };
    let children = |id: u32| match message.part(id).map(|p| &p.body) {
        Some(PartType::Multipart(children)) => children.clone(),
        _ => Vec::new(),
    };
    assert_eq!(media(0), "multipart/mixed");
    let top = children(0);
    assert_eq!(top.len(), 2, "{method:?}");
    let (alternative, file) = (top[0], top[1]);
    assert_eq!(media(alternative), "multipart/alternative");
    let inner = children(alternative);
    assert_eq!(inner.len(), 2, "{method:?}");
    assert_eq!(media(inner[0]), "text/plain");
    let plain = message
        .part(inner[0])
        .and_then(|p| p.text_contents())
        .unwrap_or_default();
    assert_eq!(normalized(plain), normalized(text));

    assert_eq!(media(inner[1]), "text/calendar");
    let calendar = message
        .part(inner[1])
        .unwrap_or_else(|| panic!("calendrier"));
    let param = calendar
        .content_type()
        .and_then(|ct| ct.attribute("method"))
        .unwrap_or_default();
    assert!(param.eq_ignore_ascii_case(method.as_str()), "{param}");
    assert_eq!(calendar.contents(), icalendar);

    assert_eq!(media(file), "application/ics");
    let attached = message.part(file).unwrap_or_else(|| panic!("fichier"));
    assert_eq!(attached.attachment_name(), Some(ITIP_FILE_NAME));
    assert_eq!(attached.contents(), icalendar);
}

/// Faux constructeur : le message MIME écrit à la main, sans encodage
/// (UTF-8 brut), d'une frontière fixe.
#[derive(Debug, Default, Clone, Copy)]
pub struct FakeItipComposer;

impl ItipComposer for FakeItipComposer {
    fn compose_itip(
        &self,
        composition: &ItipComposition,
    ) -> Result<ComposedMessage, ComposeBuildError> {
        let mail = &composition.mail;
        let calendar = String::from_utf8(composition.icalendar.clone())
            .map_err(|_| ComposeBuildError::Mime("iCalendar non UTF-8".to_owned()))?;
        let to: Vec<String> = mail.to().iter().map(|r| r.address().to_string()).collect();
        let raw = format!(
            "From: <{from}>\r\nTo: {to}\r\nSubject: =?utf-8?b?{subject}?=\r\n\
Date: Tue, 1 Dec 2026 09:30:00 +0000\r\nMessage-ID: <faux.{date}@norelly.test>\r\n\
MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"m\"\r\n\r\n\
--m\r\nContent-Type: multipart/alternative; boundary=\"a\"\r\n\r\n\
--a\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{text}\r\n\
--a\r\nContent-Type: text/calendar; charset=utf-8; method={method}\r\n\
Content-Transfer-Encoding: 8bit\r\n\r\n{calendar}\r\n--a--\r\n\
--m\r\nContent-Type: application/ics; name=\"{file}\"\r\n\
Content-Disposition: attachment; filename=\"{file}\"\r\n\
Content-Transfer-Encoding: 8bit\r\n\r\n{calendar}\r\n--m--\r\n",
            from = mail.from().address(),
            to = to
                .iter()
                .map(|a| format!("<{a}>"))
                .collect::<Vec<_>>()
                .join(", "),
            subject = base64(mail.subject().as_bytes()),
            date = composition.date,
            text = mail.text(),
            method = mail.method().as_str(),
            file = ITIP_FILE_NAME,
        )
        .into_bytes();
        Ok(ComposedMessage {
            outgoing: OutgoingMessage {
                from: mail.from().address().to_string(),
                recipients: to,
                raw: raw.clone(),
            },
            local_copy: raw,
        })
    }
}

/// Base64 (RFC 4648), pour le sujet encodé du faux.
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faux_constructeur_respecte_le_contrat() {
        itip_composer_contract(&FakeItipComposer);
    }
}
