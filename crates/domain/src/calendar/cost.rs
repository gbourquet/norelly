//! Coût du calcul des occurrences d'un objet, et budget d'un passage
//! (ADR-018).
//!
//! L'adaptateur du port [`crate::ports::RecurrenceExpander`]
//! (`calcard-next`) avance une règle pas à pas : une période de la règle
//! (une seconde, une minute… un an, fois l'intervalle) à la fois, depuis
//! le début de la série, ou, pour une série sans `COUNT`, depuis au plus
//! [`MAX_REBASE_LEAD_SECONDS`] et une période avant la période demandée
//! (moins la durée d'une occurrence). À chaque pas il parcourt les
//! occurrences possibles de la période
//! ([`RecurrenceRule::candidates_per_period`]) ; une règle plus fine que
//! le jour filtrée par `BYHOUR`, `BYMINUTE` ou `BYSECOND` avance d'un pas
//! (ou d'une minute, d'une heure) jusqu'à la prochaine heure admise. Après
//! la période, il cherche encore l'occurrence suivante, jusqu'à
//! [`MAX_EMPTY_PERIODS`] périodes vides.
//!
//! [`expansion_cost`] majore ce travail, en pas d'environ 5 ns (release) :
//! [`CALL_COST`] par objet, chaque période traversée (pas ou période vide)
//! selon la fréquence ([`period_cost`]), [`CANDIDATE_COST`] par
//! occurrence possible d'une période qui peut en avoir. Une règle dont ce
//! modèle ne borne pas l'écart entre deux occurrences a un coût infini
//! (`u64::MAX`) : plus fine que le jour avec `BYMONTHDAY`, `BYYEARDAY` ou
//! `BYSETPOS`, ou filtrée par l'heure (la minute) avec un intervalle qui ne
//! divise pas la minute (l'heure).
//!
//! Un passage (vue, page du planning, page de recherche, passage du
//! planificateur des rappels) calcule d'abord les objets les moins
//! coûteux, tant que leur somme tient dans [`MAX_EXPANSION_COST`]
//! ([`ExpansionBudget`]) ; les autres sont signalés en échec, sans calcul.

use super::event::{EventEnd, EventInput, EventTime};
use super::expansion::ExpansionRange;
use super::object::CalendarObject;
use super::recurrence::{Frequency, RecurrenceEnd, RecurrenceRule};
use super::time::SECONDS_PER_DAY;

/// Budget d'un passage, en pas (voir le module) : au plus 0,2 s de calcul
/// en release au pire mesuré ; une série usuelle coûte de 1 000 à 20 000
/// pas sur une vue mois.
pub const MAX_EXPANSION_COST: u64 = 20_000_000;

/// Coût fixe du calcul d'un objet (environ 5 µs).
pub const CALL_COST: u64 = 1000;

/// Coût d'une occurrence possible engendrée (environ 250 ns : date et
/// fuseau calculés, puis comparés à la période).
pub const CANDIDATE_COST: u64 = 50;

/// Avance maximale, avant la période demandée (moins la durée d'une
/// occurrence et une période de la règle), du début d'une série sans
/// `COUNT` que l'adaptateur fait partir plus tard : contrat du port
/// [`crate::ports::RecurrenceExpander`].
pub const MAX_REBASE_LEAD_SECONDS: i64 = 9 * SECONDS_PER_DAY;

/// Périodes vides parcourues au plus par l'adaptateur pour chercher une
/// occurrence suivante (`MAX_ITER_LOOP` de `calcard-next`).
pub const MAX_EMPTY_PERIODS: u64 = 100_000;

/// Écart entre une heure murale et un instant (décalage UTC), et marge.
const SLACK_SECONDS: i64 = SECONDS_PER_DAY;

/// Majorant du travail de calcul des occurrences de `object` sur `range`,
/// en pas (voir le module) ; `u64::MAX` si une règle n'est pas bornée.
#[must_use]
pub fn expansion_cost(object: &CalendarObject, range: ExpansionRange) -> u64 {
    let events = object.master().into_iter().chain(object.overrides());
    let mut cost = CALL_COST;
    for event in events {
        let input = event.input();
        let dates = len(input.rdates.len()).saturating_add(len(input.exdates.len()));
        cost = cost
            .saturating_add(CANDIDATE_COST)
            .saturating_add(dates.saturating_mul(CANDIDATE_COST));
        if let Some(rule) = &input.rule {
            cost = cost.saturating_add(rule_cost(input, rule, range));
        }
    }
    cost
}

/// Coût d'une période traversée, selon la fréquence : un pas d'une règle
/// plus fine que le jour, le jour, la semaine, le mois ou l'année (tables
/// du mois ou de l'année recalculées).
#[must_use]
pub const fn period_cost(frequency: Frequency) -> u64 {
    match frequency {
        Frequency::Secondly | Frequency::Minutely | Frequency::Hourly => 1,
        Frequency::Daily => 10,
        Frequency::Weekly => 20,
        Frequency::Monthly | Frequency::Yearly => 70,
    }
}

/// Travail de la règle `rule` de l'événement `input` sur `range`.
fn rule_cost(input: &EventInput, rule: &RecurrenceRule, range: ExpansionRange) -> u64 {
    let Some(gap) = max_gap(input, rule) else {
        return u64::MAX;
    };
    let interval = i64::from(rule.parts().interval);
    let (shortest, longest) = match rule.frequency() {
        Frequency::Secondly => (1, 1),
        Frequency::Minutely => (60, 60),
        Frequency::Hourly => (3600, 3600),
        Frequency::Daily => (SECONDS_PER_DAY, SECONDS_PER_DAY),
        Frequency::Weekly => (7 * SECONDS_PER_DAY, 7 * SECONDS_PER_DAY),
        Frequency::Monthly => (28 * SECONDS_PER_DAY, 31 * SECONDS_PER_DAY),
        Frequency::Yearly => (365 * SECONDS_PER_DAY, 366 * SECONDS_PER_DAY),
    };
    let (shortest, longest) = (shortest * interval, longest * interval);

    let start = wall_seconds(&input.start);
    let mut last = range.end().unix_seconds();
    if let RecurrenceEnd::Until(until) = rule.end() {
        last = last.min(wall_seconds(until).saturating_add(SLACK_SECONDS));
    }
    let last = last.saturating_add(SLACK_SECONDS);
    let from_start = start.saturating_sub(SLACK_SECONDS);
    let first = match rule.end() {
        RecurrenceEnd::Count(_) => from_start,
        _ => from_start.max(
            range
                .start()
                .unix_seconds()
                .saturating_sub(length(input))
                .saturating_sub(MAX_REBASE_LEAD_SECONDS)
                .saturating_sub(longest)
                .saturating_sub(SLACK_SECONDS),
        ),
    };
    let span = u64::try_from(last.saturating_sub(first).max(0) / shortest).unwrap_or(u64::MAX);
    // Périodes qui peuvent avoir des occurrences.
    let mut full = span.saturating_add(2);
    let mut with_candidates = full;
    if let RecurrenceEnd::Count(count) = rule.end() {
        // Chaque occurrence est à au plus `gap` périodes vides de la
        // précédente.
        let count = u64::from(*count).saturating_add(1);
        full = full.min(
            gap.saturating_add(1)
                .saturating_mul(count)
                .saturating_add(1),
        );
        with_candidates = full.min(count.saturating_add(1));
    }
    // Puis l'occurrence suivante, cherchée après la période.
    let traversed = full.saturating_add(gap).saturating_add(1);
    if rule.frequency().is_sub_daily() {
        // Seuls les pas d'une heure admise ont des occurrences.
        let per_day = u64::try_from(SECONDS_PER_DAY / shortest)
            .unwrap_or(1)
            .max(1);
        let days = traversed / per_day + 2;
        with_candidates = with_candidates.min(days.saturating_mul(allowed_per_day(rule, shortest)));
    }
    traversed
        .saturating_mul(period_cost(rule.frequency()))
        .saturating_add(
            with_candidates
                .saturating_mul(rule.candidates_per_period())
                .saturating_mul(CANDIDATE_COST),
        )
}

/// Pas admis par jour par `BYHOUR`, `BYMINUTE` et `BYSECOND` d'une règle
/// plus fine que le jour, de pas `step` secondes.
fn allowed_per_day(rule: &RecurrenceRule, step: i64) -> u64 {
    let parts = rule.parts();
    let count = |values: &[u8], all: u64| {
        let mut values = values.to_vec();
        values.sort_unstable();
        values.dedup();
        if values.is_empty() {
            all
        } else {
            len(values.len())
        }
    };
    let per = |unit: i64| u64::try_from(unit / step).unwrap_or(1).max(1);
    let hours = count(&parts.by_hour, 24);
    let in_hour = match rule.frequency() {
        Frequency::Secondly => count(&parts.by_minute, 60) * count(&parts.by_second, 60),
        Frequency::Minutely => count(&parts.by_minute, 60),
        _ => 1,
    };
    (hours * in_hour.min(per(3600))).min(per(SECONDS_PER_DAY))
}

/// Périodes vides au plus entre deux occurrences, comme l'adaptateur les
/// parcourt ; `None` si ce n'est pas borné.
fn max_gap(input: &EventInput, rule: &RecurrenceRule) -> Option<u64> {
    if rule.frequency().is_sub_daily() {
        sub_daily_gap(rule)
    } else {
        Some(calendar_gap(input, rule))
    }
}

/// Écart, en pas, d'une règle plus fine que le jour : au plus un jour de
/// pas jusqu'à la prochaine heure admise (l'intervalle divise la minute,
/// l'heure, le jour, ou les seules secondes, minutes ou heures sont
/// filtrées : leur cycle est d'au plus 60 pas), et un an de jours jusqu'au
/// prochain jour admis par `BYMONTH` (une semaine par `BYDAY` seul).
fn sub_daily_gap(rule: &RecurrenceRule) -> Option<u64> {
    let parts = rule.parts();
    if !parts.by_month_day.is_empty()
        || !parts.by_year_day.is_empty()
        || !parts.by_week_no.is_empty()
        || !parts.by_set_pos.is_empty()
    {
        return None;
    }
    let interval = i64::from(parts.interval);
    let (unit, coarse, fine) = match rule.frequency() {
        Frequency::Secondly => (
            1,
            !parts.by_hour.is_empty() || !parts.by_minute.is_empty(),
            !parts.by_second.is_empty(),
        ),
        Frequency::Minutely => (60, !parts.by_hour.is_empty(), !parts.by_minute.is_empty()),
        _ => (3600, false, !parts.by_hour.is_empty()),
    };
    // Filtrée par une unité plus grossière, la règle avance aussi d'une
    // minute (d'une heure) à la fois : l'intervalle doit diviser cette
    // unité pour que les mêmes heures reviennent chaque jour.
    if coarse && 60 % interval != 0 {
        return None;
    }
    let step = unit * interval;
    let per_day = u64::try_from((SECONDS_PER_DAY + step - 1) / step).unwrap_or(u64::MAX);
    let time_gap = if coarse || fine { per_day.max(60) } else { 0 };
    if parts.by_day.is_empty() && parts.by_month.is_empty() {
        return Some(time_gap);
    }
    if SECONDS_PER_DAY % step == 0 {
        // Un jour de la semaine revient sous sept jours, un mois sous un
        // an.
        let days: u64 = if parts.by_month.is_empty() { 7 } else { 367 };
        Some(time_gap.saturating_add(days.saturating_mul(per_day)))
    } else {
        // Les jours visités changent : seule la borne des périodes vides
        // vaut, chacune à au plus `time_gap` pas de la suivante.
        Some(MAX_EMPTY_PERIODS.saturating_mul(time_gap.saturating_add(1)))
    }
}

/// Périodes vides au plus d'une règle quotidienne ou plus large :
/// quelques-unes pour les formes dont chaque période (ou presque) a une
/// occurrence, [`MAX_EMPTY_PERIODS`] pour les autres (un 30 février n'a
/// jamais d'occurrence).
fn calendar_gap(input: &EventInput, rule: &RecurrenceRule) -> u64 {
    let parts = rule.parts();
    let first_day = match &input.start {
        EventTime::Date(date) => date.day(),
        EventTime::Floating(local) | EventTime::Utc(local) | EventTime::Zoned { local, .. } => {
            local.date().day()
        }
    };
    let ranked_within = |limit: i8| {
        parts
            .by_day
            .iter()
            .all(|d| d.ordinal.is_none_or(|n| (-limit..=limit).contains(&n)))
    };
    let unranked = parts.by_day.iter().all(|d| d.ordinal.is_none());
    let month_days_safe = parts.by_month_day.iter().all(|d| (-28..=28).contains(d));
    let no_days = parts.by_day.is_empty()
        && parts.by_month_day.is_empty()
        && parts.by_year_day.is_empty()
        && parts.by_week_no.is_empty();
    // Le jour du début (29 à 31) manque certains mois, le 29 février
    // certaines années.
    let from_start = if first_day > 28 { 12 } else { 0 };
    let set_pos_within = |limit: u64| {
        parts
            .by_set_pos
            .iter()
            .all(|p| u64::from(p.unsigned_abs()) <= limit)
    };
    let safe = match rule.frequency() {
        Frequency::Daily => {
            parts.interval == 1
                && parts.by_month.is_empty()
                && parts.by_month_day.is_empty()
                && parts.by_set_pos.is_empty()
        }
        Frequency::Weekly => {
            let mut days: Vec<_> = parts.by_day.iter().map(|d| d.weekday).collect();
            days.sort_unstable();
            days.dedup();
            parts.by_month.is_empty() && set_pos_within(u64::try_from(days.len()).unwrap_or(0))
        }
        Frequency::Monthly => {
            parts.by_month.is_empty()
                && if no_days {
                    parts.by_set_pos.is_empty()
                } else if parts.by_month_day.is_empty() {
                    ranked_within(4)
                        && (parts.by_set_pos.is_empty() || (unranked && set_pos_within(4)))
                } else {
                    parts.by_day.is_empty() && month_days_safe && parts.by_set_pos.is_empty()
                }
        }
        _ => {
            parts.by_year_day.is_empty()
                && parts.by_week_no.is_empty()
                && parts.by_set_pos.is_empty()
                && (parts.by_month_day.is_empty() || parts.by_day.is_empty())
                && month_days_safe
                && ranked_within(if parts.by_month.is_empty() { 52 } else { 4 })
        }
    };
    if !safe {
        return MAX_EMPTY_PERIODS;
    }
    match rule.frequency() {
        // Un jour de la semaine revient au plus tard six jours après.
        Frequency::Daily if !parts.by_day.is_empty() => 6,
        Frequency::Monthly | Frequency::Yearly if no_days => from_start,
        _ => 0,
    }
}

/// Durée d'une occurrence, en secondes.
fn length(input: &EventInput) -> i64 {
    match &input.end {
        None if matches!(input.start, EventTime::Date(_)) => SECONDS_PER_DAY,
        None => 0,
        Some(EventEnd::Duration(duration)) => {
            i64::from(duration.days()) * SECONDS_PER_DAY + i64::from(duration.seconds())
        }
        Some(EventEnd::At(end)) => (wall_seconds(end) - wall_seconds(&input.start)).max(0),
    }
}

/// Heure murale, en secondes comme si elle était en UTC.
fn wall_seconds(time: &EventTime) -> i64 {
    match time {
        EventTime::Date(date) => date.days_since_epoch() * SECONDS_PER_DAY,
        EventTime::Floating(local) | EventTime::Utc(local) | EventTime::Zoned { local, .. } => {
            local.seconds_since_epoch()
        }
    }
}

fn len(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Budget de calcul d'un passage, partagé entre ses lectures (les
/// fenêtres d'une page du planning, les périodes d'une recherche).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpansionBudget {
    left: u64,
}

impl ExpansionBudget {
    #[must_use]
    pub const fn new(total: u64) -> Self {
        Self { left: total }
    }

    /// Pas restants.
    #[must_use]
    pub const fn left(self) -> u64 {
        self.left
    }

    /// Calculs admis parmi des objets de coûts `costs` : les moins
    /// coûteux d'abord (à coût égal, dans l'ordre), tant que le budget
    /// restant les couvre ; il en est diminué.
    pub fn select(&mut self, costs: &[u64]) -> Vec<bool> {
        let mut order: Vec<usize> = (0..costs.len()).collect();
        order.sort_by_key(|&rank| (costs[rank], rank));
        let mut chosen = vec![false; costs.len()];
        for rank in order {
            let cost = costs[rank];
            if cost > self.left {
                break;
            }
            self.left -= cost;
            chosen[rank] = true;
        }
        chosen
    }
}

impl Default for ExpansionBudget {
    /// [`MAX_EXPANSION_COST`].
    fn default() -> Self {
        Self::new(MAX_EXPANSION_COST)
    }
}

#[cfg(test)]
mod tests;
