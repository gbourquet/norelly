#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::event::{Event, EventDuration, EventEnd, EventInput, EventTime};
use crate::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
};
use crate::calendar::time::{Date, DateTime, Instant, Time, Weekday};

/// Vue d'un mois : décembre 2026.
fn december_2026() -> ExpansionRange {
    let at = |d: Date| Instant::from_utc(DateTime::new(d, Time::MIDNIGHT));
    ExpansionRange::new(
        at(Date::new(2026, 12, 1).unwrap()),
        at(Date::new(2027, 1, 1).unwrap()),
    )
    .unwrap()
}

fn utc(year: i32, month: u8, day: u8, hour: u8) -> EventTime {
    EventTime::Utc(DateTime::new(
        Date::new(year, month, day).unwrap(),
        Time::new(hour, 0, 0).unwrap(),
    ))
}

/// Série d'une heure (d'un jour pour une journée entière) commençant à
/// `start`, de règle `rule`.
fn series(start: EventTime, rule: RecurrenceRuleInput) -> CalendarObject {
    let duration = if matches!(start, EventTime::Date(_)) {
        EventDuration::new(1, 0)
    } else {
        EventDuration::new(0, 3600)
    };
    let mut input = EventInput::new("serie@norelly.test", start);
    input.end = Some(EventEnd::Duration(duration.unwrap()));
    input.rule = Some(RecurrenceRule::new(rule).unwrap());
    CalendarObject::single(Event::from_stored(input).unwrap()).unwrap()
}

fn rule(frequency: Frequency, edit: impl FnOnce(&mut RecurrenceRuleInput)) -> RecurrenceRuleInput {
    let mut rule = RecurrenceRuleInput::new(frequency);
    edit(&mut rule);
    rule
}

fn every<T: TryFrom<i32>>(from: i32, to: i32) -> Vec<T> {
    (from..=to).filter_map(|v| T::try_from(v).ok()).collect()
}

fn weekdays() -> Vec<WeekdayNum> {
    [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
    ]
    .map(WeekdayNum::every)
    .to_vec()
}

/// Règles d'un agenda ordinaire, chacune avec son début.
fn usual() -> Vec<(&'static str, CalendarObject)> {
    let since_2020 = utc(2020, 1, 6, 9);
    vec![
        (
            "anniversaire depuis 1950",
            series(
                EventTime::Date(Date::new(1950, 5, 17).unwrap()),
                RecurrenceRuleInput::new(Frequency::Yearly),
            ),
        ),
        (
            "chaque jour",
            series(
                since_2020.clone(),
                RecurrenceRuleInput::new(Frequency::Daily),
            ),
        ),
        (
            "jours ouvrés",
            series(
                since_2020.clone(),
                rule(Frequency::Daily, |r| r.by_day = weekdays()),
            ),
        ),
        (
            "lundi et mercredi, 10 fois depuis 2000",
            series(
                utc(2000, 1, 3, 9),
                rule(Frequency::Weekly, |r| {
                    r.by_day = vec![
                        WeekdayNum::every(Weekday::Monday),
                        WeekdayNum::every(Weekday::Wednesday),
                    ];
                    r.end = RecurrenceEnd::Count(10);
                }),
            ),
        ),
        (
            "2e mardi du mois",
            series(
                since_2020.clone(),
                rule(Frequency::Monthly, |r| {
                    r.by_day = vec![WeekdayNum::nth(2, Weekday::Tuesday)];
                }),
            ),
        ),
        (
            "dernier jour ouvré du mois",
            series(
                since_2020.clone(),
                rule(Frequency::Monthly, |r| {
                    r.by_day = weekdays();
                    r.by_set_pos = vec![-1];
                }),
            ),
        ),
        (
            "le 31 du mois",
            series(
                utc(2020, 1, 31, 9),
                RecurrenceRuleInput::new(Frequency::Monthly),
            ),
        ),
        (
            "dernier lundi de mai",
            series(
                since_2020.clone(),
                rule(Frequency::Yearly, |r| {
                    r.by_month = vec![5];
                    r.by_day = vec![WeekdayNum::nth(-1, Weekday::Monday)];
                }),
            ),
        ),
        (
            "toutes les deux heures",
            series(
                since_2020.clone(),
                rule(Frequency::Hourly, |r| r.interval = 2),
            ),
        ),
        (
            "tous les quarts d'heure de 9 h à 17 h, jours ouvrés",
            series(
                since_2020.clone(),
                rule(Frequency::Minutely, |r| {
                    r.interval = 15;
                    r.by_hour = every(9, 16);
                    r.by_day = weekdays();
                }),
            ),
        ),
        (
            "chaque seconde, dix fois",
            series(
                since_2020,
                rule(Frequency::Secondly, |r| r.end = RecurrenceEnd::Count(10)),
            ),
        ),
    ]
}

#[test]
fn regles_usuelles_dans_le_budget_par_centaines() {
    for (name, object) in usual() {
        let cost = expansion_cost(&object, december_2026());
        let sub_daily = object
            .master()
            .and_then(|m| m.input().rule.as_ref())
            .is_some_and(|r| r.frequency().is_sub_daily());
        // Un millier de séries quotidiennes ou plus larges par passage, une
        // centaine de séries plus fines.
        let share = if sub_daily { 100 } else { 1000 };
        assert!(
            cost > CALL_COST && cost <= MAX_EXPANSION_COST / share,
            "{name} : {cost}"
        );
    }
}

#[test]
fn evenement_simple_presque_gratuit() {
    let input = EventInput::new("simple@norelly.test", utc(2026, 12, 3, 9));
    let object = CalendarObject::single(Event::from_stored(input).unwrap()).unwrap();
    let cost = expansion_cost(&object, december_2026());
    assert_eq!(cost, CALL_COST + CANDIDATE_COST);
}

/// Règles de la revue de sécurité : chacune coûte de 30 ms à 14 s en
/// release (`calcard-next`), seule.
fn hostile() -> Vec<(&'static str, CalendarObject)> {
    let year_1 = utc(1, 1, 1, 0);
    let since_2020 = utc(2020, 1, 1, 0);
    let fine = |frequency, interval, hms: (u8, u8, Option<u8>)| {
        rule(frequency, |r| {
            r.interval = interval;
            r.end = RecurrenceEnd::Count(10_000);
            r.by_hour = vec![hms.0];
            r.by_minute = vec![hms.1];
            r.by_second = hms.2.into_iter().collect();
        })
    };
    vec![
        (
            "seconde, INTERVAL=61, 23:59:59, comptée depuis l'an 1",
            series(
                year_1.clone(),
                fine(Frequency::Secondly, 61, (23, 59, Some(59))),
            ),
        ),
        (
            "seconde, INTERVAL=61, minuit, comptée depuis l'an 1",
            series(
                year_1.clone(),
                fine(Frequency::Secondly, 61, (0, 0, Some(0))),
            ),
        ),
        (
            "seconde, INTERVAL=997, minuit, comptée depuis l'an 1",
            series(
                year_1.clone(),
                fine(Frequency::Secondly, 997, (0, 0, Some(0))),
            ),
        ),
        (
            "minute, INTERVAL=61, minuit, comptée depuis l'an 1",
            series(year_1.clone(), fine(Frequency::Minutely, 61, (0, 0, None))),
        ),
        (
            "seconde, minuit, comptée depuis l'an 1",
            series(
                year_1.clone(),
                fine(Frequency::Secondly, 1, (0, 0, Some(0))),
            ),
        ),
        (
            "seconde, 30 février à 23:59:59",
            series(
                since_2020.clone(),
                rule(Frequency::Secondly, |r| {
                    r.by_month = vec![2];
                    r.by_month_day = vec![30];
                    r.by_hour = vec![23];
                    r.by_minute = vec![59];
                    r.by_second = vec![59];
                }),
            ),
        ),
        (
            "heure, 30 février à 23 h",
            series(
                since_2020.clone(),
                rule(Frequency::Hourly, |r| {
                    r.by_month = vec![2];
                    r.by_month_day = vec![30];
                    r.by_hour = vec![23];
                }),
            ),
        ),
        (
            "chaque seconde",
            series(
                since_2020.clone(),
                RecurrenceRuleInput::new(Frequency::Secondly),
            ),
        ),
        (
            "chaque heure, chaque seconde",
            series(
                since_2020,
                rule(Frequency::Hourly, |r| {
                    r.by_minute = every(0, 59);
                    r.by_second = every(0, 59);
                }),
            ),
        ),
    ]
}

#[test]
fn regles_couteuses_hors_budget() {
    for (name, object) in hostile() {
        let cost = expansion_cost(&object, december_2026());
        assert!(cost > MAX_EXPANSION_COST, "{name} : {cost}");
    }
}

/// Calculable seule (35 ms en release), mais seulement quelques-unes par
/// passage.
#[test]
fn serie_comptee_creuse_depuis_l_an_1_chere() {
    let object = series(
        utc(1, 1, 1, 0),
        rule(Frequency::Daily, |r| {
            r.by_month = vec![2];
            r.by_month_day = vec![29];
            r.end = RecurrenceEnd::Count(10_000);
        }),
    );
    let cost = expansion_cost(&object, december_2026());
    assert!(
        cost > MAX_EXPANSION_COST / 10 && cost <= MAX_EXPANSION_COST,
        "{cost}"
    );
}

#[test]
fn le_budget_prend_les_moins_couteux_d_abord() {
    let mut budget = ExpansionBudget::new(8);
    assert_eq!(
        budget.select(&[5, u64::MAX, 3, 4]),
        vec![false, false, true, true]
    );
    assert_eq!(budget.left(), 1);
    // À coût égal, l'ordre des objets.
    let mut budget = ExpansionBudget::new(4);
    assert_eq!(budget.select(&[2, 2, 2]), vec![true, true, false]);
}

#[test]
fn le_budget_se_partage_entre_les_lectures_d_un_passage() {
    let mut budget = ExpansionBudget::new(10);
    assert_eq!(budget.select(&[6]), vec![true]);
    assert_eq!(budget.select(&[6, 4]), vec![false, true]);
    assert_eq!(budget.left(), 0);
    assert_eq!(budget.select(&[1]), vec![false]);
}
