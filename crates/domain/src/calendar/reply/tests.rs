#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{Event, EventEnd, EventInput};
use crate::calendar::itip::updates::{Proposal, Standing};
use crate::calendar::itip::{Attendee, Organizer, OrganizerCheck, ReceivedInvitation};
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};

const UID: &str = "revue@norelly";

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn attendee(raw: &str, partstat: PartStat) -> Attendee {
    let mut attendee = Attendee::new(address(raw));
    attendee.partstat = partstat;
    attendee.rsvp = true;
    attendee
}

/// Réunion organisée par Alice, avec Bob (l'utilisateur) et Carol.
fn meeting() -> EventInput {
    let mut input = EventInput::new(UID, paris(wall(day(2025, 6, 2), 10, 0)));
    input.sequence = 2;
    input.end = Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))));
    input.title = "Revue".to_owned();
    let mut organizer = Organizer::new(address("alice@example.com"));
    organizer.name = "Alice".to_owned();
    input.organizer = Some(organizer);
    input.attendees = vec![
        attendee("alice@example.com", PartStat::Accepted),
        attendee("Bob@Example.org", PartStat::NeedsAction),
        attendee("carol@example.net", PartStat::Tentative),
    ];
    input
}

fn received(input: EventInput, invited_as: Option<&str>) -> Event {
    Event::new(input, &ZoneTable)
        .unwrap()
        .received(ReceivedInvitation::new(invited_as.map(address)), None)
}

/// Invitation reçue par Bob : la réunion seule.
fn invitation() -> CalendarObject {
    CalendarObject::single(received(meeting(), Some("bob@example.org"))).unwrap()
}

/// Invitation reçue par Bob : une série hebdomadaire et une occurrence
/// déplacée, plus une occurrence où Bob n'est pas convié.
fn series() -> CalendarObject {
    let mut master = meeting();
    master.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    let mut moved = meeting();
    moved.recurrence_id = Some(paris(wall(day(2025, 6, 9), 10, 0)));
    moved.start = paris(wall(day(2025, 6, 10), 14, 0));
    moved.end = Some(EventEnd::At(paris(wall(day(2025, 6, 10), 15, 0))));
    let mut without_bob = meeting();
    without_bob.recurrence_id = Some(paris(wall(day(2025, 6, 16), 10, 0)));
    without_bob
        .attendees
        .retain(|a| !a.address.to_string().starts_with("Bob"));
    CalendarObject::new(
        Some(received(master, Some("bob@example.org"))),
        vec![
            received(moved, Some("bob@example.org")),
            received(without_bob, None),
        ],
    )
    .unwrap()
}

fn partstat_of(event: &Event, raw: &str) -> Option<PartStat> {
    event
        .input()
        .attendees
        .iter()
        .find(|a| a.address.to_string().eq_ignore_ascii_case(raw))
        .map(|a| a.partstat)
}

#[test]
fn reponses_et_leur_partstat() {
    assert_eq!(Response::Accept.partstat(), PartStat::Accepted);
    assert_eq!(Response::Tentative.partstat(), PartStat::Tentative);
    assert_eq!(Response::Decline.partstat(), PartStat::Declined);
}

#[test]
fn commentaire_borne_sans_caractere_de_controle() {
    assert_eq!(
        ReplyComment::new("  Je serai en retard.\nDésolé.\t ")
            .unwrap()
            .as_str(),
        "Je serai en retard.\nDésolé."
    );
    assert!(ReplyComment::new("   ").unwrap().is_empty());
    assert_eq!(
        ReplyComment::new(&"é".repeat(MAX_REPLY_COMMENT_CHARS))
            .unwrap()
            .as_str()
            .chars()
            .count(),
        MAX_REPLY_COMMENT_CHARS
    );
    assert_eq!(
        ReplyComment::new(&"é".repeat(MAX_REPLY_COMMENT_CHARS + 1)),
        Err(ReplyError::InvalidComment)
    );
    for hostile in ["a\rb", "a\u{0}b", "a\u{1b}[31mb", "a\u{202e}b"] {
        assert_eq!(
            ReplyComment::new(hostile),
            Err(ReplyError::InvalidComment),
            "{hostile:?}"
        );
    }
}

#[test]
fn adresse_d_invitation_de_l_utilisateur() {
    assert_eq!(
        invited_as(&invitation()).map(ToString::to_string),
        Some("Bob@example.org".to_owned())
    );
    // Événement créé à la main, ou invitation reçue sans y figurer.
    let own = CalendarObject::single(Event::new(meeting(), &ZoneTable).unwrap()).unwrap();
    assert_eq!(invited_as(&own), None);
    let list = CalendarObject::single(received(meeting(), None)).unwrap();
    assert_eq!(invited_as(&list), None);
}

#[test]
fn repondre_change_la_reponse_de_l_utilisateur_seulement() {
    let answered = answer(&invitation(), Response::Accept).unwrap();
    let event = answered.master().unwrap();
    assert_eq!(event.invitation_state(), Some(PartStat::Accepted));
    assert!(!event.is_pending_invitation());
    assert_eq!(
        partstat_of(event, "carol@example.net"),
        Some(PartStat::Tentative)
    );
    assert_eq!(
        partstat_of(event, "alice@example.com"),
        Some(PartStat::Accepted)
    );
    // L'organisateur seul fait avancer la SEQUENCE.
    assert_eq!(event.input().sequence, 2);
    assert_eq!(event.input().title, "Revue");

    // La réponse se change.
    let changed = answer(&answered, Response::Tentative).unwrap();
    assert_eq!(
        changed.master().unwrap().invitation_state(),
        Some(PartStat::Tentative)
    );
}

#[test]
fn repondre_a_une_serie_et_a_ses_occurrences_modifiees() {
    let answered = answer(&series(), Response::Tentative).unwrap();
    assert_eq!(
        answered.master().unwrap().invitation_state(),
        Some(PartStat::Tentative)
    );
    assert_eq!(
        partstat_of(&answered.overrides()[0], "bob@example.org"),
        Some(PartStat::Tentative)
    );
    // Occurrence où l'utilisateur n'est pas convié : inchangée.
    assert_eq!(answered.overrides()[1], series().overrides()[1]);
}

#[test]
fn seul_un_invite_repond() {
    let own = CalendarObject::single(Event::new(meeting(), &ZoneTable).unwrap()).unwrap();
    assert_eq!(answer(&own, Response::Accept), Err(ReplyError::NotInvited));
    let list = CalendarObject::single(received(meeting(), None)).unwrap();
    assert_eq!(
        answer(&list, Response::Decline),
        Err(ReplyError::NotInvited)
    );
}

#[test]
fn reponse_gardee_avec_le_message() {
    for response in Response::ALL {
        assert_eq!(Response::parse(response.as_str()), Some(response));
    }
    assert_eq!(Response::Decline.as_str(), "declined");
    assert_eq!(Response::parse("inconnue"), None);
}

#[test]
fn reponse_de_l_utilisateur_sur_la_carte() {
    let bob = [address("bob@example.org")];
    let partstat = |in_calendar: Option<&CalendarObject>, recorded: Option<Response>| {
        own_response(&invitation(), in_calendar, recorded, &bob).map(|a| a.partstat)
    };
    // Celle de l'invitation, sans réponse.
    assert_eq!(partstat(None, None), Some(PartStat::NeedsAction));
    // Refusée : l'événement a quitté l'agenda, la réponse gardée avec le
    // message reste affichée.
    assert_eq!(
        partstat(None, Some(Response::Decline)),
        Some(PartStat::Declined)
    );
    // Dans l'agenda : celle qui y est enregistrée.
    let accepted = answer(&invitation(), Response::Accept).unwrap();
    assert_eq!(
        partstat(Some(&accepted), Some(Response::Decline)),
        Some(PartStat::Accepted)
    );
    // Pas parmi les participants.
    assert_eq!(
        own_response(
            &invitation(),
            None,
            Some(Response::Accept),
            &[address("dave@example.com")]
        ),
        None
    );
}

#[test]
fn pas_de_reponse_a_une_mise_a_jour_non_appliquee() {
    let object = CalendarObject::single(Event::new(meeting(), &ZoneTable).unwrap()).unwrap();
    let bob = [address("bob@example.org")];
    for standing in [Standing::Absent, Standing::Current, Standing::Outdated] {
        assert!(
            respondable(Method::Request, &object, &bob, standing),
            "{standing:?}"
        );
        assert!(!responses_withheld(
            Method::Request,
            &object,
            &bob,
            standing
        ));
    }
    // Plus récente que l'agenda sans venir de l'organisateur connu : la
    // réponse s'appliquerait à la version de l'agenda, pas à celle
    // montrée ; elle est retenue.
    assert!(!respondable(
        Method::Request,
        &object,
        &bob,
        Standing::NotApplied
    ));
    assert!(responses_withheld(
        Method::Request,
        &object,
        &bob,
        Standing::NotApplied
    ));
    // Sans invitation à laquelle répondre, rien n'est retenu.
    assert!(!responses_withheld(
        Method::Cancel,
        &object,
        &bob,
        Standing::NotApplied
    ));
}

#[test]
fn destinataire_de_la_reponse_et_envoi_par_defaut() {
    let answered = answer(&invitation(), Response::Accept).unwrap();
    let mail = reply_mail(&answered, "Bob", "s", "t", &ReplyComment::default()).unwrap();
    assert_eq!(
        reply_to(&answered).map(ToString::to_string),
        Some(mail.to()[0].address().to_string())
    );
    let mut input = meeting();
    input.organizer = None;
    let orphan = CalendarObject::single(received(input, Some("bob@example.org"))).unwrap();
    assert_eq!(reply_to(&orphan), None);
    // Invitation douteuse : l'organisateur n'est prévenu que si
    // l'utilisateur le décide.
    assert!(notify_by_default(OrganizerCheck::Authenticated));
    assert!(notify_by_default(OrganizerCheck::Unverified));
    assert!(!notify_by_default(OrganizerCheck::Mismatch));
    assert!(!notify_by_default(OrganizerCheck::Forged));
}

#[test]
fn objet_de_la_reponse_avec_l_utilisateur_seul() {
    let answered = answer(&series(), Response::Accept).unwrap();
    let reply = reply_object(&answered, &ReplyComment::default()).unwrap();
    let master = reply.master().unwrap();
    assert_eq!(master.input().attendees.len(), 1);
    assert_eq!(
        master.input().attendees[0].address.to_string(),
        "Bob@example.org"
    );
    assert_eq!(master.input().attendees[0].partstat, PartStat::Accepted);
    assert_eq!(
        master
            .input()
            .organizer
            .as_ref()
            .map(|o| o.address.to_string()),
        Some("alice@example.com".to_owned())
    );
    assert_eq!(master.input().sequence, 2);
    // L'occurrence déplacée répond aussi ; celle où l'utilisateur n'est
    // pas convié n'est pas dans la réponse.
    assert_eq!(reply.overrides().len(), 1);
    assert_eq!(
        reply.overrides()[0].recurrence_id(),
        answered.overrides()[0].recurrence_id()
    );
    assert_eq!(reply.overrides()[0].input().attendees.len(), 1);

    let own = CalendarObject::single(Event::new(meeting(), &ZoneTable).unwrap()).unwrap();
    assert_eq!(
        reply_object(&own, &ReplyComment::default()),
        Err(ReplyError::NotInvited)
    );
}

#[test]
fn message_de_reponse_a_l_organisateur() {
    let answered = answer(&invitation(), Response::Decline).unwrap();
    let comment = ReplyComment::new("Je suis en congés.").unwrap();
    let mail = reply_mail(
        &answered,
        "Bob Durand",
        "Refusé : Revue",
        "Bob Durand a refusé l'invitation.",
        &comment,
    )
    .unwrap();
    assert_eq!(mail.method(), Method::Reply);
    assert_eq!(mail.from().address().to_string(), "Bob@example.org");
    assert_eq!(mail.from().name(), "Bob Durand");
    assert_eq!(
        mail.to()
            .iter()
            .map(|r| r.address().to_string())
            .collect::<Vec<_>>(),
        ["alice@example.com"]
    );
    assert_eq!(mail.subject(), "Refusé : Revue");
    // Le texte lisible est celui de l'interface ; le commentaire part en
    // COMMENT de l'événement (RFC 5546 § 3.2.3).
    assert_eq!(mail.text(), "Bob Durand a refusé l'invitation.");
    let event = mail.object().master().unwrap();
    assert_eq!(event.input().comment, "Je suis en congés.");
    assert_eq!(event.input().attendees.len(), 1);
    assert_eq!(event.input().attendees[0].partstat, PartStat::Declined);
    // Objet partagé : ni marque du poste.
    assert_eq!(event.input().invitation, None);

    // Sans commentaire : celui de l'organisateur n'est pas renvoyé.
    let mut input = meeting();
    input.comment = "Ordre du jour joint".to_owned();
    let answered = answer(
        &CalendarObject::single(received(input, Some("bob@example.org"))).unwrap(),
        Response::Decline,
    )
    .unwrap();
    let mail = reply_mail(
        &answered,
        "Bob",
        "Refusé : Revue",
        "Bob a refusé.",
        &ReplyComment::default(),
    )
    .unwrap();
    assert_eq!(mail.text(), "Bob a refusé.");
    assert_eq!(mail.object().master().unwrap().input().comment, "");
}

#[test]
fn pas_de_reponse_sans_invitation_ni_organisateur() {
    let own = CalendarObject::single(Event::new(meeting(), &ZoneTable).unwrap()).unwrap();
    assert_eq!(
        reply_mail(&own, "Bob", "s", "t", &ReplyComment::default()),
        Err(ReplyError::NotInvited)
    );
    let mut input = meeting();
    input.organizer = None;
    let orphan = CalendarObject::single(received(input, Some("bob@example.org"))).unwrap();
    let answered = answer(&orphan, Response::Accept).unwrap();
    assert_eq!(
        reply_mail(&answered, "Bob", "s", "t", &ReplyComment::default()),
        Err(ReplyError::Mail(ItipMailError::NoOrganizer))
    );
}

#[test]
fn on_repond_a_une_demande_ou_l_on_est_invite_par_quelqu_un_d_autre() {
    let object = CalendarObject::single(Event::new(meeting(), &ZoneTable).unwrap()).unwrap();
    let bob = [address("bob@example.org")];
    assert!(can_respond(Method::Request, &object, &bob));
    // Autre méthode qu'une demande.
    for method in [
        Method::Cancel,
        Method::Reply,
        Method::Counter,
        Method::Publish,
    ] {
        assert!(!can_respond(method, &object, &bob), "{method:?}");
    }
    // Pas parmi les participants.
    assert!(!can_respond(
        Method::Request,
        &object,
        &[address("dave@example.com")]
    ));
    // L'organisateur ne se répond pas.
    assert!(!can_respond(
        Method::Request,
        &object,
        &[address("ALICE@example.com")]
    ));
    // Sans organisateur.
    let mut input = meeting();
    input.organizer = None;
    let orphan = CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap();
    assert!(!can_respond(Method::Request, &orphan, &bob));
}

#[test]
fn invitation_refusee_pas_proposee_a_l_ajout() {
    // Refusée depuis ce message : on change d'avis en y répondant, pas
    // en l'ajoutant en attente de réponse.
    assert_eq!(
        proposal_after_response(Proposal::AddToCalendar, Some(Response::Decline)),
        Proposal::Nothing
    );
    for recorded in [None, Some(Response::Accept), Some(Response::Tentative)] {
        assert_eq!(
            proposal_after_response(Proposal::AddToCalendar, recorded),
            Proposal::AddToCalendar,
            "{recorded:?}"
        );
    }
    assert_eq!(
        proposal_after_response(Proposal::RemoveFromCalendar, Some(Response::Decline)),
        Proposal::RemoveFromCalendar
    );
}
