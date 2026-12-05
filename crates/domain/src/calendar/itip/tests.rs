#![allow(clippy::unwrap_used)]

use super::*;
use crate::account::AccountId;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventEnd, EventField, EventInput, Transparency};
use crate::calendar::time::DateTime;
use crate::mailbox::MailboxRole;

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn attendee(raw: &str, partstat: PartStat) -> Attendee {
    let mut attendee = Attendee::new(address(raw));
    attendee.partstat = partstat;
    attendee
}

fn meeting(uid: &str) -> EventInput {
    let mut input = EventInput::new(uid, paris(wall(day(2025, 6, 2), 10, 0)));
    input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
    input.title = "Revue".to_owned();
    input.organizer = Some(Organizer::new(address("alice@example.com")));
    input.attendees = vec![
        attendee("alice@example.com", PartStat::Accepted),
        attendee("Bob@Example.org", PartStat::NeedsAction),
    ];
    input
}

fn event(input: EventInput) -> Event {
    Event::new(input, &ZoneTable).unwrap()
}

fn request(input: EventInput) -> ItipMessage {
    ItipMessage::new(DecodedCalendar {
        tasks: Default::default(),
        method: Some(Method::Request),
        objects: vec![CalendarObject::single(event(input)).unwrap()],
        skipped: 0,
    })
    .unwrap()
}

fn from(raw: &str) -> Vec<Correspondent> {
    vec![Correspondent::new("Alice", raw)]
}

fn reception<'a>(own: &'a [EmailAddress], link: Option<&'a MailLink>) -> Reception<'a> {
    Reception {
        own,
        link,
        mailbox: MailboxRole::Inbox,
        organizer: OrganizerCheck::Unverified,
        history: &[],
    }
}

fn instant(local: DateTime) -> Instant {
    Instant::from_utc(local)
}

fn slot(start_hour: u8, end_hour: u8) -> Slot {
    Slot {
        start: instant(wall(day(2025, 6, 2), start_hour, 0)),
        end: instant(wall(day(2025, 6, 2), end_hour, 0)),
    }
}

#[test]
fn methode_lue_sans_casse_et_reecrite() {
    for method in Method::ALL {
        assert_eq!(Method::parse(method.as_str()), Some(method));
    }
    assert_eq!(Method::parse(" request "), Some(Method::Request));
    assert_eq!(
        Method::parse("declinecounter"),
        Some(Method::DeclineCounter)
    );
    assert_eq!(Method::parse("X-NOUVEAU"), None);
}

#[test]
fn reponse_inconnue_vaut_en_attente() {
    for partstat in PartStat::ALL {
        assert_eq!(PartStat::parse(partstat.as_str()), partstat);
    }
    assert_eq!(PartStat::parse("accepted"), PartStat::Accepted);
    assert_eq!(PartStat::parse("IN-PROCESS"), PartStat::NeedsAction);
    assert_eq!(PartStat::parse("X-PEUT-ETRE"), PartStat::NeedsAction);
}

#[test]
fn role_inconnu_vaut_requis_et_statut_inconnu_absent() {
    for role in AttendeeRole::ALL {
        assert_eq!(AttendeeRole::parse(role.as_str()), role);
    }
    assert_eq!(AttendeeRole::parse("X-SPECTATEUR"), AttendeeRole::Required);
    for status in EventStatus::ALL {
        assert_eq!(EventStatus::parse(status.as_str()), Some(status));
    }
    assert_eq!(
        EventStatus::parse("cancelled"),
        Some(EventStatus::Cancelled)
    );
    assert_eq!(EventStatus::parse("NEEDS-ACTION"), None);
}

#[test]
fn parametres_inconnus_bornes() {
    assert!(ParticipantParams::new("x".repeat(MAX_PARTICIPANT_PARAMS_BYTES)).is_ok());
    assert_eq!(
        ParticipantParams::new("x".repeat(MAX_PARTICIPANT_PARAMS_BYTES + 1)),
        Err(EventError::OpaqueTooLarge)
    );
}

#[test]
fn utilisateur_reconnu_parmi_les_participants_sans_casse() {
    let input = meeting("u");
    let own = [address("bob@example.org"), address("bob@perso.fr")];
    assert_eq!(
        own_attendee(&input.attendees, &own).map(|a| a.address.to_string()),
        Some("Bob@example.org".to_owned())
    );
    assert!(own_attendee(&input.attendees, &[address("carol@example.org")]).is_none());
    assert!(own_attendee(&input.attendees, &[]).is_none());
}

#[test]
fn organisateur_verifie_d_apres_l_expediteur_authentifie() {
    let organizer = Organizer::new(address("Alice@Example.com"));
    let check = |from: &[Correspondent], auth| check_organizer(Some(&organizer), from, auth);
    assert_eq!(
        check(&from("alice@example.com"), SenderAuth::Pass),
        OrganizerCheck::Authenticated
    );
    assert_eq!(
        check(&from("alice@example.com"), SenderAuth::Unknown),
        OrganizerCheck::Unverified
    );
    assert_eq!(
        check(&from("mallory@example.net"), SenderAuth::Pass),
        OrganizerCheck::Mismatch
    );
    assert_eq!(
        check(&from("alice@example.com"), SenderAuth::Fail),
        OrganizerCheck::Forged
    );
    // Plusieurs expéditeurs, aucun, ou une adresse illisible.
    let two = [
        Correspondent::new("", "alice@example.com"),
        Correspondent::new("", "bob@example.org"),
    ];
    assert_eq!(check(&two, SenderAuth::Pass), OrganizerCheck::Mismatch);
    assert_eq!(check(&[], SenderAuth::Pass), OrganizerCheck::Mismatch);
    assert_eq!(
        check(&from("pas une adresse"), SenderAuth::Pass),
        OrganizerCheck::Mismatch
    );
    // Sans organisateur.
    assert_eq!(
        check_organizer(None, &from("alice@example.com"), SenderAuth::Pass),
        OrganizerCheck::Mismatch
    );
    assert!(OrganizerCheck::Mismatch.warns());
    assert!(OrganizerCheck::Forged.warns());
    assert!(!OrganizerCheck::Authenticated.warns());
    assert!(!OrganizerCheck::Unverified.warns());
}

#[test]
fn message_itip_d_un_seul_objet_avec_methode() {
    let one = CalendarObject::single(event(meeting("u"))).unwrap();
    let other = CalendarObject::single(event(meeting("v"))).unwrap();
    let decoded = |method, objects| DecodedCalendar {
        tasks: Default::default(),
        method,
        objects,
        skipped: 0,
    };
    assert_eq!(
        ItipMessage::new(decoded(None, vec![one.clone()])),
        Err(ItipError::NoMethod)
    );
    assert_eq!(
        ItipMessage::new(decoded(Some(Method::Request), vec![])),
        Err(ItipError::NoEvent)
    );
    assert_eq!(
        ItipMessage::new(decoded(Some(Method::Request), vec![one.clone(), other])),
        Err(ItipError::SeveralEvents)
    );
    let message = ItipMessage::new(decoded(Some(Method::Cancel), vec![one.clone()])).unwrap();
    assert_eq!(message.method(), Method::Cancel);
    assert_eq!(message.uid(), "u");
    assert_eq!(message.main_event().map(Event::uid), Some("u"));
    assert_eq!(message.into_object(), one);
}

#[test]
fn invitation_brute_bornee() {
    assert!(RawInvitation::new(Method::Request, "u", vec![b'x'; MAX_INVITATION_BYTES]).is_ok());
    assert_eq!(
        RawInvitation::new(Method::Request, "u", vec![b'x'; MAX_INVITATION_BYTES + 1]),
        Err(RawInvitationError::TooLarge)
    );
    assert_eq!(
        RawInvitation::new(Method::Request, " ", Vec::new()),
        Err(RawInvitationError::InvalidUid)
    );
    let raw = RawInvitation::new(Method::Reply, "u", b"BEGIN".to_vec()).unwrap();
    assert_eq!(
        (raw.method(), raw.uid(), raw.icalendar()),
        (Method::Reply, "u", &b"BEGIN"[..])
    );
}

#[test]
fn requete_nouvelle_ajoutee_en_attente_et_liee_au_mail() {
    let link = MailLink::new(AccountId::new(1).unwrap(), "<inv@example.com>").unwrap();
    let own = [address("bob@example.org")];
    let InvitationEffect::Add(object) =
        effect_of(&request(meeting("u")), None, &reception(&own, Some(&link)))
    else {
        panic!("invitation non ajoutée");
    };
    let added = object.master().unwrap();
    assert_eq!(
        added
            .input()
            .invitation
            .as_ref()
            .and_then(|i| i.invited_as.clone()),
        Some(address("Bob@example.org"))
    );
    assert_eq!(added.input().mail_link.as_ref(), Some(&link));
    assert_eq!(added.invitation_state(), Some(PartStat::NeedsAction));
    assert!(added.is_pending_invitation());
}

#[test]
fn invitation_douteuse_pas_ajoutee_d_elle_meme_mais_proposee() {
    let own = [address("bob@example.org")];
    let message = request(meeting("u"));
    for check in [OrganizerCheck::Forged, OrganizerCheck::Mismatch] {
        let reception = Reception {
            organizer: check,
            ..reception(&own, None)
        };
        assert_eq!(
            effect_of(&message, None, &reception),
            InvitationEffect::Nothing,
            "{check:?}"
        );
        assert_eq!(
            updates::review(&message, None, check, &[], &own).proposal,
            updates::Proposal::AddToCalendar,
            "{check:?}"
        );
    }
    let trusted = Reception {
        organizer: OrganizerCheck::Authenticated,
        ..reception(&own, None)
    };
    assert!(matches!(
        effect_of(&message, None, &trusted),
        InvitationEffect::Add(_)
    ));
}

#[test]
fn invitation_des_indesirables_corbeille_ou_envoyes_pas_ajoutee() {
    let own = [address("bob@example.org")];
    let message = request(meeting("u"));
    for mailbox in [MailboxRole::Junk, MailboxRole::Trash, MailboxRole::Sent] {
        let reception = Reception {
            mailbox,
            ..reception(&own, None)
        };
        assert_eq!(
            effect_of(&message, None, &reception),
            InvitationEffect::Nothing,
            "{mailbox:?}"
        );
    }
    for mailbox in [
        MailboxRole::Inbox,
        MailboxRole::Archive,
        MailboxRole::All,
        MailboxRole::Flagged,
        MailboxRole::Normal,
    ] {
        let reception = Reception {
            mailbox,
            ..reception(&own, None)
        };
        assert!(
            matches!(
                effect_of(&message, None, &reception),
                InvitationEffect::Add(_)
            ),
            "{mailbox:?}"
        );
    }
}

#[test]
fn invite_par_une_liste_reste_en_attente() {
    let InvitationEffect::Add(object) = effect_of(
        &request(meeting("u")),
        None,
        &reception(&[address("carol@example.org")], None),
    ) else {
        panic!("invitation non ajoutée");
    };
    let added = object.master().unwrap();
    assert_eq!(
        added.input().invitation,
        Some(ReceivedInvitation::default())
    );
    assert!(added.is_pending_invitation());
}

#[test]
fn requete_deja_connue_ou_autre_methode_sans_effet() {
    let existing = CalendarObject::single(event(meeting("u"))).unwrap();
    let own = [address("bob@example.org")];
    assert_eq!(
        effect_of(
            &request(meeting("u")),
            Some(&existing),
            &reception(&own, None)
        ),
        InvitationEffect::Nothing
    );
    let cancel = ItipMessage::new(DecodedCalendar {
        tasks: Default::default(),
        method: Some(Method::Cancel),
        objects: vec![existing.clone()],
        skipped: 0,
    })
    .unwrap();
    assert_eq!(
        effect_of(&cancel, None, &reception(&own, None)),
        InvitationEffect::Nothing
    );
}

#[test]
fn etat_d_invitation_suit_la_reponse_de_l_utilisateur() {
    let plain = event(meeting("u"));
    assert_eq!(plain.invitation_state(), None);
    assert!(!plain.is_pending_invitation());

    let mut input = meeting("u");
    input.attendees[1].partstat = PartStat::Accepted;
    let received = event(input).received(
        ReceivedInvitation::new(Some(address("bob@example.org"))),
        None,
    );
    assert_eq!(received.invitation_state(), Some(PartStat::Accepted));
    assert!(!received.is_pending_invitation());
}

#[test]
fn adresse_d_invitation_hors_participants_oubliee_ou_refusee() {
    let received = event(meeting("u")).received(
        ReceivedInvitation::new(Some(address("eve@example.org"))),
        None,
    );
    assert_eq!(
        received.input().invitation,
        Some(ReceivedInvitation::default())
    );

    let mut input = meeting("u");
    input.invitation = Some(ReceivedInvitation::new(Some(address("eve@example.org"))));
    assert_eq!(
        Event::new(input, &ZoneTable),
        Err(EventError::UnknownInvitee)
    );
}

#[test]
fn marques_propres_au_poste_retirees_avant_partage() {
    let link = MailLink::new(AccountId::new(1).unwrap(), "<inv@example.com>").unwrap();
    let plain = CalendarObject::single(event(meeting("u"))).unwrap();
    let marked = CalendarObject::single(event(meeting("u")).received(
        ReceivedInvitation::new(Some(address("bob@example.org"))),
        Some(link),
    ))
    .unwrap();
    assert_ne!(marked, plain);
    assert_eq!(without_local_marks(&marked), plain);
}

#[test]
fn participants_bornes_et_noms_d_une_ligne() {
    let mut input = meeting("u");
    input.attendees = (0..=MAX_ATTENDEES)
        .map(|i| attendee(&format!("p{i}@example.org"), PartStat::NeedsAction))
        .collect();
    assert_eq!(
        Event::new(input, &ZoneTable),
        Err(EventError::TooManyAttendees)
    );

    let mut input = meeting("u");
    input.attendees[0].name = "Alice\nMartin".to_owned();
    assert_eq!(
        Event::new(input, &ZoneTable),
        Err(EventError::InvalidCharacter(EventField::ParticipantName))
    );
    let mut input = meeting("u");
    input.organizer.as_mut().unwrap().name = "x".repeat(MAX_PARTICIPANT_NAME_CHARS + 1);
    assert_eq!(
        Event::new(input, &ZoneTable),
        Err(EventError::TooLong(EventField::ParticipantName))
    );
}

#[test]
fn creneaux_qui_se_recoupent() {
    assert!(slot(10, 11).overlaps(slot(10, 12)));
    assert!(slot(10, 12).overlaps(slot(11, 11)));
    assert!(!slot(10, 11).overlaps(slot(11, 12)));
    assert!(!slot(11, 12).overlaps(slot(10, 11)));
    assert!(!slot(10, 10).overlaps(slot(10, 11)));
    assert!(slot(10, 10).overlaps(slot(9, 11)));
}

#[test]
fn conflit_avec_un_evenement_qui_occupe_le_creneau() {
    let invited = slot(10, 11);
    let other = event(meeting("autre"));
    assert!(conflicts("u", invited, &other, slot(10, 11)));
    assert!(!conflicts("u", invited, &other, slot(11, 12)));
    // Le même événement (déjà dans l'agenda) n'est pas un conflit.
    assert!(!conflicts("autre", invited, &other, slot(10, 11)));

    let mut free = meeting("libre");
    free.transparency = Transparency::Free;
    assert!(!conflicts("u", invited, &event(free), slot(10, 11)));

    let mut cancelled = meeting("annule");
    cancelled.status = Some(EventStatus::Cancelled);
    assert!(!conflicts("u", invited, &event(cancelled), slot(10, 11)));

    let mut declined = meeting("refuse");
    declined.attendees[1].partstat = PartStat::Declined;
    let declined = event(declined).received(
        ReceivedInvitation::new(Some(address("bob@example.org"))),
        None,
    );
    assert!(!conflicts("u", invited, &declined, slot(10, 11)));
}

#[test]
fn nom_affiche_d_un_participant_qui_imite_une_adresse_ecarte() {
    // Nom reçu (`CN`) qui ferait passer `pirate@x` pour Alice.
    assert_eq!(shown_participant_name("Alice <alice@entreprise.fr>"), "");
    assert_eq!(shown_participant_name("alice@entreprise.fr"), "");
    // Contrôle bidirectionnel : retiré, le nom visible reste.
    assert_eq!(
        shown_participant_name("Alice \u{202E}nitraM"),
        "Alice nitraM"
    );
    // Retiré, il laisse un nom de domaine : écarté aussi.
    assert_eq!(shown_participant_name("Alice \u{202E}rf.esirpertne"), "");
    assert_eq!(shown_participant_name("\u{202E}\u{200B}"), "");
    assert_eq!(shown_participant_name(" Alice Martin "), "Alice Martin");
}

#[test]
fn nom_affiche_d_un_participant_qui_nomme_un_domaine_ecarte() {
    // Affiché seul (carte, fiche, dialogue), ce nom ferait passer
    // `pirate@x.example` pour la banque : l'adresse s'affiche à sa place.
    assert_eq!(shown_participant_name("Service securite.banque.fr"), "");
    assert_eq!(shown_participant_name("Paypal\u{22C5}com"), "");
    // Initiales et abréviations ne sont pas des domaines.
    assert_eq!(shown_participant_name("Dr. Martin"), "Dr. Martin");
    assert_eq!(shown_participant_name("J.R.R. Tolkien"), "J.R.R. Tolkien");
}

#[test]
fn nom_affiche_d_un_participant_garde_ses_liants_et_ses_variantes() {
    // Antiliant persan et émoji composé : intacts.
    let persian = "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}";
    assert_eq!(shown_participant_name(persian), persian);
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    assert_eq!(shown_participant_name(family), family);
    assert_eq!(
        shown_participant_name("Anne \u{2764}\u{FE0F}"),
        "Anne \u{2764}\u{FE0F}"
    );
    // Liant isolé, invisibles et sélecteur seul : retirés ; un nom qui ne
    // garde rien de visible est vide.
    assert_eq!(shown_participant_name("\u{200D}Anne\u{3164}"), "Anne");
    assert_eq!(shown_participant_name(" \u{FE0F}\u{200D}"), "");
    // Caractère de contrôle : une espace, pas une soudure des mots.
    assert_eq!(shown_participant_name("Anne\u{0007}Martin"), "Anne Martin");
}

#[test]
fn nom_affiche_d_un_participant_liant_ou_selecteur_ne_masque_ni_adresse_ni_domaine() {
    assert_eq!(shown_participant_name("alice\u{200D}@entreprise.fr"), "");
    assert_eq!(shown_participant_name("banque\u{200D}.fr"), "");
    assert_eq!(shown_participant_name("Banque.f\u{FE0F}r"), "");
    assert_eq!(shown_participant_name("support a\u{200D}t banque.fr"), "");
}

#[test]
fn nom_affiche_d_un_participant_fait_de_marques_combinantes_seules_vide() {
    assert_eq!(shown_participant_name("\u{0301}"), "");
    assert_eq!(shown_participant_name(" \u{0301}\u{0308} "), "");
    // Marques attachées à une lettre : le nom reste intact.
    assert_eq!(shown_participant_name("Zoë"), "Zoë");
    assert_eq!(shown_participant_name("Zoe\u{0308}"), "Zoe\u{0308}");
    assert_eq!(shown_participant_name("Hồ Chí Minh"), "Hồ Chí Minh");
}

#[test]
fn nom_de_participant_sans_guillemet_ni_circonflexe() {
    assert_eq!(
        participant_name("  Bob\";PARTSTAT=ACCEPTED:mailto:evil@example.com "),
        "Bob;PARTSTAT=ACCEPTED:mailto:evil@example.com"
    );
    assert_eq!(
        participant_name("Jean \"JJ\" ^Dupont\u{202E}"),
        "Jean JJ Dupont"
    );
    assert_eq!(participant_name("\"\""), "");
    // Un nom qui garderait un guillemet ou un circonflexe est refusé.
    for name in ["Bob\"", "Bob^n"] {
        let mut input = meeting("u");
        input.attendees[1].name = name.to_owned();
        assert_eq!(
            Event::new(input, &ZoneTable),
            Err(EventError::InvalidCharacter(EventField::ParticipantName))
        );
        let mut input = meeting("u");
        input.organizer.as_mut().unwrap().name = name.to_owned();
        assert_eq!(
            Event::new(input, &ZoneTable),
            Err(EventError::InvalidCharacter(EventField::ParticipantName))
        );
    }
}
