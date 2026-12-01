//! Coût d'un passage avec `calcard-next` (ADR-018) : les objets que le
//! budget du domaine admet (`norelly_domain::calendar::cost`) se calculent
//! vite, règles coûteuses de la revue de sécurité seules ou cumulées
//! comprises ; un agenda ordinaire tient entier dans le budget. Propre au
//! port réel : le faux, naïf, n'a pas le modèle de coût de
//! `calcard-next`.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use norelly_calendar::{CalcardExpander, JiffTimeZones};
use norelly_domain::calendar::cost::{ExpansionBudget, expansion_cost};
use norelly_domain::calendar::event::{Event, EventDuration, EventEnd, EventInput, EventTime};
use norelly_domain::calendar::expansion::{ExpansionRange, OccurrenceLimit};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId, Weekday};
use norelly_domain::ports::RecurrenceExpander;

/// Durée maximale d'un passage : environ 0,1 s mesuré en release ; large
/// pour un binaire de test non optimisé et une machine d'intégration
/// chargée.
const MAX_PASS: Duration = Duration::from_secs(1);

fn date(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap()
}

fn wall(d: Date, h: u8, mi: u8) -> DateTime {
    DateTime::new(d, Time::new(h, mi, 0).unwrap())
}

fn zone(name: &str) -> TimeZoneId {
    TimeZoneId::new(name).unwrap()
}

fn paris_at(d: Date, h: u8, mi: u8) -> EventTime {
    EventTime::Zoned {
        local: wall(d, h, mi),
        zone: zone("Europe/Paris"),
    }
}

fn rule(edit: impl FnOnce(&mut RecurrenceRuleInput), frequency: Frequency) -> RecurrenceRule {
    let mut rule = RecurrenceRuleInput::new(frequency);
    edit(&mut rule);
    RecurrenceRule::new(rule).unwrap()
}

fn event(input: EventInput) -> Event {
    Event::new(input, &JiffTimeZones).unwrap()
}

fn object(master: Option<Event>, overrides: Vec<Event>) -> CalendarObject {
    CalendarObject::new(master, overrides).unwrap()
}

/// Série d'une seconde depuis `start` (UTC), de fréquence `frequency`.
fn costed(
    start: (i32, u8, u8),
    frequency: Frequency,
    edit: impl FnOnce(&mut RecurrenceRuleInput),
) -> CalendarObject {
    let start = EventTime::Utc(wall(date(start.0, start.1, start.2), 0, 0));
    let mut input = EventInput::new("cout@norelly.test", start);
    input.end = Some(EventEnd::Duration(EventDuration::new(0, 1).unwrap()));
    input.rule = Some(rule(edit, frequency));
    object(Some(event(input)), vec![])
}

/// Règles coûteuses pour `calcard-next` (revue de sécurité de l'ADR-018),
/// chacune avec le nombre de copies d'un même passage : de 30 ms à 14 s
/// de calcul réel chacune, de 3 s à 45 s par passage sans budget.
#[allow(clippy::too_many_lines)]
fn costly_rules() -> Vec<(&'static str, CalendarObject, usize)> {
    let fine = |interval: u32, hms: (u8, u8, Option<u8>)| {
        move |r: &mut RecurrenceRuleInput| {
            r.interval = interval;
            r.end = RecurrenceEnd::Count(10_000);
            r.by_hour = vec![hms.0];
            r.by_minute = vec![hms.1];
            r.by_second = hms.2.into_iter().collect();
        }
    };
    let all = |n: u8| (0..n).collect::<Vec<u8>>();
    vec![
        (
            "seconde, INTERVAL=61, 23:59:59, comptée depuis l'an 1",
            costed((1, 1, 1), Frequency::Secondly, fine(61, (23, 59, Some(59)))),
            10,
        ),
        (
            "seconde, INTERVAL=61, minuit, comptée depuis l'an 1",
            costed((1, 1, 1), Frequency::Secondly, fine(61, (0, 0, Some(0)))),
            10,
        ),
        (
            "seconde, INTERVAL=997, minuit, comptée depuis l'an 1",
            costed((1, 1, 1), Frequency::Secondly, fine(997, (0, 0, Some(0)))),
            10,
        ),
        (
            "minute, INTERVAL=61, minuit, comptée depuis l'an 1",
            costed((1, 1, 1), Frequency::Minutely, fine(61, (0, 0, None))),
            10,
        ),
        (
            "seconde, minuit, comptée depuis l'an 1",
            costed((1, 1, 1), Frequency::Secondly, fine(1, (0, 0, Some(0)))),
            100,
        ),
        (
            "seconde, 30 février à 23:59:59",
            costed((2020, 1, 1), Frequency::Secondly, |r| {
                r.by_month = vec![2];
                r.by_month_day = vec![30];
                r.by_hour = vec![23];
                r.by_minute = vec![59];
                r.by_second = vec![59];
            }),
            10,
        ),
        (
            "chaque seconde",
            costed((2020, 1, 1), Frequency::Secondly, |_| {}),
            1000,
        ),
        (
            "chaque heure, chaque seconde",
            costed((2020, 1, 1), Frequency::Hourly, |r| {
                r.by_minute = all(60);
                r.by_second = all(60);
            }),
            1000,
        ),
        (
            "seconde, à la minute pile",
            costed((2020, 1, 1), Frequency::Secondly, |r| r.by_second = vec![0]),
            100,
        ),
        (
            "chaque minute",
            costed((2020, 1, 1), Frequency::Minutely, |_| {}),
            100,
        ),
        (
            "29 février, comptée depuis l'an 1",
            costed((1, 1, 1), Frequency::Daily, |r| {
                r.by_month = vec![2];
                r.by_month_day = vec![29];
                r.end = RecurrenceEnd::Count(10_000);
            }),
            100,
        ),
        (
            "un lundi tous les sept jours, depuis un mercredi",
            costed((2020, 1, 1), Frequency::Daily, |r| {
                r.interval = 7;
                r.by_day = vec![WeekdayNum::every(Weekday::Monday)];
            }),
            200,
        ),
        (
            "30 février, mensuelle",
            costed((2020, 1, 1), Frequency::Monthly, |r| {
                r.by_month = vec![2];
                r.by_month_day = vec![30];
            }),
            20,
        ),
        (
            "6e lundi du mois",
            costed((2020, 1, 1), Frequency::Monthly, |r| {
                r.by_day = vec![WeekdayNum::every(Weekday::Monday)];
                r.by_set_pos = vec![6];
            }),
            20,
        ),
    ]
}

/// Un agenda ordinaire de mille objets : événements simples, séries
/// quotidiennes, hebdomadaires, mensuelles et annuelles.
fn ordinary_calendar() -> Vec<CalendarObject> {
    (0..1000)
        .map(|n: i32| {
            let day = u8::try_from(n % 28 + 1).unwrap_or(1);
            let mut input = EventInput::new(
                format!("ordinaire-{n}@norelly.test"),
                paris_at(date(2024 + n % 3, 1, day), 9, 0),
            );
            input.end = Some(EventEnd::Duration(EventDuration::new(0, 3600).unwrap()));
            input.rule = match n % 5 {
                0 => None,
                1 => Some(rule(|_| {}, Frequency::Daily)),
                2 => Some(rule(
                    |r| {
                        r.by_day = vec![
                            WeekdayNum::every(Weekday::Monday),
                            WeekdayNum::every(Weekday::Thursday),
                        ];
                    },
                    Frequency::Weekly,
                )),
                3 => Some(rule(
                    |r| r.by_day = vec![WeekdayNum::nth(2, Weekday::Tuesday)],
                    Frequency::Monthly,
                )),
                _ => Some(rule(|_| {}, Frequency::Yearly)),
            };
            object(Some(event(input)), vec![])
        })
        .collect()
}

/// Contrat du coût d'un passage (ADR-018) : sur une vue mois, les objets
/// que le budget admet ([`ExpansionBudget`], les moins coûteux d'abord)
/// se calculent en moins de `max`, règles coûteuses seules ou cumulées
/// comprises ; un agenda ordinaire de mille objets tient entier dans le
/// budget.
fn expansion_budget_contract(expander: &impl RecurrenceExpander, max: Duration) {
    let december = ExpansionRange::new(
        Instant::from_utc(wall(date(2026, 12, 1), 0, 0)),
        Instant::from_utc(wall(date(2027, 1, 1), 0, 0)),
    )
    .unwrap();
    let paris = zone("Europe/Paris");
    let pass = |objects: &[CalendarObject]| {
        let costs: Vec<u64> = objects
            .iter()
            .map(|object| expansion_cost(object, december))
            .collect();
        let chosen = ExpansionBudget::default().select(&costs);
        let clock = std::time::Instant::now();
        let mut computed = 0;
        for (object, chosen) in objects.iter().zip(chosen) {
            if chosen {
                let _ = expander.expand(object, december, OccurrenceLimit::MAX, &paris);
                computed += 1;
            }
        }
        (computed, clock.elapsed())
    };
    for (name, object, copies) in costly_rules() {
        let (_, alone) = pass(std::slice::from_ref(&object));
        assert!(alone <= max, "{name} : {alone:?}");
        let (_, cumulated) = pass(&vec![object; copies]);
        assert!(cumulated <= max, "{name} ×{copies} : {cumulated:?}");
    }
    let ordinary = ordinary_calendar();
    let (computed, elapsed) = pass(&ordinary);
    assert_eq!(computed, ordinary.len(), "agenda ordinaire hors budget");
    assert!(elapsed <= max, "agenda ordinaire : {elapsed:?}");
}

#[test]
fn calcard_tient_dans_le_budget_d_un_passage() {
    expansion_budget_contract(&CalcardExpander, MAX_PASS);
}
