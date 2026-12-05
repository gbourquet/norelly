//! Rappels de l'agenda (ADR-018) : [`ReminderStore`].
//!
//! `calendar_reminders` garde les rappels dus pas encore acquittés des
//! événements, un par occurrence ; `task_reminders`, ceux des tâches, un
//! par tâche et échéance ; `calendar_reminder_mark`, l'instant du dernier
//! passage du planificateur, commun aux deux. Une ligne illisible (base
//! modifiée à la main) est écartée.

use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::reminder::{
    DueReminder, PendingReminder, ReminderKey, ReminderSource,
};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{ReminderStore, StoreError};
use norelly_domain::tasks::page::TaskId;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Database, store_error};

/// État des rappels en SQLite.
#[derive(Debug, Clone)]
pub struct SqliteReminderStore {
    db: Database,
}

impl SqliteReminderStore {
    #[must_use]
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

/// Table d'un rappel : celle des événements ou celle des tâches.
#[derive(Debug, Clone, Copy)]
enum Table {
    Calendar,
    Task,
}

impl Table {
    /// Table des rappels de `source`, et identifiant de ce qui les porte.
    const fn of(source: ReminderSource) -> (Self, i64) {
        match source {
            ReminderSource::Calendar(id) => (Self::Calendar, id.get()),
            ReminderSource::Task(id) => (Self::Task, id.get()),
        }
    }

    /// Enregistre un rappel dû, ou remplace celui de la même occurrence
    /// s'il est plus tardif (le report est alors levé).
    const fn upsert(self) -> &'static str {
        match self {
            Self::Calendar => {
                "INSERT INTO calendar_reminders \
                 (calendar_id, uid, occurrence_start, fire_at, snoozed_until) \
                 VALUES (?1, ?2, ?3, ?4, NULL) \
                 ON CONFLICT (calendar_id, uid, occurrence_start) DO UPDATE \
                 SET fire_at = excluded.fire_at, snoozed_until = NULL \
                 WHERE excluded.fire_at > calendar_reminders.fire_at"
            }
            Self::Task => {
                "INSERT INTO task_reminders (task_id, uid, due, fire_at, snoozed_until) \
                 VALUES (?1, ?2, ?3, ?4, NULL) \
                 ON CONFLICT (task_id, uid, due) DO UPDATE \
                 SET fire_at = excluded.fire_at, snoozed_until = NULL \
                 WHERE excluded.fire_at > task_reminders.fire_at"
            }
        }
    }

    const fn snooze(self) -> &'static str {
        match self {
            Self::Calendar => {
                "UPDATE calendar_reminders SET snoozed_until = ?4 \
                 WHERE calendar_id = ?1 AND uid = ?2 AND occurrence_start = ?3"
            }
            Self::Task => {
                "UPDATE task_reminders SET snoozed_until = ?4 \
                 WHERE task_id = ?1 AND uid = ?2 AND due = ?3"
            }
        }
    }

    const fn dismiss(self) -> &'static str {
        match self {
            Self::Calendar => {
                "DELETE FROM calendar_reminders \
                 WHERE calendar_id = ?1 AND uid = ?2 AND occurrence_start = ?3"
            }
            Self::Task => "DELETE FROM task_reminders WHERE task_id = ?1 AND uid = ?2 AND due = ?3",
        }
    }

    const fn select(self) -> &'static str {
        match self {
            Self::Calendar => {
                "SELECT calendar_id, uid, occurrence_start, fire_at, snoozed_until \
                 FROM calendar_reminders"
            }
            Self::Task => "SELECT task_id, uid, due, fire_at, snoozed_until FROM task_reminders",
        }
    }
}

/// Ligne de la table `table`, revalidée ; `None` si illisible.
fn read_pending(r: &Row<'_>, table: Table) -> rusqlite::Result<Option<PendingReminder>> {
    let owner: i64 = r.get(0)?;
    let uid: String = r.get(1)?;
    let start: i64 = r.get(2)?;
    let fire_at: i64 = r.get(3)?;
    let snoozed: Option<i64> = r.get(4)?;
    let instant = |seconds| Instant::from_unix_seconds(seconds).ok();
    let snoozed_until = match snoozed {
        None => None,
        Some(seconds) => match instant(seconds) {
            Some(at) => Some(at),
            None => return Ok(None),
        },
    };
    let source = match table {
        Table::Calendar => CalendarId::new(owner).map(ReminderSource::Calendar),
        Table::Task => TaskId::new(owner).map(ReminderSource::Task),
    };
    Ok((|| {
        Some(PendingReminder {
            key: ReminderKey {
                source: source?,
                uid,
                occurrence_start: instant(start)?,
            },
            fire_at: instant(fire_at)?,
            snoozed_until,
        })
    })())
}

/// Rappels enregistrés dans la table `table`.
fn pending_in(c: &Connection, table: Table) -> Result<Vec<PendingReminder>, StoreError> {
    let mut stmt = c.prepare_cached(table.select()).map_err(store_error)?;
    let rows = stmt
        .query_map([], |r| read_pending(r, table))
        .map_err(store_error)?;
    let mut pending = Vec::new();
    for row in rows {
        pending.extend(row.map_err(store_error)?);
    }
    Ok(pending)
}

impl ReminderStore for SqliteReminderStore {
    async fn reminder_watermark(&self) -> Result<Option<Instant>, StoreError> {
        let seconds: Option<i64> = self
            .db
            .read(|c| {
                c.query_row(
                    "SELECT last_run FROM calendar_reminder_mark WHERE id = 1",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .map_err(store_error)
            })
            .await?;
        Ok(seconds.and_then(|s| Instant::from_unix_seconds(s).ok()))
    }

    async fn record_due_reminders(
        &self,
        due: &[DueReminder],
        until: Instant,
    ) -> Result<Vec<DueReminder>, StoreError> {
        let due = due.to_vec();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                let mut recorded = Vec::new();
                for reminder in due {
                    let (table, owner) = Table::of(reminder.key.source);
                    let changed = tx
                        .prepare_cached(table.upsert())
                        .and_then(|mut stmt| {
                            stmt.execute(params![
                                owner,
                                reminder.key.uid,
                                reminder.key.occurrence_start.unix_seconds(),
                                reminder.fire_at.unix_seconds(),
                            ])
                        })
                        .map_err(store_error)?;
                    if changed > 0 {
                        recorded.push(reminder);
                    }
                }
                tx.execute(
                    "INSERT INTO calendar_reminder_mark (id, last_run) VALUES (1, ?1) \
                     ON CONFLICT (id) DO UPDATE SET last_run = excluded.last_run",
                    params![until.unix_seconds()],
                )
                .map_err(store_error)?;
                tx.commit().map_err(store_error)?;
                Ok(recorded)
            })
            .await
    }

    async fn pending_reminders(&self) -> Result<Vec<PendingReminder>, StoreError> {
        self.db
            .read(|c| {
                let mut pending = pending_in(c, Table::Calendar)?;
                pending.extend(pending_in(c, Table::Task)?);
                Ok(pending)
            })
            .await
    }

    async fn snooze_reminder(&self, key: &ReminderKey, until: Instant) -> Result<bool, StoreError> {
        let key = key.clone();
        let (table, owner) = Table::of(key.source);
        let changed = self
            .db
            .run(move |c| {
                c.execute(
                    table.snooze(),
                    params![
                        owner,
                        key.uid,
                        key.occurrence_start.unix_seconds(),
                        until.unix_seconds(),
                    ],
                )
                .map_err(store_error)
            })
            .await?;
        Ok(changed > 0)
    }

    async fn dismiss_reminder(&self, key: &ReminderKey) -> Result<bool, StoreError> {
        let key = key.clone();
        let (table, owner) = Table::of(key.source);
        let deleted = self
            .db
            .run(move |c| {
                c.execute(
                    table.dismiss(),
                    params![owner, key.uid, key.occurrence_start.unix_seconds()],
                )
                .map_err(store_error)
            })
            .await?;
        Ok(deleted > 0)
    }

    async fn forget_reminders_before(&self, before: Instant) -> Result<usize, StoreError> {
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                let mut forgotten = 0;
                for sql in [
                    "DELETE FROM calendar_reminders WHERE fire_at < ?1",
                    "DELETE FROM task_reminders WHERE fire_at < ?1",
                ] {
                    forgotten += tx
                        .execute(sql, params![before.unix_seconds()])
                        .map_err(store_error)?;
                }
                tx.commit().map_err(store_error)?;
                Ok(forgotten)
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{CalendarStore, CalendarStoreError};
    use norelly_test_support::calendar_contracts::FakeTimeZones;
    use norelly_test_support::reminder_contracts::reminder_store_contract;

    use norelly_domain::ports::{TaskStore, TaskStoreError};
    use norelly_domain::tasks::list::{TaskList, TaskListName};
    use norelly_domain::tasks::page::TaskId;
    use norelly_domain::tasks::task::{Task, TaskInput};

    use super::*;
    use crate::calendar::SqliteCalendarStore;
    use crate::tasks::SqliteTaskStore;

    async fn database() -> Result<Database, StoreError> {
        Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
            .map_err(|e| StoreError(e.to_string()))
    }

    async fn calendar(db: &Database, name: &str) -> Result<CalendarId, CalendarStoreError> {
        let calendar = Calendar {
            name: CalendarName::new(name).unwrap_or_else(|e| panic!("{e}")),
            color: LabelColor::new(0x33, 0x66, 0xcc),
            visible: true,
            owner: CalendarOwner::ThisComputer,
        };
        Ok(SqliteCalendarStore::new(db.clone())
            .create_calendar(&calendar, false)
            .await?
            .id)
    }

    async fn task(db: &Database) -> Result<TaskId, StoreError> {
        let store = SqliteTaskStore::new(db.clone(), FakeTimeZones);
        let list = TaskList {
            name: TaskListName::new("Mes tâches").unwrap_or_else(|e| panic!("{e}")),
        };
        let fail = |e: TaskStoreError| StoreError(e.to_string());
        let list = store.create_task_list(&list, true).await.map_err(fail)?;
        let mut input = TaskInput::new("t@norelly");
        input.title = "Rapport".to_owned();
        let task = Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"));
        Ok(store.create_task(list.id, &task).await.map_err(fail)?.id)
    }

    #[tokio::test]
    async fn sqlite_reminder_store_passes_contract() -> Result<(), CalendarStoreError> {
        let db = database().await?;
        let (a, b) = (calendar(&db, "A").await?, calendar(&db, "B").await?);
        let task = task(&db).await?;
        reminder_store_contract(&SqliteReminderStore::new(db.clone()), a, b, task).await?;
        assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
        Ok(())
    }

    #[tokio::test]
    async fn rappels_supprimes_avec_leur_agenda() -> Result<(), CalendarStoreError> {
        let db = database().await?;
        let a = calendar(&db, "A").await?;
        let store = SqliteReminderStore::new(db.clone());
        let key = ReminderKey {
            source: ReminderSource::Calendar(a),
            uid: "x@norelly".to_owned(),
            occurrence_start: Instant::saturating_from_unix_seconds(1000),
        };
        let due = DueReminder {
            key,
            fire_at: Instant::saturating_from_unix_seconds(400),
        };
        store
            .record_due_reminders(&[due], Instant::saturating_from_unix_seconds(500))
            .await?;
        assert_eq!(store.pending_reminders().await?.len(), 1);
        SqliteCalendarStore::new(db.clone())
            .delete_calendar(a)
            .await?;
        assert_eq!(store.pending_reminders().await?, vec![]);
        Ok(())
    }

    #[tokio::test]
    async fn rappels_supprimes_avec_leur_tache() -> Result<(), StoreError> {
        let db = database().await?;
        let id = task(&db).await?;
        let store = SqliteReminderStore::new(db.clone());
        let due = DueReminder {
            key: ReminderKey {
                source: ReminderSource::Task(id),
                uid: "t@norelly".to_owned(),
                occurrence_start: Instant::saturating_from_unix_seconds(1000),
            },
            fire_at: Instant::saturating_from_unix_seconds(400),
        };
        store
            .record_due_reminders(&[due], Instant::saturating_from_unix_seconds(500))
            .await?;
        assert_eq!(store.pending_reminders().await?.len(), 1);
        SqliteTaskStore::new(db.clone(), FakeTimeZones)
            .delete_task(id)
            .await
            .map_err(|e| StoreError(e.to_string()))?;
        assert_eq!(store.pending_reminders().await?, vec![]);
        Ok(())
    }

    #[tokio::test]
    async fn ligne_illisible_ecartee() -> Result<(), CalendarStoreError> {
        let db = database().await?;
        calendar(&db, "A").await?;
        db.write_for_tests(
            "INSERT INTO calendar_reminders VALUES (1, 'x', 1000, 400, NULL); \
             INSERT INTO calendar_reminders VALUES (1, 'y', 99999999999999, 400, NULL);",
        )
        .await?;
        let pending = SqliteReminderStore::new(db).pending_reminders().await?;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].key.uid, "x");
        Ok(())
    }
}
