//! Suite de contrat de l'état des rappels de l'agenda ([`ReminderStore`],
//! ADR-018), jouée contre le faux en mémoire ([`InMemoryReminderStore`])
//! et contre SQLite.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::reminder::{
    DueReminder, PendingReminder, ReminderKey, ReminderSource,
};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{ReminderStore, StoreError};
use norelly_domain::tasks::page::TaskId;

// ---------------------------------------------------------------------
// Faux en mémoire
// ---------------------------------------------------------------------

#[derive(Debug, Default)]
struct State {
    watermark: Option<Instant>,
    /// Échéance et fin du report, par occurrence.
    rows: BTreeMap<ReminderKey, (Instant, Option<Instant>)>,
}

/// État des rappels en mémoire.
#[derive(Debug, Default)]
pub struct InMemoryReminderStore {
    state: Mutex<State>,
}

impl InMemoryReminderStore {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ReminderStore for InMemoryReminderStore {
    async fn reminder_watermark(&self) -> Result<Option<Instant>, StoreError> {
        Ok(self.state().watermark)
    }

    async fn record_due_reminders(
        &self,
        due: &[DueReminder],
        until: Instant,
    ) -> Result<Vec<DueReminder>, StoreError> {
        let mut state = self.state();
        let mut recorded = Vec::new();
        for reminder in due {
            let later = state
                .rows
                .get(&reminder.key)
                .is_none_or(|(fire_at, _)| reminder.fire_at > *fire_at);
            if later {
                state
                    .rows
                    .insert(reminder.key.clone(), (reminder.fire_at, None));
                recorded.push(reminder.clone());
            }
        }
        state.watermark = Some(until);
        Ok(recorded)
    }

    async fn pending_reminders(&self) -> Result<Vec<PendingReminder>, StoreError> {
        Ok(self
            .state()
            .rows
            .iter()
            .map(|(key, (fire_at, snoozed_until))| PendingReminder {
                key: key.clone(),
                fire_at: *fire_at,
                snoozed_until: *snoozed_until,
            })
            .collect())
    }

    async fn snooze_reminder(&self, key: &ReminderKey, until: Instant) -> Result<bool, StoreError> {
        Ok(self
            .state()
            .rows
            .get_mut(key)
            .map(|(_, snoozed)| *snoozed = Some(until))
            .is_some())
    }

    async fn dismiss_reminder(&self, key: &ReminderKey) -> Result<bool, StoreError> {
        Ok(self.state().rows.remove(key).is_some())
    }

    async fn forget_reminders_before(&self, before: Instant) -> Result<usize, StoreError> {
        let mut state = self.state();
        let count = state.rows.len();
        state.rows.retain(|_, (fire_at, _)| *fire_at >= before);
        Ok(count - state.rows.len())
    }
}

// ---------------------------------------------------------------------
// Contrat
// ---------------------------------------------------------------------

fn at(seconds: i64) -> Instant {
    Instant::saturating_from_unix_seconds(1_748_851_200 + seconds)
}

fn key(calendar: CalendarId, uid: &str, start: i64) -> ReminderKey {
    ReminderKey {
        source: ReminderSource::Calendar(calendar),
        uid: uid.to_owned(),
        occurrence_start: at(start),
    }
}

fn due(key: &ReminderKey, fire_at: i64) -> DueReminder {
    DueReminder {
        key: key.clone(),
        fire_at: at(fire_at),
    }
}

async fn sorted<S: ReminderStore>(store: &S) -> Result<Vec<PendingReminder>, StoreError> {
    let mut pending = store.pending_reminders().await?;
    pending.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(pending)
}

/// Contrat de l'état des rappels, pour deux agendas existants `a` et `b`
/// et une tâche existante `task` d'un stockage vide.
pub async fn reminder_store_contract<S: ReminderStore>(
    store: &S,
    a: CalendarId,
    b: CalendarId,
    task: TaskId,
) -> Result<(), StoreError> {
    assert_eq!(store.reminder_watermark().await?, None);
    assert_eq!(store.pending_reminders().await?, vec![]);

    let first = key(a, "un@norelly", 3600);
    let second = key(a, "deux@norelly", 7200);
    let recorded = store
        .record_due_reminders(&[due(&first, 0), due(&second, 60)], at(100))
        .await?;
    assert_eq!(recorded, vec![due(&first, 0), due(&second, 60)]);
    assert_eq!(store.reminder_watermark().await?, Some(at(100)));
    let pending = |key: &ReminderKey, fire_at: i64, snoozed: Option<i64>| PendingReminder {
        key: key.clone(),
        fire_at: at(fire_at),
        snoozed_until: snoozed.map(at),
    };
    assert_eq!(
        sorted(store).await?,
        vec![pending(&second, 60, None), pending(&first, 0, None)]
    );

    // Un rappel plus ancien, ou le même, de la même occurrence : ignoré.
    let ignored = store
        .record_due_reminders(&[due(&first, -60), due(&second, 60)], at(200))
        .await?;
    assert_eq!(ignored, vec![]);
    assert_eq!(store.reminder_watermark().await?, Some(at(200)));

    // Report, puis rappel plus tardif : remplace et lève le report.
    assert!(store.snooze_reminder(&first, at(900)).await?);
    assert!(
        !store
            .snooze_reminder(&key(a, "inconnu@norelly", 0), at(900))
            .await?
    );
    assert_eq!(
        sorted(store).await?,
        vec![pending(&second, 60, None), pending(&first, 0, Some(900))]
    );
    let later = store
        .record_due_reminders(&[due(&first, 3000)], at(3000))
        .await?;
    assert_eq!(later, vec![due(&first, 3000)]);
    assert_eq!(
        sorted(store).await?,
        vec![pending(&second, 60, None), pending(&first, 3000, None)]
    );

    // Même UID et même début dans un autre agenda : une autre occurrence.
    let other = key(b, "un@norelly", 3600);
    assert_eq!(
        store
            .record_due_reminders(&[due(&other, 10)], at(3000))
            .await?,
        vec![due(&other, 10)]
    );
    assert_eq!(store.pending_reminders().await?.len(), 3);

    // Rappel d'une tâche, à son échéance : mêmes règles.
    let todo = ReminderKey {
        source: ReminderSource::Task(task),
        uid: "un@norelly".to_owned(),
        occurrence_start: at(3600),
    };
    assert_eq!(
        store
            .record_due_reminders(&[due(&todo, 5)], at(3000))
            .await?,
        vec![due(&todo, 5)]
    );
    assert_eq!(
        store
            .record_due_reminders(&[due(&todo, 5)], at(3000))
            .await?,
        vec![],
        "même rappel ignoré"
    );
    assert!(store.snooze_reminder(&todo, at(4000)).await?);
    assert!(
        store
            .pending_reminders()
            .await?
            .contains(&pending(&todo, 5, Some(4000)))
    );
    assert!(store.dismiss_reminder(&todo).await?);
    assert!(!store.dismiss_reminder(&todo).await?);
    assert!(!store.snooze_reminder(&todo, at(4000)).await?);
    assert_eq!(
        store
            .record_due_reminders(&[due(&todo, 30)], at(3000))
            .await?,
        vec![due(&todo, 30)]
    );
    assert_eq!(store.pending_reminders().await?.len(), 4);

    // Acquittement.
    assert!(store.dismiss_reminder(&first).await?);
    assert!(!store.dismiss_reminder(&first).await?);
    assert_eq!(
        sorted(store).await?,
        vec![
            pending(&second, 60, None),
            pending(&other, 10, None),
            pending(&todo, 30, None)
        ]
    );

    // Oubli des plus anciens, reportés compris, tâches comprises.
    assert!(store.snooze_reminder(&other, at(5000)).await?);
    assert_eq!(store.forget_reminders_before(at(60)).await?, 2);
    assert_eq!(sorted(store).await?, vec![pending(&second, 60, None)]);
    assert_eq!(store.forget_reminders_before(at(60)).await?, 0);

    // Horloge revenue en arrière : le dernier passage suit.
    store.record_due_reminders(&[], at(-500)).await?;
    assert_eq!(store.reminder_watermark().await?, Some(at(-500)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn faux_respecte_le_contrat() -> Result<(), StoreError> {
        let calendar = |id| CalendarId::new(id).unwrap_or_else(|| panic!("agenda"));
        let task = TaskId::new(1).unwrap_or_else(|| panic!("tâche"));
        reminder_store_contract(
            &InMemoryReminderStore::default(),
            calendar(1),
            calendar(2),
            task,
        )
        .await
    }
}
