//! Répétition d'un événement telle que l'interface la présente
//! (ADR-018) : jamais, chaque jour, chaque semaine (tels jours), chaque
//! mois, chaque année, toutes les N périodes, avec une fin (jamais, à une
//! date, après N fois).
//!
//! Une règle reçue (fichier, serveur) qui ne se ramène pas à ce choix
//! simple (parties `BYxxx` autres que les jours d'une règle
//! hebdomadaire, fréquence sous le jour, dates ajoutées) est présentée
//! comme personnalisée ([`RepeatView::Custom`]) et gardée telle quelle
//! ([`Repeat::Keep`]) : jamais réécrite sans que l'utilisateur la change.

use super::edit::EventEditError;
use super::event::{Event, EventError, EventTime};
use super::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
};
use super::time::{Date, DateTime, Instant, Time, Weekday};
use super::zone::zoned_instant;
use crate::ports::TimeZones;

/// Fréquence d'une répétition simple.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatFrequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl RepeatFrequency {
    /// Fréquence de la règle iCalendar.
    #[must_use]
    pub const fn frequency(self) -> Frequency {
        match self {
            Self::Daily => Frequency::Daily,
            Self::Weekly => Frequency::Weekly,
            Self::Monthly => Frequency::Monthly,
            Self::Yearly => Frequency::Yearly,
        }
    }

    /// Fréquence simple d'une règle ; `None` sous le jour.
    #[must_use]
    pub const fn of(frequency: Frequency) -> Option<Self> {
        match frequency {
            Frequency::Daily => Some(Self::Daily),
            Frequency::Weekly => Some(Self::Weekly),
            Frequency::Monthly => Some(Self::Monthly),
            Frequency::Yearly => Some(Self::Yearly),
            Frequency::Secondly | Frequency::Minutely | Frequency::Hourly => None,
        }
    }
}

/// Fin d'une répétition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatEnd {
    /// Sans fin.
    Never,
    /// Jusqu'à ce jour compris (dans le fuseau du début de l'événement).
    OnDate(Date),
    /// Après ce nombre de fois, la première comprise.
    After(u32),
}

/// Répétition simple : toutes les `interval` périodes, les jours
/// `weekdays` d'une semaine (vide : le jour du début), jusqu'à `end`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleRepeat {
    pub frequency: RepeatFrequency,
    pub interval: u32,
    /// Jours d'une répétition hebdomadaire, du lundi au dimanche ; vide :
    /// le jour du début de l'événement. Vide pour les autres fréquences.
    pub weekdays: Vec<Weekday>,
    pub end: RepeatEnd,
}

impl SimpleRepeat {
    /// Chaque période (`interval` 1), le jour du début, sans fin.
    #[must_use]
    pub const fn new(frequency: RepeatFrequency) -> Self {
        Self {
            frequency,
            interval: 1,
            weekdays: Vec::new(),
            end: RepeatEnd::Never,
        }
    }

    /// Règle d'un événement commençant à `start` : jours d'une semaine
    /// triés, le seul jour du début omis (la règle suit alors le début) ;
    /// fin à une date écrite selon la forme du début (date d'une journée
    /// entière, fin de ce jour en heure flottante, ou en UTC pour une heure
    /// d'un fuseau). Refus (`Repeat`) : jours hors d'une répétition
    /// hebdomadaire, fin avant le jour du début, intervalle ou nombre hors
    /// bornes ([`RecurrenceRule::new`]).
    pub fn rule(
        &self,
        start: &EventTime,
        zones: &impl TimeZones,
    ) -> Result<RecurrenceRule, EventEditError> {
        if !self.weekdays.is_empty() && self.frequency != RepeatFrequency::Weekly {
            return Err(EventEditError::Repeat);
        }
        let first = start_date(start);
        let mut input = RecurrenceRuleInput::new(self.frequency.frequency());
        input.interval = self.interval;
        let mut weekdays = self.weekdays.clone();
        weekdays.sort();
        weekdays.dedup();
        if weekdays != [first.weekday()] {
            input.by_day = weekdays.into_iter().map(WeekdayNum::every).collect();
        }
        input.end = match self.end {
            RepeatEnd::Never => RecurrenceEnd::Forever,
            RepeatEnd::After(count) => RecurrenceEnd::Count(count),
            RepeatEnd::OnDate(last) => {
                if last < first {
                    return Err(EventEditError::Repeat);
                }
                RecurrenceEnd::Until(until_of(last, start, zones)?)
            }
        };
        RecurrenceRule::new(input).map_err(|_| EventEditError::Repeat)
    }
}

/// Répétition saisie dans le dialogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repeat {
    /// Ne se répète pas.
    Never,
    Simple(SimpleRepeat),
    /// Garder la répétition de l'événement modifié (règle personnalisée,
    /// dates ajoutées) ; ne se répète pas pour un nouvel événement.
    Keep,
}

/// Répétition d'un événement telle que l'interface la présente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepeatView {
    Never,
    Simple(SimpleRepeat),
    /// Règle que le choix simple ne sait pas dire, présentée au mieux :
    /// sa fréquence (`None` sans règle, dates ajoutées seulement), son
    /// intervalle et sa fin.
    Custom {
        frequency: Option<Frequency>,
        interval: u32,
        end: RepeatEnd,
    },
}

/// Répétition de l'événement `event` : simple si sa règle se ramène au
/// choix simple, personnalisée sinon.
#[must_use]
pub fn repeat_view(event: &Event, zones: &impl TimeZones) -> RepeatView {
    let input = event.input();
    rule_repeat_view(
        input.rule.as_ref(),
        !input.rdates.is_empty(),
        &input.start,
        zones,
    )
}

/// Répétition d'une série qui commence à `start` (début d'un événement,
/// échéance d'une tâche), de règle `rule`, avec ou sans dates ajoutées
/// (`with_rdates`) : simple si la règle se ramène au choix simple,
/// personnalisée sinon.
#[must_use]
pub fn rule_repeat_view(
    rule: Option<&RecurrenceRule>,
    with_rdates: bool,
    start: &EventTime,
    zones: &impl TimeZones,
) -> RepeatView {
    let Some(rule) = rule else {
        return if !with_rdates {
            RepeatView::Never
        } else {
            RepeatView::Custom {
                frequency: None,
                interval: 1,
                end: RepeatEnd::Never,
            }
        };
    };
    let parts = rule.parts();
    let end = match &parts.end {
        RecurrenceEnd::Forever => RepeatEnd::Never,
        RecurrenceEnd::Count(count) => RepeatEnd::After(*count),
        RecurrenceEnd::Until(until) => RepeatEnd::OnDate(until_date(until, start, zones)),
    };
    let custom = RepeatView::Custom {
        frequency: Some(parts.frequency),
        interval: parts.interval,
        end,
    };
    let Some(frequency) = RepeatFrequency::of(parts.frequency) else {
        return custom;
    };
    let other_parts = !(parts.by_second.is_empty()
        && parts.by_minute.is_empty()
        && parts.by_hour.is_empty()
        && parts.by_month_day.is_empty()
        && parts.by_year_day.is_empty()
        && parts.by_week_no.is_empty()
        && parts.by_month.is_empty()
        && parts.by_set_pos.is_empty());
    if other_parts || with_rdates {
        return custom;
    }
    let mut weekdays = Vec::new();
    if !parts.by_day.is_empty() {
        if frequency != RepeatFrequency::Weekly || parts.by_day.iter().any(|d| d.ordinal.is_some())
        {
            return custom;
        }
        weekdays = parts.by_day.iter().map(|d| d.weekday).collect();
        weekdays.sort();
        weekdays.dedup();
        // Le début de semaine ne compte que pour plusieurs jours, une
        // semaine sur plusieurs.
        if weekdays.len() > 1 && parts.interval > 1 && parts.week_start != Weekday::Monday {
            return custom;
        }
        if weekdays == [start_date(start).weekday()] {
            weekdays.clear();
        }
    }
    RepeatView::Simple(SimpleRepeat {
        frequency,
        interval: parts.interval,
        weekdays,
        end,
    })
}

/// Jour (heure murale) d'un début : la date d'une journée entière, le jour
/// de l'heure murale sinon.
#[must_use]
pub fn start_date(start: &EventTime) -> Date {
    match start {
        EventTime::Date(date) => *date,
        EventTime::Floating(local) | EventTime::Utc(local) | EventTime::Zoned { local, .. } => {
            local.date()
        }
    }
}

/// `UNTIL` d'une répétition qui finit le jour `last` compris, pour un
/// début `start`.
fn until_of(
    last: Date,
    start: &EventTime,
    zones: &impl TimeZones,
) -> Result<EventTime, EventEditError> {
    let end_of_day = DateTime::new(
        last,
        Time::new(23, 59, 59).map_err(|_| EventError::OutOfRange)?,
    );
    Ok(match start {
        EventTime::Date(_) => EventTime::Date(last),
        EventTime::Floating(_) => EventTime::Floating(end_of_day),
        EventTime::Utc(_) => EventTime::Utc(end_of_day),
        EventTime::Zoned { zone, .. } => EventTime::Utc(
            zoned_instant(zones, zone, end_of_day)
                .map_err(EventError::from)?
                .to_utc(),
        ),
    })
}

/// Règle `rule` d'un événement dont le début passe de `old_start` à
/// `new_start` : gardée telle quelle, sauf une fin (`UNTIL`) qui n'aurait
/// plus la forme du début (journée entière, flottant, UTC), réécrite au
/// même dernier jour.
pub(crate) fn retimed_rule(
    rule: RecurrenceRule,
    old_start: &EventTime,
    new_start: &EventTime,
    zones: &impl TimeZones,
) -> Result<RecurrenceRule, EventEditError> {
    let RecurrenceEnd::Until(until) = rule.end() else {
        return Ok(rule);
    };
    let fits = match new_start {
        EventTime::Date(_) => matches!(until, EventTime::Date(_)),
        EventTime::Floating(_) => matches!(until, EventTime::Floating(_)),
        EventTime::Utc(_) | EventTime::Zoned { .. } => matches!(until, EventTime::Utc(_)),
    };
    if fits {
        return Ok(rule);
    }
    let last = until_date(until, old_start, zones);
    let mut parts = rule.parts().clone();
    parts.end = RecurrenceEnd::Until(until_of(last, new_start, zones)?);
    RecurrenceRule::new(parts).map_err(|_| EventEditError::Repeat)
}

/// Dernier jour d'une répétition qui finit à `until` (`UNTIL`), pour un
/// début `start` : une heure UTC est lue dans le fuseau du début (en UTC
/// si ce fuseau est inconnu).
fn until_date(until: &EventTime, start: &EventTime, zones: &impl TimeZones) -> Date {
    match (until, start) {
        (EventTime::Utc(utc), EventTime::Zoned { zone, .. }) => zones
            .to_local(zone, Instant::from_utc(*utc))
            .map_or(utc.date(), |local| local.local.date()),
        _ => start_date(until),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::event::EventInput;
    use crate::calendar::event::tests::{ZoneTable, day, paris, wall};

    fn rule_input(
        frequency: Frequency,
        edit: impl FnOnce(&mut RecurrenceRuleInput),
    ) -> RecurrenceRule {
        let mut input = RecurrenceRuleInput::new(frequency);
        edit(&mut input);
        RecurrenceRule::new(input).unwrap()
    }

    /// Mardi 3 juin 2025 à 10 h (Paris), avec la règle `rule`.
    fn tuesday(rule: Option<RecurrenceRule>) -> Event {
        let mut input = EventInput::new("r@norelly", paris(wall(day(2025, 6, 3), 10, 0)));
        input.rule = rule;
        Event::new(input, &ZoneTable).unwrap()
    }

    fn simple(
        frequency: RepeatFrequency,
        interval: u32,
        weekdays: Vec<Weekday>,
        end: RepeatEnd,
    ) -> RepeatView {
        RepeatView::Simple(SimpleRepeat {
            frequency,
            interval,
            weekdays,
            end,
        })
    }

    #[test]
    fn regles_simples_presentees() {
        assert_eq!(repeat_view(&tuesday(None), &ZoneTable), RepeatView::Never);
        let daily = rule_input(Frequency::Daily, |_| {});
        assert_eq!(
            repeat_view(&tuesday(Some(daily)), &ZoneTable),
            simple(RepeatFrequency::Daily, 1, vec![], RepeatEnd::Never)
        );
        // Le seul jour du début : « chaque semaine le mardi ».
        let weekly = rule_input(Frequency::Weekly, |r| {
            r.by_day = vec![WeekdayNum::every(Weekday::Tuesday)];
            r.end = RecurrenceEnd::Count(10);
        });
        assert_eq!(
            repeat_view(&tuesday(Some(weekly)), &ZoneTable),
            simple(RepeatFrequency::Weekly, 1, vec![], RepeatEnd::After(10))
        );
        // Plusieurs jours, triés, toutes les deux semaines.
        let weekly = rule_input(Frequency::Weekly, |r| {
            r.interval = 2;
            r.by_day = vec![
                WeekdayNum::every(Weekday::Thursday),
                WeekdayNum::every(Weekday::Tuesday),
            ];
        });
        assert_eq!(
            repeat_view(&tuesday(Some(weekly)), &ZoneTable),
            simple(
                RepeatFrequency::Weekly,
                2,
                vec![Weekday::Tuesday, Weekday::Thursday],
                RepeatEnd::Never
            )
        );
        // Fin en UTC : le jour dans le fuseau du début (23:30 UTC le 30
        // juin = 1er juillet à Paris, +1 ici).
        let monthly = rule_input(Frequency::Monthly, |r| {
            r.end = RecurrenceEnd::Until(EventTime::Utc(wall(day(2025, 6, 30), 23, 30)));
        });
        assert_eq!(
            repeat_view(&tuesday(Some(monthly)), &ZoneTable),
            simple(
                RepeatFrequency::Monthly,
                1,
                vec![],
                RepeatEnd::OnDate(day(2025, 7, 1))
            )
        );
        let yearly = rule_input(Frequency::Yearly, |r| r.interval = 3);
        assert_eq!(
            repeat_view(&tuesday(Some(yearly)), &ZoneTable),
            simple(RepeatFrequency::Yearly, 3, vec![], RepeatEnd::Never)
        );
    }

    #[test]
    fn regles_personnalisees_presentees_au_mieux() {
        let custom = |frequency, interval, end| RepeatView::Custom {
            frequency,
            interval,
            end,
        };
        // Le deuxième mardi du mois.
        let ranked = rule_input(Frequency::Monthly, |r| {
            r.by_day = vec![WeekdayNum::nth(2, Weekday::Tuesday)];
        });
        assert_eq!(
            repeat_view(&tuesday(Some(ranked)), &ZoneTable),
            custom(Some(Frequency::Monthly), 1, RepeatEnd::Never)
        );
        // Jours de la semaine d'une règle quotidienne.
        let workdays = rule_input(Frequency::Daily, |r| {
            r.by_day = vec![WeekdayNum::every(Weekday::Monday)];
            r.end = RecurrenceEnd::Count(4);
        });
        assert_eq!(
            repeat_view(&tuesday(Some(workdays)), &ZoneTable),
            custom(Some(Frequency::Daily), 1, RepeatEnd::After(4))
        );
        let hourly = rule_input(Frequency::Hourly, |r| r.interval = 2);
        assert_eq!(
            repeat_view(&tuesday(Some(hourly)), &ZoneTable),
            custom(Some(Frequency::Hourly), 2, RepeatEnd::Never)
        );
        let by_month = rule_input(Frequency::Yearly, |r| r.by_month = vec![6]);
        assert_eq!(
            repeat_view(&tuesday(Some(by_month)), &ZoneTable),
            custom(Some(Frequency::Yearly), 1, RepeatEnd::Never)
        );
        // Semaine commençant le dimanche, utile ici : personnalisée.
        let sunday = rule_input(Frequency::Weekly, |r| {
            r.interval = 2;
            r.by_day = vec![
                WeekdayNum::every(Weekday::Tuesday),
                WeekdayNum::every(Weekday::Sunday),
            ];
            r.week_start = Weekday::Sunday;
        });
        assert_eq!(
            repeat_view(&tuesday(Some(sunday)), &ZoneTable),
            custom(Some(Frequency::Weekly), 2, RepeatEnd::Never)
        );
        // Sans effet (une semaine sur une) : simple.
        let sunday = rule_input(Frequency::Weekly, |r| r.week_start = Weekday::Sunday);
        assert_eq!(
            repeat_view(&tuesday(Some(sunday)), &ZoneTable),
            simple(RepeatFrequency::Weekly, 1, vec![], RepeatEnd::Never)
        );
        // Dates ajoutées.
        let mut input = tuesday(Some(rule_input(Frequency::Daily, |_| {}))).into_input();
        input.rdates = vec![paris(wall(day(2025, 6, 20), 10, 0))];
        assert_eq!(
            repeat_view(&Event::new(input.clone(), &ZoneTable).unwrap(), &ZoneTable),
            custom(Some(Frequency::Daily), 1, RepeatEnd::Never)
        );
        input.rule = None;
        assert_eq!(
            repeat_view(&Event::new(input, &ZoneTable).unwrap(), &ZoneTable),
            custom(None, 1, RepeatEnd::Never)
        );
    }

    #[test]
    fn regle_construite_depuis_le_choix() {
        let start = paris(wall(day(2025, 6, 3), 10, 0));
        let mut choice = SimpleRepeat::new(RepeatFrequency::Weekly);
        choice.weekdays = vec![Weekday::Tuesday];
        choice.end = RepeatEnd::After(10);
        let rule = choice.rule(&start, &ZoneTable).unwrap();
        // Le jour du début seul : la règle suit le début.
        assert!(rule.parts().by_day.is_empty());
        assert_eq!(rule.end(), &RecurrenceEnd::Count(10));

        choice.weekdays = vec![Weekday::Thursday, Weekday::Tuesday, Weekday::Thursday];
        choice.interval = 2;
        let rule = choice.rule(&start, &ZoneTable).unwrap();
        assert_eq!(
            rule.parts().by_day,
            vec![
                WeekdayNum::every(Weekday::Tuesday),
                WeekdayNum::every(Weekday::Thursday)
            ]
        );
        assert_eq!(rule.parts().interval, 2);

        // Jusqu'au 30 juin compris : 23:59:59 à Paris, en UTC.
        let mut monthly = SimpleRepeat::new(RepeatFrequency::Monthly);
        monthly.end = RepeatEnd::OnDate(day(2025, 6, 30));
        let rule = monthly.rule(&start, &ZoneTable).unwrap();
        let last = DateTime::new(day(2025, 6, 30), Time::new(22, 59, 59).unwrap());
        assert_eq!(rule.end(), &RecurrenceEnd::Until(EventTime::Utc(last)));
        // Journée entière : la date ; flottant : la fin du jour flottante.
        let rule = monthly
            .rule(&EventTime::Date(day(2025, 6, 3)), &ZoneTable)
            .unwrap();
        assert_eq!(
            rule.end(),
            &RecurrenceEnd::Until(EventTime::Date(day(2025, 6, 30)))
        );
        let floating = EventTime::Floating(wall(day(2025, 6, 3), 10, 0));
        let rule = monthly.rule(&floating, &ZoneTable).unwrap();
        let end_of_day = DateTime::new(day(2025, 6, 30), Time::new(23, 59, 59).unwrap());
        assert_eq!(
            rule.end(),
            &RecurrenceEnd::Until(EventTime::Floating(end_of_day))
        );
        let utc = EventTime::Utc(wall(day(2025, 6, 3), 10, 0));
        assert_eq!(
            monthly.rule(&utc, &ZoneTable).unwrap().end(),
            &RecurrenceEnd::Until(EventTime::Utc(end_of_day))
        );
        // La règle construite se relit à l'identique.
        let mut input = EventInput::new("r@norelly", start.clone());
        input.rule = Some(choice.rule(&start, &ZoneTable).unwrap());
        assert_eq!(
            repeat_view(&Event::new(input, &ZoneTable).unwrap(), &ZoneTable),
            RepeatView::Simple(SimpleRepeat {
                weekdays: vec![Weekday::Tuesday, Weekday::Thursday],
                ..choice
            })
        );
    }

    #[test]
    fn choix_refuses() {
        let start = paris(wall(day(2025, 6, 3), 10, 0));
        let refused = |choice: SimpleRepeat| choice.rule(&start, &ZoneTable);
        let mut days = SimpleRepeat::new(RepeatFrequency::Monthly);
        days.weekdays = vec![Weekday::Monday];
        assert_eq!(refused(days), Err(EventEditError::Repeat));
        let mut before = SimpleRepeat::new(RepeatFrequency::Daily);
        before.end = RepeatEnd::OnDate(day(2025, 6, 2));
        assert_eq!(refused(before), Err(EventEditError::Repeat));
        let mut same_day = SimpleRepeat::new(RepeatFrequency::Daily);
        same_day.end = RepeatEnd::OnDate(day(2025, 6, 3));
        assert!(refused(same_day).is_ok());
        let mut never = SimpleRepeat::new(RepeatFrequency::Daily);
        never.end = RepeatEnd::After(0);
        assert_eq!(refused(never), Err(EventEditError::Repeat));
        let mut wide = SimpleRepeat::new(RepeatFrequency::Daily);
        wide.interval = 0;
        assert_eq!(refused(wide), Err(EventEditError::Repeat));
        // Fuseau inconnu.
        let mars = EventTime::Zoned {
            local: wall(day(2025, 6, 3), 10, 0),
            zone: crate::calendar::time::TimeZoneId::new("Mars/Olympus").unwrap(),
        };
        let mut until = SimpleRepeat::new(RepeatFrequency::Daily);
        until.end = RepeatEnd::OnDate(day(2025, 6, 30));
        assert_eq!(
            until.rule(&mars, &ZoneTable),
            Err(EventEditError::Event(EventError::UnknownTimeZone))
        );
    }

    #[test]
    fn jour_du_debut() {
        assert_eq!(
            start_date(&EventTime::Date(day(2025, 6, 3))),
            day(2025, 6, 3)
        );
        assert_eq!(
            start_date(&paris(wall(day(2025, 6, 3), 0, 30))),
            day(2025, 6, 3)
        );
    }
}
