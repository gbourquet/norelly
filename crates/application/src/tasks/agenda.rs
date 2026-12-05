//! Cas d'usage : les tâches à échéance d'une période de l'agenda, lues par
//! le port de requête des tâches (jamais copiées en événements).
//!
//! Les règles (jour d'échéance, marge, placement, ordre) sont dans
//! `norelly_domain::tasks::agenda`.

use norelly_domain::calendar::expansion::ExpansionRange;
use norelly_domain::calendar::time::TimeZoneId;
use norelly_domain::ports::{StoreError, TaskQuery, TimeZones};
use norelly_domain::tasks::agenda::{
    AgendaTask, DueDays, DueScope, MAX_AGENDA_TASKS, in_period, sort_agenda,
};

/// Cas d'usage : tâches dont l'échéance tombe dans une période.
#[derive(Debug)]
pub struct ReadAgendaTasks<'a, Q, Z> {
    pub query: &'a Q,
    pub zones: &'a Z,
}

impl<Q: TaskQuery, Z: TimeZones> ReadAgendaTasks<'_, Q, Z> {
    /// Tâches, faites ou non, dont l'échéance tombe dans `range` (de minuit
    /// à minuit dans `zone`, le fuseau de l'utilisateur), dans l'ordre de
    /// l'agenda ; au plus [`MAX_AGENDA_TASKS`] lues, les plus proches du
    /// début de la période, une lecture tronquée étant journalisée (la
    /// borne seule, rien des tâches).
    pub async fn execute(
        &self,
        range: ExpansionRange,
        zone: &TimeZoneId,
    ) -> Result<Vec<AgendaTask>, StoreError> {
        let due = self
            .query
            .tasks_due(DueDays::around(range), DueScope::All, None)
            .await?;
        if due.truncated() {
            tracing::warn!(
                max = MAX_AGENDA_TASKS,
                "trop de tâches à échéance : les plus lointaines ne paraissent pas dans l'agenda"
            );
        }
        let mut tasks: Vec<AgendaTask> = due
            .tasks
            .into_iter()
            .filter_map(|stored| in_period(stored, range, zone, self.zones))
            .collect();
        sort_agenda(&mut tasks);
        Ok(tasks)
    }
}

#[cfg(test)]
mod tests;
