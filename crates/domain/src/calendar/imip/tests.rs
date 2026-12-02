#![allow(clippy::unwrap_used)]

use super::*;
use crate::account::AccountId;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventEnd, EventInput};
use crate::calendar::itip::{AttendeeRole, PartStat, ReceivedInvitation};
use crate::calendar::mail_link::MailLink;
use crate::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn person(name: &str, raw: &str) -> Recipient {
    Recipient::new(name, address(raw))
}

fn attendee(raw: &str, partstat: PartStat) -> Attendee {
    let mut attendee = Attendee::new(address(raw));
    attendee.partstat = partstat;
    attendee.rsvp = true;
    attendee
}

/// Réunion organisée par Alice, avec Bob et Carol.
fn meeting() -> EventInput {
    let mut input = EventInput::new("revue@norelly", paris(wall(day(2025, 6, 2), 10, 0)));
    input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
    input.title = "Revue".to_owned();
    let mut organizer = Organizer::new(address("alice@example.com"));
    organizer.name = "Alice".to_owned();
    input.organizer = Some(organizer);
    let mut bob = attendee("bob@example.org", PartStat::Accepted);
    bob.name = "Bob".to_owned();
    input.attendees = vec![bob, attendee("carol@example.net", PartStat::NeedsAction)];
    input
}

fn object(input: EventInput) -> CalendarObject {
    CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()
}

fn alice() -> Recipient {
    person("Alice", "alice@example.com")
}

fn addresses(list: &[Recipient]) -> Vec<String> {
    list.iter().map(|r| r.address().to_string()).collect()
}

#[test]
fn l_organisateur_envoie_invitation_annulation_et_refus_de_proposition() {
    for method in [
        Method::Publish,
        Method::Request,
        Method::Add,
        Method::Cancel,
        Method::DeclineCounter,
    ] {
        assert_eq!(sender_role(method), ItipRole::Organizer, "{method:?}");
    }
    for method in [Method::Reply, Method::Counter, Method::Refresh] {
        assert_eq!(sender_role(method), ItipRole::Attendee, "{method:?}");
    }
}

#[test]
fn invitation_aux_participants_hors_l_expediteur() {
    let mut input = meeting();
    // L'organisateur parmi les participants (Google l'y met) : pas
    // destinataire de sa propre invitation ; doublon écarté.
    input
        .attendees
        .push(attendee("ALICE@example.com", PartStat::Accepted));
    input
        .attendees
        .push(attendee("Carol@Example.net", PartStat::NeedsAction));
    let object = object(input);
    let to = itip_recipients(Method::Request, &object, &address("alice@example.com"));
    assert_eq!(addresses(&to), ["bob@example.org", "carol@example.net"]);
    assert_eq!(to[0].name(), "Bob");
}

#[test]
fn reponse_et_contre_proposition_a_l_organisateur() {
    let object = object(meeting());
    for method in [Method::Reply, Method::Counter] {
        let to = itip_recipients(method, &object, &address("bob@example.org"));
        assert_eq!(addresses(&to), ["alice@example.com"]);
        assert_eq!(to[0].name(), "Alice");
    }
}

#[test]
fn message_valide_de_l_organisateur() {
    let object = object(meeting());
    let to = itip_recipients(Method::Request, &object, &address("alice@example.com"));
    let mail = ItipMail::new(
        Method::Request,
        &object,
        alice(),
        to,
        "  Invitation : Revue  ",
        "Revue\nlundi 2 juin 2025, 10:00",
    )
    .unwrap();
    assert_eq!(mail.method(), Method::Request);
    assert_eq!(mail.subject(), "Invitation : Revue");
    assert_eq!(mail.text(), "Revue\nlundi 2 juin 2025, 10:00");
    assert_eq!(mail.from(), &alice());
    assert_eq!(
        addresses(mail.to()),
        ["bob@example.org", "carol@example.net"]
    );
    assert_eq!(mail.object().uid(), "revue@norelly");
}

#[test]
fn destinataires_dedoublonnes_sans_l_expediteur() {
    let object = object(meeting());
    let mail = ItipMail::new(
        Method::Request,
        &object,
        alice(),
        vec![
            person("Bob", "bob@example.org"),
            person("", "BOB@example.org"),
            person("Alice", "Alice@Example.com"),
        ],
        "Invitation",
        "",
    )
    .unwrap();
    assert_eq!(addresses(mail.to()), ["bob@example.org"]);
}

#[test]
fn methode_de_l_organisateur_refusee_a_un_autre() {
    let object = object(meeting());
    let bob = person("Bob", "bob@example.org");
    for method in [Method::Request, Method::Cancel, Method::DeclineCounter] {
        assert_eq!(
            ItipMail::new(method, &object, bob.clone(), vec![alice()], "Objet", ""),
            Err(ItipMailError::NotOrganizer),
            "{method:?}"
        );
    }
}

#[test]
fn methode_d_un_participant_refusee_a_un_inconnu() {
    let object = object(meeting());
    let eve = person("Eve", "eve@example.com");
    assert_eq!(
        ItipMail::new(Method::Reply, &object, eve, vec![alice()], "Objet", ""),
        Err(ItipMailError::NotAttendee)
    );
    // Bob répond à Alice : accepté.
    let bob = person("Bob", "bob@example.org");
    let reply = ItipMail::new(Method::Reply, &object, bob, vec![alice()], "Objet", "").unwrap();
    assert_eq!(addresses(reply.to()), ["alice@example.com"]);
}

#[test]
fn destinataire_hors_de_l_evenement_refuse() {
    let object = object(meeting());
    assert_eq!(
        ItipMail::new(
            Method::Request,
            &object,
            alice(),
            vec![person("", "eve@example.com")],
            "Objet",
            ""
        ),
        Err(ItipMailError::UnknownRecipient)
    );
    // La réponse d'un participant ne va qu'à l'organisateur.
    assert_eq!(
        ItipMail::new(
            Method::Reply,
            &object,
            person("Bob", "bob@example.org"),
            vec![person("", "carol@example.net")],
            "Objet",
            ""
        ),
        Err(ItipMailError::UnknownRecipient)
    );
}

#[test]
fn sans_organisateur_ni_destinataire_refuse() {
    let mut input = meeting();
    input.organizer = None;
    assert_eq!(
        ItipMail::new(
            Method::Request,
            &object(input),
            alice(),
            vec![person("", "bob@example.org")],
            "Objet",
            ""
        ),
        Err(ItipMailError::NoOrganizer)
    );
    let object = object(meeting());
    assert_eq!(
        ItipMail::new(Method::Request, &object, alice(), vec![], "Objet", ""),
        Err(ItipMailError::NoRecipient)
    );
    assert_eq!(
        ItipMail::new(
            Method::Request,
            &object,
            alice(),
            vec![alice()],
            "Objet",
            ""
        ),
        Err(ItipMailError::NoRecipient)
    );
}

#[test]
fn trop_de_destinataires_refuse() {
    let mut input = meeting();
    input.attendees = (0..=MAX_RECIPIENTS)
        .map(|i| attendee(&format!("p{i}@example.org"), PartStat::NeedsAction))
        .collect();
    let object = object(input);
    let to = itip_recipients(Method::Request, &object, &address("alice@example.com"));
    assert_eq!(to.len(), MAX_RECIPIENTS + 1);
    assert_eq!(
        ItipMail::new(Method::Request, &object, alice(), to, "Objet", ""),
        Err(ItipMailError::TooManyRecipients)
    );
}

#[test]
fn sujet_sans_saut_de_ligne_et_texte_borne() {
    let object = object(meeting());
    let to = || vec![person("", "bob@example.org")];
    for subject in [
        "Invitation\r\nBcc: eve@example.com".to_owned(),
        "a\u{0}b".to_owned(),
    ] {
        assert_eq!(
            ItipMail::new(Method::Request, &object, alice(), to(), &subject, ""),
            Err(ItipMailError::InvalidSubject)
        );
    }
    assert_eq!(
        ItipMail::new(
            Method::Request,
            &object,
            alice(),
            to(),
            "Objet",
            &"x".repeat(MAX_BODY_BYTES + 1)
        ),
        Err(ItipMailError::BodyTooLarge)
    );
}

#[test]
fn sujet_trop_long_tronque_pour_toute_methode() {
    // Un titre de 1000 caractères dans le sujet : le message part, sujet
    // tronqué à la longueur permise, terminé par « … ».
    let mut input = meeting();
    input.title = "é".repeat(1000);
    let object = object(input.clone());
    let subject = format!("Accepté : {}", input.title);
    let bob = || person("Bob", "bob@example.org");
    let cases = [
        (Method::Request, alice(), bob()),
        (Method::Cancel, alice(), bob()),
        (Method::DeclineCounter, alice(), bob()),
        (Method::Reply, bob(), person("", "alice@example.com")),
        (Method::Counter, bob(), person("", "alice@example.com")),
    ];
    for (method, from, to) in cases {
        let mail = ItipMail::new(method, &object, from, vec![to], &subject, "")
            .unwrap_or_else(|e| panic!("{method:?} : {e}"));
        assert_eq!(
            mail.subject().chars().count(),
            MAX_SUBJECT_CHARS,
            "{method:?}"
        );
        assert!(mail.subject().starts_with("Accepté : éé"), "{method:?}");
        assert!(mail.subject().ends_with('…'), "{method:?}");
    }
    // À la limite exacte, le sujet est gardé tel quel.
    let exact = "x".repeat(MAX_SUBJECT_CHARS);
    let mail = ItipMail::new(Method::Request, &object, alice(), vec![bob()], &exact, "").unwrap();
    assert_eq!(mail.subject(), exact);
}

#[test]
fn objet_partage_sans_marques_du_poste_ni_rappels() {
    let mut input = meeting();
    input.mail_link = Some(MailLink::new(AccountId::new(1).unwrap(), "a@b.example").unwrap());
    input.invitation = Some(ReceivedInvitation::default());
    input.reminders = vec![
        Reminder::new(ReminderTrigger::Relative {
            anchor: ReminderAnchor::Start,
            offset_seconds: -600,
        })
        .unwrap(),
    ];
    let object = object(input);
    let shared = shared_object(&object);
    let master = shared.master().unwrap().input();
    assert_eq!(master.mail_link, None);
    assert_eq!(master.invitation, None);
    assert!(master.reminders.is_empty());
    assert_eq!(master.title, "Revue");
    assert_eq!(master.attendees.len(), 2);

    let to = itip_recipients(Method::Request, &object, &address("alice@example.com"));
    let mail = ItipMail::new(Method::Request, &object, alice(), to, "Objet", "").unwrap();
    assert_eq!(mail.object(), &shared);
}

#[test]
fn nouvel_evenement_invite_tous_les_participants() {
    let after = object(meeting());
    assert_eq!(
        addresses(&invited_attendees(None, &after)),
        ["bob@example.org", "carol@example.net"]
    );
}

#[test]
fn modification_invite_seulement_les_participants_ajoutes() {
    let before = object(meeting());
    let mut input = meeting();
    input
        .attendees
        .push(attendee("dave@example.org", PartStat::NeedsAction));
    input
        .attendees
        .push(attendee("BOB@example.org", PartStat::NeedsAction));
    let after = object(input);
    assert_eq!(
        addresses(&invited_attendees(Some(&before), &after)),
        ["dave@example.org"]
    );
    assert!(invited_attendees(Some(&before), &before).is_empty());
}

#[test]
fn organiser_une_reunion() {
    let (organizer, attendees) = organize(
        None,
        &[],
        DraftParticipants {
            organizer: alice(),
            attendees: vec![
                person("Bob", "bob@example.org"),
                person("", "Bob@Example.org"),
                person("Moi", "ALICE@example.com"),
                person("", "carol@example.net"),
            ],
        },
    )
    .unwrap();
    let organizer = organizer.unwrap();
    assert_eq!(organizer.address, address("alice@example.com"));
    assert_eq!(organizer.name, "Alice");
    let people: Vec<_> = attendees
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
                "bob@example.org".to_owned(),
                "Bob",
                AttendeeRole::Required,
                PartStat::NeedsAction,
                true
            ),
            (
                "carol@example.net".to_owned(),
                "",
                AttendeeRole::Required,
                PartStat::NeedsAction,
                true
            ),
        ]
    );
}

#[test]
fn reorganiser_garde_les_reponses_recues() {
    let input = meeting();
    let (_, attendees) = organize(
        input.organizer.as_ref(),
        &input.attendees,
        DraftParticipants {
            organizer: alice(),
            attendees: vec![
                person("Bob", "BOB@example.org"),
                person("", "dave@example.org"),
            ],
        },
    )
    .unwrap();
    // Bob garde sa réponse ; Carol est retirée ; Dave est invité.
    let people: Vec<_> = attendees
        .iter()
        .map(|a| (a.address.to_string(), a.partstat))
        .collect();
    assert_eq!(
        people,
        [
            ("bob@example.org".to_owned(), PartStat::Accepted),
            ("dave@example.org".to_owned(), PartStat::NeedsAction),
        ]
    );
}

#[test]
fn sans_invite_l_evenement_n_est_plus_une_reunion() {
    let input = meeting();
    assert_eq!(
        organize(
            input.organizer.as_ref(),
            &input.attendees,
            DraftParticipants {
                organizer: alice(),
                attendees: vec![],
            },
        ),
        Ok((None, vec![]))
    );
}

#[test]
fn reunion_d_un_autre_organisateur_non_modifiable() {
    let input = meeting();
    assert_eq!(
        organize(
            input.organizer.as_ref(),
            &input.attendees,
            DraftParticipants {
                organizer: person("Bob", "bob@example.org"),
                attendees: vec![person("", "dave@example.org")],
            },
        ),
        Err(OrganizeError::NotOrganizer)
    );
}

#[test]
fn trop_de_participants_refuse() {
    let attendees = (0..=MAX_ATTENDEES)
        .map(|i| person("", &format!("p{i}@example.org")))
        .collect();
    assert_eq!(
        organize(
            None,
            &[],
            DraftParticipants {
                organizer: alice(),
                attendees,
            },
        ),
        Err(OrganizeError::TooManyAttendees)
    );
}

#[test]
fn noms_saisis_sans_guillemet_ni_circonflexe() {
    let (organizer, attendees) = organize(
        None,
        &[],
        DraftParticipants {
            organizer: person("Alice \"Ali\" ^Martin", "alice@example.com"),
            attendees: vec![person(
                "Bob\";PARTSTAT=ACCEPTED;X-EVIL=1",
                "bob@example.org",
            )],
        },
    )
    .unwrap();
    assert_eq!(organizer.unwrap().name, "Alice Ali Martin");
    assert_eq!(attendees[0].name, "Bob;PARTSTAT=ACCEPTED;X-EVIL=1");
}
