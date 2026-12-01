#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::edit::{DraftTimes, EventDraft};
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventInput, OpaqueProperties};
use crate::calendar::expansion::{Expansion, ExpansionError, Occurrence, OccurrenceSource};
use crate::calendar::recurrence::{Frequency, RecurrenceRuleInput};
use crate::calendar::repeat::{Repeat, RepeatEnd, RepeatFrequency, SimpleRepeat};
use crate::calendar::time::{Date, DateTime, Time};

/// Développement d'essai : les clés `slots` de la série (de la forme de
/// son début), moins ses dates retirées, chacune d'une durée nulle.
struct Slots(Vec<EventTime>);

impl RecurrenceExpander for Slots {
    fn expand(
        &self,
        object: &CalendarObject,
        range: ExpansionRange,
        limit: OccurrenceLimit,
        _floating_zone: &TimeZoneId,
    ) -> Result<Expansion, ExpansionError> {
        let at = |t: &EventTime| t.instant(&TimeZoneId::utc(), &ZoneTable).unwrap();
        let excluded: Vec<Instant> = object
            .master()
            .map(|m| m.input().exdates.iter().map(at).collect())
            .unwrap_or_default();
        let occurrences = self
            .0
            .iter()
            .filter(|slot| !excluded.contains(&at(slot)))
            .filter(|slot| range.overlaps(at(slot), at(slot)))
            .map(|slot| Occurrence {
                recurrence_id: Some(slot.clone()),
                start: at(slot),
                end: at(slot),
                source: OccurrenceSource::Master,
            })
            .collect();
        Ok(Expansion::bounded(occurrences, limit))
    }
}

fn utc() -> TimeZoneId {
    TimeZoneId::utc()
}

fn paris_zone() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap()
}

/// Le mardi `n` (0 : le 3 juin 2025) à `h` h, à Paris.
fn tuesday(n: i64, h: u8) -> EventTime {
    paris(wall(day(2025, 6, 3).add_days(7 * n).unwrap(), h, 0))
}

/// Les dix mardis de la série.
fn tuesdays() -> Slots {
    Slots((0..10).map(|n| tuesday(n, 10)).collect())
}

/// Réunion du mardi à 10 h (Paris), une heure, `end` de la règle.
fn weekly(end: RecurrenceEnd) -> Event {
    let mut input = EventInput::new("serie@norelly", tuesday(0, 10));
    input.end = Some(EventEnd::At(tuesday(0, 11)));
    input.title = "Point".to_owned();
    input.extra = OpaqueProperties::new("X-FOO:bar\r\n".to_owned()).unwrap();
    let mut rule = RecurrenceRuleInput::new(Frequency::Weekly);
    rule.end = end;
    input.rule = Some(RecurrenceRule::new(rule).unwrap());
    Event::new(input, &ZoneTable).unwrap()
}

/// L'occurrence du mardi `n` déplacée à 14 h et renommée.
fn moved(n: i64) -> Event {
    let mut input = EventInput::new("serie@norelly", tuesday(n, 14));
    input.end = Some(EventEnd::At(tuesday(n, 15)));
    input.title = format!("Point déplacé {n}");
    input.recurrence_id = Some(tuesday(n, 10));
    Event::new(input, &ZoneTable).unwrap()
}

fn series(overrides: Vec<Event>) -> CalendarObject {
    CalendarObject::new(Some(weekly(RecurrenceEnd::Count(10))), overrides).unwrap()
}

/// Brouillon du mardi `n`, de `h1` à `h2` h à Paris, titre `title`.
fn draft(title: &str, n: i64, h1: u8, h2: u8) -> EventDraft {
    let date = day(2025, 6, 3).add_days(7 * n).unwrap();
    EventDraft::new(
        title,
        DraftTimes::Timed {
            start: wall(date, h1, 0),
            start_zone: paris_zone(),
            end: wall(date, h2, 0),
            end_zone: paris_zone(),
        },
    )
}

fn choice(key: &EventTime, scope: EditScope) -> OccurrenceChoice<'_> {
    OccurrenceChoice { key, scope }
}

fn edit(
    current: &CalendarObject,
    key: &EventTime,
    scope: EditScope,
    draft: EventDraft,
) -> Result<SeriesChange, EventEditError> {
    edit_occurrence(
        current,
        choice(key, scope),
        draft,
        "suite@norelly",
        &paris_zone(),
        &ZoneTable,
        &tuesdays(),
    )
}

fn master(object: &CalendarObject) -> &EventInput {
    object.master().unwrap().input()
}

fn until(object: &CalendarObject) -> RecurrenceEnd {
    master(object).rule.as_ref().unwrap().end().clone()
}

fn utc_at(date: Date, h: u8, mi: u8, s: u8) -> EventTime {
    EventTime::Utc(DateTime::new(date, Time::new(h, mi, s).unwrap()))
}

#[test]
fn occurrence_presentee_a_sa_date() {
    let object = series(vec![moved(4)]);
    let shown = occurrence_event(&object, &tuesday(2, 10), &ZoneTable).unwrap();
    let input = shown.input();
    assert_eq!(input.start, tuesday(2, 10));
    assert_eq!(input.end, Some(EventEnd::At(tuesday(2, 11))));
    assert_eq!(input.title, "Point");
    assert!(input.rule.is_none());
    assert_eq!(input.recurrence_id, Some(tuesday(2, 10)));
    // Occurrence modifiée : la sienne.
    let shown = occurrence_event(&object, &tuesday(4, 10), &ZoneTable).unwrap();
    assert_eq!(shown.input().title, "Point déplacé 4");
    // Clé en UTC : ramenée au fuseau de la série.
    let key = utc_at(day(2025, 6, 17), 9, 0, 0);
    let shown = occurrence_event(&object, &key, &ZoneTable).unwrap();
    assert_eq!(shown.input().start, tuesday(2, 10));
}

#[test]
fn cet_evenement_devient_une_occurrence_modifiee() {
    let object = series(vec![]);
    let change = edit(
        &object,
        &tuesday(2, 10),
        EditScope::This,
        draft("Point spécial", 2, 16, 17),
    )
    .unwrap();
    assert!(change.split.is_none());
    let edited = change.object;
    assert_eq!(edited.master(), object.master(), "série inchangée");
    let [only] = edited.overrides() else {
        panic!("une occurrence modifiée attendue");
    };
    let input = only.input();
    assert_eq!(input.recurrence_id, Some(tuesday(2, 10)));
    assert_eq!(input.start, tuesday(2, 16));
    assert_eq!(input.title, "Point spécial");
    assert_eq!(input.extra.as_str(), "X-FOO:bar\r\n");
    assert!(input.rule.is_none());

    // Une seconde fois : la même occurrence modifiée, SEQUENCE incrémentée.
    let again = edit(
        &edited,
        &tuesday(2, 10),
        EditScope::This,
        draft("Point très spécial", 2, 16, 17),
    )
    .unwrap()
    .object;
    let [only] = again.overrides() else {
        panic!("toujours une seule occurrence modifiée");
    };
    assert_eq!(only.input().title, "Point très spécial");
    assert_eq!(only.input().sequence, input.sequence + 1);
}

#[test]
fn la_repetition_ne_s_applique_pas_a_une_occurrence() {
    let mut changed = draft("x", 2, 10, 11);
    changed.repeat = Repeat::Simple(SimpleRepeat::new(RepeatFrequency::Daily));
    let edited = edit(&series(vec![]), &tuesday(2, 10), EditScope::This, changed)
        .unwrap()
        .object;
    assert!(edited.overrides()[0].input().rule.is_none());
    assert_eq!(edited.master(), series(vec![]).master());
}

#[test]
fn occurrence_inconnue_refusee() {
    let object = series(vec![]);
    for key in [
        tuesday(2, 9),
        tuesday(12, 10),
        EventTime::Date(day(2025, 6, 17)),
    ] {
        assert_eq!(
            edit(&object, &key, EditScope::This, draft("x", 2, 10, 11)),
            Err(EventEditError::NotAnOccurrence),
            "{key:?}"
        );
        assert_eq!(
            delete_occurrence(
                &object,
                choice(&key, EditScope::This),
                &ZoneTable,
                &tuesdays()
            ),
            Err(EventEditError::NotAnOccurrence)
        );
    }
    // Date retirée : plus une occurrence.
    let without = delete_occurrence(
        &object,
        choice(&tuesday(2, 10), EditScope::This),
        &ZoneTable,
        &tuesdays(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        edit(
            &without,
            &tuesday(2, 10),
            EditScope::This,
            draft("x", 2, 10, 11)
        ),
        Err(EventEditError::NotAnOccurrence)
    );
}

#[test]
fn celui_ci_et_les_suivants_coupe_la_serie() {
    let object = series(vec![moved(1), moved(4)]);
    let change = edit(
        &object,
        &tuesday(2, 10),
        EditScope::Following,
        draft("Point nouveau", 2, 10, 11),
    )
    .unwrap();
    // Ancienne série : jusqu'à une seconde avant le 17 juin à 10 h (8 h
    // 59 min 59 s UTC), SEQUENCE incrémentée, occurrences modifiées
    // d'avant gardées.
    let old = &change.object;
    assert_eq!(
        until(old),
        RecurrenceEnd::Until(utc_at(day(2025, 6, 17), 8, 59, 59))
    );
    assert_eq!(master(old).sequence, 1);
    assert_eq!(master(old).title, "Point");
    assert_eq!(old.overrides(), &[moved(1)]);
    // Nouvelle série : nouvel UID, à partir du 17 juin, le nombre de fois
    // restant (10 - 2), occurrences modifiées d'après reprises.
    let split = change.split.unwrap();
    assert_eq!(split.uid(), "suite@norelly");
    let input = master(&split);
    assert_eq!(input.sequence, 0);
    assert_eq!(input.start, tuesday(2, 10));
    assert_eq!(input.title, "Point nouveau");
    assert_eq!(input.extra.as_str(), "X-FOO:bar\r\n");
    assert_eq!(until(&split), RecurrenceEnd::Count(8));
    let [carried] = split.overrides() else {
        panic!("l'occurrence modifiée du 1er juillet");
    };
    assert_eq!(carried.uid(), "suite@norelly");
    assert_eq!(carried.recurrence_id(), Some(&tuesday(4, 10)));
}

#[test]
fn les_suivants_a_une_autre_heure_perdent_leurs_exceptions() {
    let object = series(vec![moved(4)]);
    let change = edit(
        &object,
        &tuesday(2, 10),
        EditScope::Following,
        draft("Point", 2, 14, 15),
    )
    .unwrap();
    let split = change.split.unwrap();
    assert_eq!(master(&split).start, tuesday(2, 14));
    assert!(split.overrides().is_empty());
}

#[test]
fn les_suivants_avec_une_nouvelle_repetition() {
    let mut changed = draft("Point", 2, 10, 11);
    let mut daily = SimpleRepeat::new(RepeatFrequency::Daily);
    daily.end = RepeatEnd::After(3);
    changed.repeat = Repeat::Simple(daily);
    let change = edit(
        &series(vec![]),
        &tuesday(2, 10),
        EditScope::Following,
        changed,
    )
    .unwrap();
    let split = change.split.unwrap();
    let rule = master(&split).rule.clone().unwrap();
    assert_eq!(rule.frequency(), Frequency::Daily);
    assert_eq!(rule.end(), &RecurrenceEnd::Count(3));
}

#[test]
fn les_suivants_depuis_la_premiere_sont_tous() {
    let object = series(vec![]);
    let change = edit(
        &object,
        &tuesday(0, 10),
        EditScope::Following,
        draft("Tous", 0, 10, 11),
    )
    .unwrap();
    assert!(change.split.is_none());
    assert_eq!(master(&change.object).title, "Tous");
    assert_eq!(until(&change.object), RecurrenceEnd::Count(10));
    assert_eq!(
        delete_occurrence(
            &object,
            choice(&tuesday(0, 10), EditScope::Following),
            &ZoneTable,
            &tuesdays()
        ),
        Ok(None)
    );
}

#[test]
fn tous_les_evenements_depuis_une_occurrence() {
    let mut object = series(vec![moved(4)]);
    let exdate = tuesday(6, 10);
    let mut input = object.master().unwrap().input().clone();
    input.exdates = vec![exdate.clone()];
    object =
        CalendarObject::new(Some(Event::new(input, &ZoneTable).unwrap()), vec![moved(4)]).unwrap();

    // Titre changé depuis le 17 juin : début inchangé, exceptions gardées.
    let edited = edit(
        &object,
        &tuesday(2, 10),
        EditScope::All,
        draft("Point renommé", 2, 10, 11),
    )
    .unwrap();
    assert!(edited.split.is_none());
    let edited = edited.object;
    assert_eq!(master(&edited).start, tuesday(0, 10));
    assert_eq!(master(&edited).title, "Point renommé");
    assert_eq!(master(&edited).sequence, 1);
    assert_eq!(master(&edited).exdates, vec![exdate]);
    assert_eq!(edited.overrides(), &[moved(4)]);

    // Heure changée : toute la série passe à 14 h, à partir du 3 juin ;
    // exceptions retirées.
    let edited = edit(
        &object,
        &tuesday(2, 10),
        EditScope::All,
        draft("Point", 2, 14, 15),
    )
    .unwrap()
    .object;
    assert_eq!(master(&edited).start, tuesday(0, 14));
    assert_eq!(master(&edited).end, Some(EventEnd::At(tuesday(0, 15))));
    assert!(master(&edited).exdates.is_empty());
    assert!(edited.overrides().is_empty());

    // Jour changé : décalée du même nombre de jours (mercredi 4 juin).
    let edited = edit(
        &object,
        &tuesday(2, 10),
        EditScope::All,
        draft("Point", 2, 10, 11),
    )
    .map(|c| c.object)
    .unwrap();
    assert_eq!(master(&edited).start, tuesday(0, 10));
    let mut wednesday = draft("Point", 2, 10, 11);
    wednesday.times = DraftTimes::Timed {
        start: wall(day(2025, 6, 18), 10, 0),
        start_zone: paris_zone(),
        end: wall(day(2025, 6, 18), 11, 0),
        end_zone: paris_zone(),
    };
    let edited = edit(&object, &tuesday(2, 10), EditScope::All, wednesday)
        .unwrap()
        .object;
    assert_eq!(master(&edited).start, paris(wall(day(2025, 6, 4), 10, 0)));
}

#[test]
fn ne_plus_repeter_rend_un_evenement_simple() {
    let mut once = draft("Une fois", 2, 10, 11);
    once.repeat = Repeat::Never;
    let edited = edit(
        &series(vec![moved(4)]),
        &tuesday(2, 10),
        EditScope::All,
        once,
    )
    .unwrap()
    .object;
    assert!(master(&edited).rule.is_none());
    assert!(edited.overrides().is_empty());
    assert_eq!(master(&edited).start, tuesday(0, 10));
}

#[test]
fn modifier_sans_occurrence_garde_la_serie() {
    let object = series(vec![moved(4)]);
    let edited =
        crate::calendar::edit::edited_event(&object, draft("Renommé", 0, 10, 11), &ZoneTable)
            .unwrap();
    assert_eq!(master(&edited).title, "Renommé");
    assert_eq!(until(&edited), RecurrenceEnd::Count(10));
    assert_eq!(edited.overrides(), &[moved(4)]);
}

#[test]
fn suppression_selon_la_portee() {
    let object = series(vec![moved(2), moved(5)]);
    let delete = |key: &EventTime, scope| {
        delete_occurrence(&object, choice(key, scope), &ZoneTable, &tuesdays())
    };
    // Cet événement : date retirée, son occurrence modifiée supprimée.
    let without = delete(&tuesday(2, 10), EditScope::This).unwrap().unwrap();
    assert_eq!(master(&without).exdates, vec![tuesday(2, 10)]);
    assert_eq!(master(&without).sequence, 1);
    assert_eq!(without.overrides(), &[moved(5)]);
    // Celui-ci et les suivants : série arrêtée la veille.
    let cut = delete(&tuesday(3, 10), EditScope::Following)
        .unwrap()
        .unwrap();
    assert_eq!(
        until(&cut),
        RecurrenceEnd::Until(utc_at(day(2025, 6, 24), 8, 59, 59))
    );
    assert_eq!(cut.overrides(), &[moved(2)]);
    // Tous : l'objet entier.
    assert_eq!(delete(&tuesday(3, 10), EditScope::All), Ok(None));
    // Un événement simple : supprimé quelle que soit la portée.
    let mut simple = weekly(RecurrenceEnd::Forever).into_input();
    simple.rule = None;
    let simple = CalendarObject::single(Event::new(simple, &ZoneTable).unwrap()).unwrap();
    assert_eq!(
        delete_occurrence(
            &simple,
            choice(&tuesday(0, 10), EditScope::This),
            &ZoneTable,
            &tuesdays()
        ),
        Ok(None)
    );
}

#[test]
fn journee_entiere_coupee_la_veille() {
    let mut input = EventInput::new("conges@norelly", EventTime::Date(day(2025, 6, 2)));
    input.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily)).unwrap());
    let object = CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap();
    let days = Slots(
        (0..30)
            .map(|n| EventTime::Date(day(2025, 6, 2).add_days(n).unwrap()))
            .collect(),
    );
    let key = EventTime::Date(day(2025, 6, 10));
    let cut = delete_occurrence(
        &object,
        choice(&key, EditScope::Following),
        &ZoneTable,
        &days,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        until(&cut),
        RecurrenceEnd::Until(EventTime::Date(day(2025, 6, 9)))
    );
}

#[test]
fn heure_flottante_coupee_une_seconde_avant() {
    let start = EventTime::Floating(wall(day(2025, 6, 2), 8, 0));
    let mut input = EventInput::new("f@norelly", start);
    input.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Daily)).unwrap());
    let object = CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap();
    let key = EventTime::Floating(wall(day(2025, 6, 5), 8, 0));
    let cut = delete_occurrence(
        &object,
        choice(&key, EditScope::Following),
        &ZoneTable,
        &Slots(vec![key.clone()]),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        until(&cut),
        RecurrenceEnd::Until(EventTime::Floating(DateTime::new(
            day(2025, 6, 5),
            Time::new(7, 59, 59).unwrap()
        )))
    );
}

#[test]
fn serie_comptee_au_dela_d_une_fenetre_bornee() {
    // Toutes les heures, 1500 fois : plus que la borne d'un développement
    // (1000) sur la première fenêtre.
    let mut input = EventInput::new("h@norelly", EventTime::Utc(wall(day(2025, 1, 1), 0, 0)));
    let mut rule = RecurrenceRuleInput::new(Frequency::Hourly);
    rule.end = RecurrenceEnd::Count(1500);
    input.rule = Some(RecurrenceRule::new(rule).unwrap());
    let object = CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap();
    let hours = Slots(
        (0..1500)
            .map(|n| EventTime::Utc(wall(day(2025, 1, 1), 0, 0).add_seconds(n * 3600).unwrap()))
            .collect(),
    );
    let key = EventTime::Utc(
        wall(day(2025, 1, 1), 0, 0)
            .add_seconds(1200 * 3600)
            .unwrap(),
    );
    let change = edit_occurrence(
        &object,
        choice(&key, EditScope::Following),
        EventDraft::new(
            "suite",
            DraftTimes::Timed {
                start: wall(day(2025, 1, 1), 0, 0)
                    .add_seconds(1200 * 3600)
                    .unwrap(),
                start_zone: utc(),
                end: wall(day(2025, 1, 1), 0, 0)
                    .add_seconds(1200 * 3600)
                    .unwrap(),
                end_zone: utc(),
            },
        ),
        "suite@norelly",
        &utc(),
        &ZoneTable,
        &hours,
    )
    .unwrap();
    assert_eq!(until(&change.split.unwrap()), RecurrenceEnd::Count(300));
}

#[test]
fn occurrence_seule_en_lecture_seule() {
    let alone = CalendarObject::new(None, vec![moved(2)]).unwrap();
    assert_eq!(
        edit(
            &alone,
            &tuesday(2, 10),
            EditScope::This,
            draft("x", 2, 10, 11)
        ),
        Err(EventEditError::SeriesReadOnly)
    );
    assert_eq!(
        delete_occurrence(
            &alone,
            choice(&tuesday(2, 10), EditScope::This),
            &ZoneTable,
            &tuesdays()
        ),
        Err(EventEditError::SeriesReadOnly)
    );
}

#[test]
fn une_occurrence_seule_ne_change_pas_d_agenda() {
    assert_eq!(
        check_target(EditScope::This, false),
        Err(EventEditError::OccurrenceMove)
    );
    assert!(check_target(EditScope::This, true).is_ok());
    assert!(check_target(EditScope::Following, false).is_ok());
    assert!(check_target(EditScope::All, false).is_ok());
}

/// Calcul d'essai qui ne doit pas être demandé.
struct Forbidden;

impl RecurrenceExpander for Forbidden {
    fn expand(
        &self,
        _object: &CalendarObject,
        _range: ExpansionRange,
        _limit: OccurrenceLimit,
        _floating_zone: &TimeZoneId,
    ) -> Result<Expansion, ExpansionError> {
        panic!("calcul demandé au-delà du budget")
    }
}

#[test]
fn serie_au_cout_non_borne_en_lecture_seule_sans_calcul() {
    // Chaque seconde de 61 en 61, filtrée à 10:00:00 : un coût que le
    // domaine ne borne pas.
    let mut input = EventInput::new("serie@norelly", tuesday(0, 10));
    input.end = Some(EventEnd::At(tuesday(0, 11)));
    let mut rule = RecurrenceRuleInput::new(Frequency::Secondly);
    rule.interval = 61;
    rule.by_hour = vec![10];
    rule.by_minute = vec![0];
    rule.by_second = vec![0];
    input.rule = Some(RecurrenceRule::new(rule).unwrap());
    let object = CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap();
    let key = tuesday(2, 10);
    assert_eq!(
        shown_occurrence(&object, &key, &ZoneTable, &Forbidden),
        Err(EventEditError::SeriesReadOnly)
    );
    assert_eq!(
        delete_occurrence(
            &object,
            choice(&key, EditScope::This),
            &ZoneTable,
            &Forbidden
        ),
        Err(EventEditError::SeriesReadOnly)
    );
}

#[test]
fn decoupage_d_une_serie_comptee_borne_par_le_budget() {
    // Chaque mardi, dix mille fois depuis 1800 : compter les occurrences
    // avant le découpage parcourt deux siècles, au-delà du budget.
    let mut input = EventInput::new("serie@norelly", paris(wall(day(1800, 1, 7), 10, 0)));
    input.end = Some(EventEnd::Duration(
        crate::calendar::event::EventDuration::new(0, 3600).unwrap(),
    ));
    let mut rule = RecurrenceRuleInput::new(Frequency::Weekly);
    rule.end = RecurrenceEnd::Count(10_000);
    input.rule = Some(RecurrenceRule::new(rule).unwrap());
    let object = CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap();
    assert_eq!(
        edit(
            &object,
            &tuesday(2, 10),
            EditScope::Following,
            draft("Point", 2, 14, 15),
        ),
        Err(EventEditError::SeriesReadOnly)
    );
}
