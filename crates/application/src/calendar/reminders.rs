//! Rappels de l'agenda (ADR-018) : passage du planificateur (rappels dus
//! depuis le dernier passage, reports échus), prochain réveil, rappels
//! présentés, report et acquittement ; planificateur tokio
//! ([`run_scheduler`]).
//!
//! Les règles (échéances, rattrapage borné, présentation plafonnée, durée
//! d'un report) sont dans `norelly_domain::calendar::reminder`. Les
//! rappels ne sonnent que pendant que l'application tourne : aucun
//! processus résident. L'instant courant est reçu en paramètre (une
//! fonction pour le planificateur), jamais lu ici.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use norelly_domain::calendar::cost::{ExpansionBudget, expansion_cost};
use norelly_domain::calendar::expansion::{Expansion, ExpansionRange, OccurrenceLimit};
use norelly_domain::calendar::reminder::{
    DueReminder, PendingReminder, REMINDER_LOOKAHEAD_SECONDS, ReminderKey, SnoozeDelay,
    catch_up_from, due_reminders, next_reminder, next_wake, oldest_presented, presented,
    reminder_scan_range,
};
use norelly_domain::calendar::reply::hidden_from_agenda;
use norelly_domain::calendar::time::{Instant, TimeZoneId};
use norelly_domain::ports::{
    CalendarEntry, CalendarQuery, RecurrenceExpander, ReminderStore, StoreError,
};
use tokio::sync::Notify;

use super::off_runtime;

/// Attente maximale entre deux regards sur l'horloge : une mise en veille
/// du poste ou une horloge changée est rattrapée au plus tard après ce
/// délai.
pub const MAX_SCHEDULER_SLEEP: Duration = Duration::from_secs(60);

/// Un rappel à présenter : l'occurrence, son échéance, le titre de son
/// événement (texte brut) et s'il dure toute la journée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderView {
    pub key: ReminderKey,
    pub fire_at: Instant,
    pub title: String,
    pub all_day: bool,
}

/// Rappels présentés, et ceux comptés sans être listés.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReminderList {
    /// Les plus récents d'abord.
    pub reminders: Vec<ReminderView>,
    pub omitted: usize,
}

/// Rappels de l'agenda : lecture des événements, calcul des occurrences,
/// état des rappels.
#[derive(Debug)]
pub struct Reminders<Q, X, R> {
    pub query: Q,
    pub expander: X,
    pub store: R,
}

impl<Q: CalendarQuery, X: RecurrenceExpander + Clone + 'static, R: ReminderStore>
    Reminders<Q, X, R>
{
    /// Objets des agendas affichés qui recoupent `range`, avec leurs
    /// occurrences : un passage, dans son budget, hors du runtime async.
    /// Une série impossible à développer ou hors du budget est ignorée
    /// (elle ne sonne pas ; les vues la signalent).
    async fn expanded(
        &self,
        range: ExpansionRange,
        zone: &TimeZoneId,
    ) -> Result<Vec<(CalendarEntry, Expansion)>, StoreError> {
        let mut objects = self.query.objects_in(range).await?;
        // Une invitation refusée ne sonne pas.
        objects.retain(|entry| !hidden_from_agenda(&entry.object));
        let costs: Vec<u64> = objects
            .iter()
            .map(|entry| expansion_cost(&entry.object, range))
            .collect();
        let chosen = ExpansionBudget::default().select(&costs);
        let zone = zone.clone();
        off_runtime(&self.expander, move |expander| {
            objects
                .into_iter()
                .zip(chosen)
                .filter(|(_, chosen)| *chosen)
                .filter_map(|(entry, _)| {
                    let expansion = expander
                        .expand(&entry.object, range, OccurrenceLimit::MAX, &zone)
                        .ok()?;
                    Some((entry, expansion))
                })
                .collect()
        })
        .await
    }

    /// Rappels des agendas affichés dus dans `]after, until]`, un par
    /// occurrence ; dates seules et heures flottantes lues dans `zone`.
    async fn due_between(
        &self,
        after: Instant,
        until: Instant,
        zone: &TimeZoneId,
    ) -> Result<Vec<DueReminder>, StoreError> {
        if until <= after {
            return Ok(Vec::new());
        }
        let Ok(range) = reminder_scan_range(after, until) else {
            return Ok(Vec::new());
        };
        let mut due = Vec::new();
        for (entry, expansion) in self.expanded(range, zone).await? {
            due.extend(due_reminders(
                entry.calendar,
                &entry.object,
                &expansion.occurrences,
                after,
                until,
            ));
        }
        Ok(due)
    }

    /// Prochaine échéance d'un rappel après `now`, d'ici l'horizon de
    /// recherche.
    async fn next_due(
        &self,
        now: Instant,
        zone: &TimeZoneId,
    ) -> Result<Option<Instant>, StoreError> {
        let horizon = Instant::saturating_from_unix_seconds(
            now.unix_seconds()
                .saturating_add(REMINDER_LOOKAHEAD_SECONDS),
        );
        let Ok(range) = reminder_scan_range(now, horizon) else {
            return Ok(None);
        };
        let mut next: Option<Instant> = None;
        for (entry, expansion) in self.expanded(range, zone).await? {
            if let Some(at) = next_reminder(&entry.object, &expansion.occurrences, now) {
                next = Some(next.map_or(at, |n| n.min(at)));
            }
        }
        Ok(next)
    }

    /// Rappel présenté de l'occurrence `key` ; `None` si son événement
    /// n'existe plus (le rappel est alors acquitté).
    async fn view(
        &self,
        key: ReminderKey,
        fire_at: Instant,
    ) -> Result<Option<ReminderView>, StoreError> {
        let Some(object) = self.query.object(key.calendar, &key.uid).await? else {
            self.store.dismiss_reminder(&key).await?;
            return Ok(None);
        };
        let Some(event) = object.master().or_else(|| object.overrides().first()) else {
            return Ok(None);
        };
        let input = event.input();
        Ok(Some(ReminderView {
            title: input.title.clone(),
            all_day: event.is_all_day(),
            key,
            fire_at,
        }))
    }

    /// Passage du planificateur à l'instant `now` : les rappels dus depuis
    /// le dernier passage (borné à une semaine ; rien au premier passage)
    /// sont enregistrés, les plus anciens oubliés. Renvoie les rappels à
    /// signaler : nouveaux, ou dont le report a pris fin.
    pub async fn tick(
        &self,
        now: Instant,
        zone: &TimeZoneId,
    ) -> Result<Vec<ReminderView>, StoreError> {
        let watermark = self.store.reminder_watermark().await?;
        let from = catch_up_from(watermark, now);
        let due = self.due_between(from, now, zone).await?;
        let recorded = self.store.record_due_reminders(&due, now).await?;
        self.store
            .forget_reminders_before(oldest_presented(now))
            .await?;
        let mut fresh: Vec<(ReminderKey, Instant)> = recorded
            .into_iter()
            .map(|due| (due.key, due.fire_at))
            .collect();
        if let Some(mark) = watermark.filter(|mark| *mark < now) {
            for pending in self.store.pending_reminders().await? {
                if pending.woke_between(mark, now) && fresh.iter().all(|(k, _)| *k != pending.key) {
                    fresh.push((pending.key, pending.fire_at));
                }
            }
        }
        let mut views = Vec::new();
        for (key, fire_at) in fresh {
            views.extend(self.view(key, fire_at).await?);
        }
        Ok(views)
    }

    /// Prochain réveil du planificateur à l'instant `now` : prochaine
    /// échéance d'un rappel ou fin d'un report, au plus tard à l'horizon
    /// de recherche.
    pub async fn next_wake(&self, now: Instant, zone: &TimeZoneId) -> Result<Instant, StoreError> {
        let next = self.next_due(now, zone).await?;
        let snoozes: Vec<Instant> = self
            .store
            .pending_reminders()
            .await?
            .into_iter()
            .filter_map(|pending| pending.snoozed_until)
            .collect();
        Ok(next_wake(now, next.into_iter().chain(snoozes)))
    }

    /// Rappels présentés à l'instant `now` (manqués compris) : actifs,
    /// récents, plafonnés ; ceux d'un événement supprimé sont acquittés.
    pub async fn active(&self, now: Instant) -> Result<ReminderList, StoreError> {
        let shown = presented(self.store.pending_reminders().await?, now);
        let mut list = ReminderList {
            reminders: Vec::new(),
            omitted: shown.omitted,
        };
        for PendingReminder { key, fire_at, .. } in shown.reminders {
            list.reminders.extend(self.view(key, fire_at).await?);
        }
        Ok(list)
    }

    /// Reporte le rappel de l'occurrence `key` de `delay` à partir de
    /// `now` ; `false` s'il n'est pas (ou plus) enregistré.
    pub async fn snooze(
        &self,
        key: &ReminderKey,
        delay: SnoozeDelay,
        now: Instant,
    ) -> Result<bool, StoreError> {
        self.store.snooze_reminder(key, delay.until(now)).await
    }

    /// Acquitte le rappel de l'occurrence `key`.
    pub async fn dismiss(&self, key: &ReminderKey) -> Result<bool, StoreError> {
        self.store.dismiss_reminder(key).await
    }

    /// Acquitte tous les rappels présentés à l'instant `now` (pas ceux
    /// reportés) ; renvoie leur nombre.
    pub async fn dismiss_all(&self, now: Instant) -> Result<usize, StoreError> {
        let mut count = 0;
        for pending in self.store.pending_reminders().await? {
            if pending.is_active(now) && self.store.dismiss_reminder(&pending.key).await? {
                count += 1;
            }
        }
        Ok(count)
    }
}

/// Pilotage du planificateur : fuseau de l'utilisateur, et réveil quand
/// les événements changent.
#[derive(Debug)]
pub struct ReminderControl {
    zone: Mutex<TimeZoneId>,
    changed: Notify,
}

impl ReminderControl {
    #[must_use]
    pub fn new(zone: TimeZoneId) -> Self {
        Self {
            zone: Mutex::new(zone),
            changed: Notify::new(),
        }
    }

    /// Fuseau de l'utilisateur en cours.
    #[must_use]
    pub fn zone(&self) -> TimeZoneId {
        self.zone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Change le fuseau de l'utilisateur et recalcule.
    pub fn set_zone(&self, zone: TimeZoneId) {
        *self.zone.lock().unwrap_or_else(PoisonError::into_inner) = zone;
        self.changed();
    }

    /// Les événements ou les rappels ont changé : recalcule le prochain
    /// réveil.
    pub fn changed(&self) {
        self.changed.notify_one();
    }
}

/// Planificateur des rappels, sans fin : à chaque réveil, un passage
/// ([`Reminders::tick`]) dont les rappels à signaler sont passés à
/// `emit`, puis attente du prochain réveil ([`Reminders::next_wake`]),
/// par tranches d'au plus [`MAX_SCHEDULER_SLEEP`], interrompue quand
/// les événements changent ([`ReminderControl::changed`]). Une erreur
/// de lecture est journalisée et le passage refait après la même attente.
pub async fn run_scheduler<Q, X, R>(
    reminders: Arc<Reminders<Q, X, R>>,
    control: Arc<ReminderControl>,
    now: impl Fn() -> Instant + Send,
    mut emit: impl FnMut(Vec<ReminderView>) + Send,
) where
    Q: CalendarQuery,
    X: RecurrenceExpander + Clone + 'static,
    R: ReminderStore,
{
    loop {
        let zone = control.zone();
        let wake = match reminders.tick(now(), &zone).await {
            Ok(fresh) => {
                if !fresh.is_empty() {
                    emit(fresh);
                }
                reminders.next_wake(now(), &zone).await
            }
            Err(e) => Err(e),
        };
        let wake = wake.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "rappels de l'agenda : lecture impossible");
            let retry = i64::try_from(MAX_SCHEDULER_SLEEP.as_secs()).unwrap_or(60);
            Instant::saturating_from_unix_seconds(now().unix_seconds().saturating_add(retry))
        });
        loop {
            let remaining = wake.unix_seconds().saturating_sub(now().unix_seconds());
            if remaining <= 0 {
                break;
            }
            let pause = Duration::from_secs(remaining.unsigned_abs()).min(MAX_SCHEDULER_SLEEP);
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                () = control.changed.notified() => break,
            }
        }
    }
}

#[cfg(test)]
mod tests;
