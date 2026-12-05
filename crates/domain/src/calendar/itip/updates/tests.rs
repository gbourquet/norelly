#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::codec::DecodedCalendar;
use crate::calendar::event::EventInput;
use crate::calendar::event::OpaqueProperties;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::itip::{Attendee, InvitationEffect, Organizer, PartStat, effect_of};
use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};
use crate::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
use crate::mailbox::MailboxRole;

const UID: &str = "revue@example.com";

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

fn own() -> [EmailAddress; 1] {
    [address("bob@example.org")]
}

/// Le 2 juin 2025 (lundi) à `hour` heures, à Paris ; `week` semaines
/// plus tard.
fn at(week: u8, hour: u8) -> EventTime {
    paris(wall(day(2025, 6, 2 + 7 * week), hour, 0))
}

fn stamp(seconds: i64) -> Option<Instant> {
    Some(Instant::from_unix_seconds(seconds).unwrap())
}

/// Réunion d'Alice, de 10 h à 11 h, version `sequence` horodatée
/// `stamped`.
fn meeting(sequence: u32, stamped: i64) -> EventInput {
    let mut input = EventInput::new(UID, at(0, 10));
    input.sequence = sequence;
    input.stamp = stamp(stamped);
    input.end = Some(EventEnd::At(at(0, 11)));
    input.title = "Revue".to_owned();
    input.location = "Salle 1".to_owned();
    input.organizer = Some(Organizer::new(address("alice@example.com")));
    let mut alice = Attendee::new(address("alice@example.com"));
    alice.partstat = PartStat::Accepted;
    input.attendees = vec![alice, Attendee::new(address("bob@example.org"))];
    input
}

/// La même réunion, chaque lundi.
fn weekly(sequence: u32, stamped: i64) -> EventInput {
    let mut input = meeting(sequence, stamped);
    input.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    input
}

/// L'occurrence de la semaine `week` de la série, déplacée à 14 h.
fn moved(week: u8, sequence: u32, stamped: i64) -> EventInput {
    let mut input = meeting(sequence, stamped);
    input.start = at(week, 14);
    input.end = Some(EventEnd::At(at(week, 15)));
    input.recurrence_id = Some(at(week, 10));
    input
}

fn event(input: EventInput) -> Event {
    Event::new(input, &ZoneTable).unwrap()
}

fn object(master: Option<EventInput>, overrides: Vec<EventInput>) -> CalendarObject {
    CalendarObject::new(
        master.map(event),
        overrides.into_iter().map(event).collect(),
    )
    .unwrap()
}

fn single(input: EventInput) -> CalendarObject {
    object(Some(input), Vec::new())
}

fn itip(method: Method, object: CalendarObject) -> ItipMessage {
    ItipMessage::new(DecodedCalendar {
        tasks: Default::default(),
        method: Some(method),
        objects: vec![object],
        skipped: 0,
    })
    .unwrap()
}

/// L'objet reçu en premier, tel que l'agenda le garde : marqué reçu, la
/// réponse de Bob `answer`, un rappel ajouté par Bob.
fn in_calendar(object: &CalendarObject, answer: PartStat) -> CalendarObject {
    let keep = |e: &Event| {
        let mut input = e.input().clone();
        input.attendees[1].partstat = answer;
        let mut input = mark(&event(input), &own(), None).input().clone();
        input.reminders = vec![reminder(-900)];
        event(input)
    };
    CalendarObject::new(
        object.master().map(keep),
        object.overrides().iter().map(keep).collect(),
    )
    .unwrap()
}

fn reminder(offset_seconds: i64) -> Reminder {
    Reminder::new(ReminderTrigger::Relative {
        anchor: ReminderAnchor::Start,
        offset_seconds,
    })
    .unwrap()
}

/// Un rappel sonore, que le modèle garde opaque, entre deux propriétés
/// inconnues.
const SENDER_ALARM: &str = "X-A:1\r\nBEGIN:VALARM\r\nACTION:AUDIO\r\n\
TRIGGER:-PT5M\r\nEND:VALARM\r\nX-B:2\r\n";

/// `input` avec les rappels de l'expéditeur : un rappel affiché et un
/// rappel sonore opaque.
fn with_sender_alarms(mut input: EventInput) -> EventInput {
    input.reminders = vec![reminder(-60)];
    input.extra = OpaqueProperties::new(SENDER_ALARM.to_owned()).unwrap();
    input
}

fn reception<'a>(
    own: &'a [EmailAddress],
    organizer: OrganizerCheck,
    history: &'a [ItipMessage],
) -> Reception<'a> {
    Reception {
        own,
        link: None,
        mailbox: MailboxRole::Inbox,
        organizer,
        history,
    }
}

fn replaced(effect: InvitationEffect) -> CalendarObject {
    match effect {
        InvitationEffect::Replace(object) => *object,
        other => panic!("objet non remplacé : {other:?}"),
    }
}

fn answer_of(event: &Event) -> Option<PartStat> {
    event.invitation_state()
}

#[test]
fn versions_ordonnees_par_sequence_puis_horodatage() {
    let revision = |sequence, stamped: Option<i64>| Revision {
        sequence,
        stamp: stamped.and_then(stamp),
    };
    assert!(revision(2, Some(10)) > revision(1, Some(20)));
    assert!(revision(1, Some(20)) > revision(1, Some(10)));
    assert!(revision(1, Some(10)) > revision(1, None));
    assert_eq!(Revision::of(&event(meeting(3, 7))), revision(3, Some(7)));
}

#[test]
fn fraicheur_comparee_a_l_evenement_correspondant() {
    let known = single(meeting(1, 100));
    assert_eq!(freshness(&single(meeting(2, 50)), &known), Freshness::Newer);
    assert_eq!(
        freshness(&single(meeting(1, 200)), &known),
        Freshness::Newer
    );
    assert_eq!(freshness(&single(meeting(1, 100)), &known), Freshness::Same);
    assert_eq!(
        freshness(&single(meeting(0, 500)), &known),
        Freshness::Older
    );

    // Une occurrence se compare à son occurrence modifiée, sinon à la
    // série.
    let series = object(Some(weekly(1, 100)), vec![moved(1, 3, 100)]);
    assert_eq!(
        freshness(&object(None, vec![moved(1, 2, 300)]), &series),
        Freshness::Older
    );
    assert_eq!(
        freshness(&object(None, vec![moved(2, 2, 300)]), &series),
        Freshness::Newer
    );
}

#[test]
fn seul_l_organisateur_connu_modifie() {
    let known = single(meeting(1, 100));
    let update = itip(Method::Request, single(meeting(2, 200)));
    assert!(from_known_organizer(
        &update,
        &known,
        OrganizerCheck::Authenticated
    ));
    assert!(from_known_organizer(
        &update,
        &known,
        OrganizerCheck::Unverified
    ));
    assert!(!from_known_organizer(
        &update,
        &known,
        OrganizerCheck::Mismatch
    ));
    assert!(!from_known_organizer(
        &update,
        &known,
        OrganizerCheck::Forged
    ));

    // Un autre organisateur (vérifié pour lui-même) ne touche pas à la
    // réunion d'Alice.
    let mut other = meeting(5, 500);
    other.organizer = Some(Organizer::new(address("mallory@example.net")));
    let hijack = itip(Method::Request, single(other));
    assert!(!from_known_organizer(
        &hijack,
        &known,
        OrganizerCheck::Authenticated
    ));
    // Événement de l'agenda sans organisateur : rien à vérifier.
    let mut plain = meeting(1, 100);
    plain.organizer = None;
    assert!(!from_known_organizer(
        &update,
        &single(plain),
        OrganizerCheck::Authenticated
    ));
}

#[test]
fn mise_a_jour_appliquee_en_gardant_rappels() {
    let first = single(meeting(1, 100));
    let existing = in_calendar(&first, PartStat::Accepted);
    let mut later = meeting(2, 200);
    later.start = at(0, 15);
    later.end = Some(EventEnd::At(at(0, 16)));
    let update = itip(Method::Request, single(later));
    let own = own();
    let result = replaced(effect_of(
        &update,
        Some(&existing),
        &reception(&own, OrganizerCheck::Unverified, &[]),
    ));
    let master = result.master().unwrap();
    assert_eq!(master.start(), &at(0, 15));
    assert_eq!(master.input().sequence, 2);
    assert_eq!(
        master.input().reminders,
        existing.master().unwrap().input().reminders
    );
    // Changement majeur (SEQUENCE incrémentée) : l'utilisateur répond de
    // nouveau.
    assert_eq!(answer_of(master), Some(PartStat::NeedsAction));
}

#[test]
fn rappels_de_l_expediteur_retires_a_l_ajout() {
    let own = own();
    let message = itip(
        Method::Request,
        object(
            Some(with_sender_alarms(weekly(1, 100))),
            vec![with_sender_alarms(moved(1, 1, 100))],
        ),
    );
    let InvitationEffect::Add(added) = effect_of(
        &message,
        None,
        &reception(&own, OrganizerCheck::Authenticated, &[]),
    ) else {
        panic!("invitation non ajoutée");
    };
    for event in added.master().into_iter().chain(added.overrides()) {
        assert!(event.input().reminders.is_empty());
        assert_eq!(event.input().extra.as_str(), "X-A:1\r\nX-B:2\r\n");
    }
}

#[test]
fn mise_a_jour_garde_les_rappels_de_l_utilisateur_pas_ceux_de_l_expediteur() {
    let existing = in_calendar(&single(meeting(1, 100)), PartStat::Accepted);
    let mut later = with_sender_alarms(meeting(2, 200));
    later.location = "Salle 2".to_owned();
    let own = own();
    let result = replaced(effect_of(
        &itip(Method::Request, single(later)),
        Some(&existing),
        &reception(&own, OrganizerCheck::Authenticated, &[]),
    ));
    let master = result.master().unwrap();
    assert_eq!(master.input().reminders, vec![reminder(-900)]);
    assert_eq!(master.input().extra.as_str(), "X-A:1\r\nX-B:2\r\n");
}

#[test]
fn rappels_opaques_retires_quelle_que_soit_la_casse() {
    let raw = "X-A:1\r\nbegin:valarm\r\nACTION:EMAIL\r\nDESCRIPTION:x\r\n \
BEGIN:VALARM\r\nBEGIN:X-IMBRIQUE\r\nEND:X-IMBRIQUE\r\nEnd:VAlarm\r\n\
X-B:BEGIN:VALARM\r\nBEGIN:VALARM\nTRIGGER:-PT1M\nEND:VALARM\n";
    let stripped = OpaqueProperties::new(raw.to_owned())
        .unwrap()
        .without_alarms();
    assert_eq!(stripped.as_str(), "X-A:1\r\nX-B:BEGIN:VALARM\r\n");
}

/// Réunion de Bob (l'utilisateur), telle qu'il l'a créée : sans
/// horodatage, Alice invitée.
fn own_meeting(sequence: u32) -> EventInput {
    let mut input = meeting(sequence, 0);
    input.stamp = None;
    input.organizer = Some(Organizer::new(address("bob@example.org")));
    let mut bob = Attendee::new(address("bob@example.org"));
    bob.partstat = PartStat::Accepted;
    input.attendees = vec![bob, Attendee::new(address("alice@example.com"))];
    input
}

#[test]
fn copie_envoyee_de_sa_propre_invitation_sans_effet() {
    let own = own();
    let mine = single(own_meeting(1));
    // La copie de la requête que Bob a envoyée, synchronisée depuis les
    // envoyés : horodatée, donc plus récente que la réunion de l'agenda.
    let mut sent = own_meeting(1);
    sent.stamp = stamp(100);
    let copy = itip(Method::Request, single(sent));
    for mailbox in [MailboxRole::Sent, MailboxRole::Inbox] {
        let reception = Reception {
            mailbox,
            ..reception(&own, OrganizerCheck::Unverified, &[])
        };
        assert_eq!(
            effect_of(&copy, Some(&mine), &reception),
            InvitationEffect::Nothing,
            "{mailbox:?}"
        );
        assert_eq!(
            effect_of(&copy, None, &reception),
            InvitationEffect::Nothing,
            "{mailbox:?}"
        );
    }
}

#[test]
fn reunion_de_l_utilisateur_ni_modifiee_ni_annulee_par_un_message() {
    let own = own();
    let mine = single(own_meeting(1));
    // Un participant qui connaît l'UID se fait passer pour Bob : nouvel
    // horaire, nouveaux participants.
    let mut forged = own_meeting(2);
    forged.stamp = stamp(200);
    forged.start = at(0, 15);
    forged.end = Some(EventEnd::At(at(0, 16)));
    forged
        .attendees
        .push(Attendee::new(address("mallory@example.net")));
    let trusted = reception(&own, OrganizerCheck::Authenticated, &[]);
    // La même réunion, marquée reçue avec un autre horaire proposé : un
    // refus de proposition s'y appliquerait.
    let mut countered = mark(&event(own_meeting(1)), &own, None).input().clone();
    if let Some(invitation) = countered.invitation.as_mut() {
        invitation.counter = Some(crate::calendar::proposal::SentCounter {
            start: at(0, 14),
            end: at(0, 15),
            declined: false,
        });
    }
    let countered = single(countered);
    for method in [Method::Request, Method::Cancel, Method::DeclineCounter] {
        let message = itip(method, single(forged.clone()));
        assert_eq!(
            effect_of(&message, Some(&countered), &trusted),
            InvitationEffect::Nothing,
            "{method:?} (réunion marquée reçue)"
        );
        assert_eq!(
            effect_of(&message, Some(&mine), &trusted),
            InvitationEffect::Nothing,
            "{method:?}"
        );
    }
    // L'organisateur de l'objet de l'agenda suffit : une requête qui
    // annonce un autre organisateur n'y touche pas non plus.
    let mut other = forged.clone();
    other.organizer = Some(Organizer::new(address("alice@example.com")));
    assert_eq!(
        effect_of(&itip(Method::Request, single(other)), Some(&mine), &trusted),
        InvitationEffect::Nothing
    );
}

#[test]
fn carte_d_une_reunion_de_l_utilisateur_sans_action_proposee() {
    let own = own();
    let mine = single(own_meeting(1));
    let mut later = own_meeting(2);
    later.stamp = stamp(200);
    // Annulation qui se fait passer pour Bob : pas de retrait proposé.
    let cancel = itip(Method::Cancel, single(later.clone()));
    assert_eq!(
        review(
            &cancel,
            Some(&mine),
            OrganizerCheck::Authenticated,
            &[],
            &own
        )
        .proposal,
        Proposal::Nothing
    );
    // Copie d'une invitation envoyée par Bob, réunion retirée de son
    // agenda : pas d'ajout proposé comme une invitation reçue.
    let copy = itip(Method::Request, single(later));
    assert_eq!(
        review(&copy, None, OrganizerCheck::Unverified, &[], &own).proposal,
        Proposal::Nothing
    );
    // La même annulation reçue par un participant reste proposée.
    let alice = single(meeting(1, 100));
    let theirs = itip(Method::Cancel, single(meeting(2, 200)));
    assert_eq!(
        review(&theirs, Some(&alice), OrganizerCheck::Unverified, &[], &own).proposal,
        Proposal::RemoveFromCalendar
    );
}

#[test]
fn mise_a_jour_mineure_garde_la_reponse() {
    let existing = in_calendar(&single(meeting(1, 100)), PartStat::Accepted);
    let mut later = meeting(1, 200);
    later.location = "Salle 2".to_owned();
    let update = itip(Method::Request, single(later));
    let own = own();
    let result = replaced(effect_of(
        &update,
        Some(&existing),
        &reception(&own, OrganizerCheck::Authenticated, &[]),
    ));
    let master = result.master().unwrap();
    assert_eq!(master.input().location, "Salle 2");
    assert_eq!(answer_of(master), Some(PartStat::Accepted));
}

#[test]
fn version_ancienne_ou_etrangere_sans_effet() {
    let existing = in_calendar(&single(meeting(3, 300)), PartStat::Accepted);
    let own = own();
    for (input, check) in [
        (meeting(2, 900), OrganizerCheck::Authenticated),
        (meeting(3, 300), OrganizerCheck::Authenticated),
        (meeting(4, 400), OrganizerCheck::Mismatch),
        (meeting(4, 400), OrganizerCheck::Forged),
    ] {
        assert_eq!(
            effect_of(
                &itip(Method::Request, single(input)),
                Some(&existing),
                &reception(&own, check, &[]),
            ),
            InvitationEffect::Nothing
        );
    }
}

#[test]
fn mise_a_jour_d_un_evenement_retire_proposee_pas_ajoutee() {
    let own = own();
    let update = itip(Method::Request, single(meeting(2, 200)));
    let original = itip(Method::Request, single(meeting(1, 100)));
    assert_eq!(
        effect_of(
            &update,
            None,
            &reception(&own, OrganizerCheck::Authenticated, &[original]),
        ),
        InvitationEffect::Nothing
    );
    // Une copie du même mail (Gmail) n'est pas une version précédente.
    let copy = update.clone();
    assert!(matches!(
        effect_of(
            &update,
            None,
            &reception(&own, OrganizerCheck::Authenticated, &[copy]),
        ),
        InvitationEffect::Add(_)
    ));
}

#[test]
fn mise_a_jour_d_une_occurrence() {
    let existing = in_calendar(
        &object(Some(weekly(1, 100)), vec![moved(2, 1, 100)]),
        PartStat::Accepted,
    );
    let update = itip(Method::Request, object(None, vec![moved(1, 2, 200)]));
    let own = own();
    let result = replaced(effect_of(
        &update,
        Some(&existing),
        &reception(&own, OrganizerCheck::Unverified, &[]),
    ));
    // La série et l'autre occurrence restent ; l'occurrence désignée
    // entre, marquée reçue.
    assert_eq!(result.master(), existing.master());
    let keys: Vec<_> = result
        .overrides()
        .iter()
        .map(|o| o.recurrence_id().cloned())
        .collect();
    assert_eq!(keys, [Some(at(2, 10)), Some(at(1, 10))]);
    assert_eq!(result.overrides()[1].start(), &at(1, 14));
    assert!(result.overrides()[1].input().invitation.is_some());
}

#[test]
fn annulation_marque_l_evenement_annule() {
    let existing = in_calendar(&single(meeting(1, 100)), PartStat::Accepted);
    let cancel = itip(Method::Cancel, single(meeting(2, 200)));
    let own = own();
    let result = replaced(effect_of(
        &cancel,
        Some(&existing),
        &reception(&own, OrganizerCheck::Unverified, &[]),
    ));
    let master = result.master().unwrap();
    assert_eq!(master.input().status, Some(EventStatus::Cancelled));
    assert_eq!(Revision::of(master), Revision::of(&event(meeting(2, 200))));
    // Le reste de l'événement de l'agenda est gardé.
    assert_eq!(answer_of(master), Some(PartStat::Accepted));
    // Une requête plus ancienne arrivée ensuite ne le rétablit pas.
    assert_eq!(
        effect_of(
            &itip(Method::Request, single(meeting(1, 150))),
            Some(&result),
            &reception(&own, OrganizerCheck::Unverified, &[]),
        ),
        InvitationEffect::Nothing
    );
    // Annulation déjà appliquée, plus ancienne ou douteuse : sans effet.
    for (message, check) in [
        (meeting(2, 200), OrganizerCheck::Unverified),
        (meeting(0, 900), OrganizerCheck::Unverified),
        (meeting(5, 900), OrganizerCheck::Forged),
    ] {
        assert_eq!(
            effect_of(
                &itip(Method::Cancel, single(message)),
                Some(&result),
                &reception(&own, check, &[]),
            ),
            InvitationEffect::Nothing
        );
    }
    // Annulation d'un événement absent : rien à faire.
    assert_eq!(
        effect_of(
            &cancel,
            None,
            &reception(&own, OrganizerCheck::Authenticated, &[])
        ),
        InvitationEffect::Nothing
    );
}

#[test]
fn annulation_d_une_occurrence() {
    let existing = in_calendar(
        &object(Some(weekly(1, 100)), vec![moved(2, 1, 100)]),
        PartStat::Accepted,
    );
    let mut first = meeting(2, 200);
    first.start = at(1, 10);
    first.end = Some(EventEnd::At(at(1, 11)));
    first.recurrence_id = Some(at(1, 10));
    let cancel = itip(Method::Cancel, object(None, vec![first, moved(2, 2, 200)]));
    let own = own();
    let result = replaced(effect_of(
        &cancel,
        Some(&existing),
        &reception(&own, OrganizerCheck::Unverified, &[]),
    ));
    assert_eq!(result.master(), existing.master());
    let states: Vec<_> = result
        .overrides()
        .iter()
        .map(|o| (o.recurrence_id().cloned(), o.input().status))
        .collect();
    assert_eq!(
        states,
        [
            (Some(at(2, 10)), Some(EventStatus::Cancelled)),
            (Some(at(1, 10)), Some(EventStatus::Cancelled)),
        ]
    );
}

#[test]
fn retrait_de_l_evenement_ou_des_occurrences_annules() {
    let whole = itip(Method::Cancel, single(meeting(2, 200)));
    let series = object(Some(weekly(1, 100)), vec![moved(1, 1, 100)]);
    assert_eq!(removal(&series, &whole), Removal::Delete);

    let one = itip(Method::Cancel, object(None, vec![moved(1, 2, 200)]));
    let Removal::Replace(rest) = removal(&series, &one) else {
        panic!("occurrence non retirée");
    };
    assert!(rest.overrides().is_empty());
    assert_eq!(rest.master().unwrap().input().exdates, [at(1, 10)]);
    // Déjà retirée : rien de plus.
    assert_eq!(removal(&rest, &one), Removal::Nothing);
    // Occurrence reçue seule : l'objet entier part.
    assert_eq!(
        removal(&object(None, vec![moved(1, 1, 100)]), &one),
        Removal::Delete
    );
}

#[test]
fn changements_montres_avec_la_valeur_precedente() {
    let before = single(meeting(1, 100));
    let mut input = meeting(2, 200);
    input.start = at(0, 15);
    input.end = Some(EventEnd::At(at(0, 16)));
    input.location = "Salle 2".to_owned();
    input.description = "Ordre du jour".to_owned();
    assert_eq!(
        changes(&before, &single(input)),
        [
            EventChange::Time {
                previous_start: at(0, 10),
                previous_end: Some(EventEnd::At(at(0, 11))),
            },
            EventChange::Location {
                previous: "Salle 1".to_owned(),
            },
            EventChange::Description,
        ]
    );
    let mut renamed = meeting(2, 200);
    renamed.title = "Revue annuelle".to_owned();
    renamed.conference = "https://visio.example.com/r".to_owned();
    assert_eq!(
        changes(&before, &single(renamed)),
        [
            EventChange::Title {
                previous: "Revue".to_owned(),
            },
            EventChange::Conference {
                previous: String::new(),
            },
        ]
    );
    assert_eq!(
        changes(&single(meeting(1, 100)), &single(weekly(2, 200))),
        [EventChange::Repeat]
    );
    // Une occurrence déplacée, comparée à sa série : son heure d'origine.
    assert_eq!(
        changes(
            &single(weekly(1, 100)),
            &object(None, vec![moved(1, 2, 200)])
        ),
        [EventChange::Time {
            previous_start: at(1, 10),
            previous_end: None,
        }]
    );
}

#[test]
fn carte_d_une_mise_a_jour_appliquee_ou_depassee() {
    let original = itip(Method::Request, single(meeting(1, 100)));
    let mut moved_input = meeting(2, 200);
    moved_input.location = "Salle 2".to_owned();
    let update = itip(Method::Request, single(moved_input.clone()));
    let existing = in_calendar(&single(moved_input), PartStat::NeedsAction);
    let history = [original.clone(), update.clone()];

    // La mise à jour, appliquée : changements depuis la version reçue
    // avant.
    let card = review(
        &update,
        Some(&existing),
        OrganizerCheck::Unverified,
        &history,
        &own(),
    );
    assert_eq!(card.standing, Standing::Current);
    assert_eq!(card.proposal, Proposal::Nothing);
    assert!(card.is_update);
    assert_eq!(
        card.changes,
        [EventChange::Location {
            previous: "Salle 1".to_owned()
        }]
    );
    // L'invitation d'origine : dépassée, rien à proposer.
    let card = review(
        &original,
        Some(&existing),
        OrganizerCheck::Unverified,
        &history,
        &own(),
    );
    assert_eq!(card.standing, Standing::Outdated);
    assert_eq!(card.proposal, Proposal::Nothing);
    assert!(!card.is_update);
    // Pas encore appliquée : changements depuis l'agenda.
    let old = in_calendar(&single(meeting(1, 100)), PartStat::Accepted);
    let card = review(&update, Some(&old), OrganizerCheck::Mismatch, &[], &own());
    assert_eq!(card.standing, Standing::NotApplied);
    assert_eq!(card.changes.len(), 1);
}

#[test]
fn carte_proposant_l_ajout_ou_le_retrait() {
    let original = itip(Method::Request, single(meeting(1, 100)));
    let update = itip(Method::Request, single(meeting(2, 200)));
    // Absente de l'agenda : ajout proposé, sauf version plus récente reçue.
    let card = review(
        &update,
        None,
        OrganizerCheck::Unverified,
        std::slice::from_ref(&original),
        &own(),
    );
    assert_eq!(card.standing, Standing::Absent);
    assert_eq!(card.proposal, Proposal::AddToCalendar);
    assert!(card.is_update);
    let card = review(
        &original,
        None,
        OrganizerCheck::Unverified,
        std::slice::from_ref(&update),
        &own(),
    );
    assert_eq!(card.proposal, Proposal::Nothing);

    // Annulation de l'organisateur connu : retrait proposé tant que
    // l'événement est dans l'agenda.
    let cancel = itip(Method::Cancel, single(meeting(3, 300)));
    let existing = in_calendar(&single(meeting(2, 200)), PartStat::Accepted);
    let card = review(
        &cancel,
        Some(&existing),
        OrganizerCheck::Unverified,
        &[],
        &own(),
    );
    assert_eq!(card.proposal, Proposal::RemoveFromCalendar);
    assert!(!card.is_update);
    assert!(card.changes.is_empty());
    assert_eq!(
        review(
            &cancel,
            Some(&existing),
            OrganizerCheck::Forged,
            &[],
            &own()
        )
        .proposal,
        Proposal::Nothing
    );
    assert_eq!(
        review(&cancel, None, OrganizerCheck::Unverified, &[], &own()).proposal,
        Proposal::Nothing
    );
    let newer = in_calendar(&single(meeting(4, 400)), PartStat::Accepted);
    assert_eq!(
        review(
            &cancel,
            Some(&newer),
            OrganizerCheck::Unverified,
            &[],
            &own()
        )
        .proposal,
        Proposal::Nothing
    );
}

// ---------------------------------------------------------------------
// Coût de l'historique d'une invitation
// ---------------------------------------------------------------------

fn raw(method: Method, bytes: usize) -> RawInvitation {
    RawInvitation::new(method, UID, vec![b'x'; bytes]).unwrap()
}

fn sizes(read: &[&RawInvitation]) -> Vec<usize> {
    read.iter().map(|r| r.icalendar().len()).collect()
}

#[test]
fn historique_relu_pour_une_requete_seulement() {
    let others = [raw(Method::Request, 10), raw(Method::Cancel, 10)];
    for method in [
        Method::Cancel,
        Method::Reply,
        Method::Counter,
        Method::DeclineCounter,
        Method::Publish,
    ] {
        assert!(!needs_history(method), "{method:?}");
        assert!(history_to_read(method, &others).is_empty(), "{method:?}");
    }
    assert!(needs_history(Method::Request));
}

#[test]
fn historique_limite_aux_requetes() {
    let others = [
        raw(Method::Cancel, 10),
        raw(Method::Request, 20),
        raw(Method::Reply, 30),
        raw(Method::Request, 40),
    ];
    assert_eq!(sizes(&history_to_read(Method::Request, &others)), [20, 40]);
}

#[test]
fn historique_borne_en_octets_cumules() {
    let half = MAX_HISTORY_BYTES / 2;
    let others = [
        raw(Method::Request, half),
        raw(Method::Request, half + 1),
        raw(Method::Request, 100),
        raw(Method::Request, half),
        raw(Method::Request, 1),
    ];
    // La deuxième ne tient plus dans le budget : sautée ; les suivantes
    // lues tant que le cumul tient.
    let read = sizes(&history_to_read(Method::Request, &others));
    assert_eq!(read, [half, 100, 1]);
    assert!(read.iter().sum::<usize>() <= MAX_HISTORY_BYTES);
}
