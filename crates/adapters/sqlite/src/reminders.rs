//! Rappels de l'agenda (ADR-018) : [`ReminderStore`].
//!
//! `calendar_reminders` garde les rappels dus pas encore acquittés, un
//! par occurrence ; `calendar_reminder_mark`, l'instant du dernier
//! passage du planificateur. Une ligne illisible (base modifiée à la
//! main) est écartée.

use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::reminder::{DueReminder, PendingReminder, ReminderKey};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{ReminderStore, StoreError};
use rusqlite::{OptionalExtension, Row, params};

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

/// Ligne de `calendar_reminders`, revalidée ; `None` si illisible.
fn read_pending(r: &Row<'_>) -> rusqlite::Result<Option<PendingReminder>> {
    let calendar: i64 = r.get(0)?;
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
    Ok((|| {
        Some(PendingReminder {
            key: ReminderKey {
                calendar: CalendarId::new(calendar)?,
                uid,
                occurrence_start: instant(start)?,
            },
            fire_at: instant(fire_at)?,
            snoozed_until,
        })
    })())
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
                {
                    let mut stmt = tx
                        .prepare_cached(
                            "INSERT INTO calendar_reminders \
                             (calendar_id, uid, occurrence_start, fire_at, snoozed_until) \
                             VALUES (?1, ?2, ?3, ?4, NULL) \
                             ON CONFLICT (calendar_id, uid, occurrence_start) DO UPDATE \
                             SET fire_at = excluded.fire_at, snoozed_until = NULL \
                             WHERE excluded.fire_at > calendar_reminders.fire_at",
                        )
                        .map_err(store_error)?;
                    for reminder in due {
                        let changed = stmt
                            .execute(params![
                                reminder.key.calendar.get(),
                                reminder.key.uid,
                                reminder.key.occurrence_start.unix_seconds(),
                                reminder.fire_at.unix_seconds(),
                            ])
                            .map_err(store_error)?;
                        if changed > 0 {
                            recorded.push(reminder);
                        }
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
                let mut stmt = c
                    .prepare_cached(
                        "SELECT calendar_id, uid, occurrence_start, fire_at, snoozed_until \
                         FROM calendar_reminders",
                    )
                    .map_err(store_error)?;
                let rows = stmt.query_map([], read_pending).map_err(store_error)?;
                let mut pending = Vec::new();
                for row in rows {
                    pending.extend(row.map_err(store_error)?);
                }
                Ok(pending)
            })
            .await
    }

    async fn snooze_reminder(&self, key: &ReminderKey, until: Instant) -> Result<bool, StoreError> {
        let key = key.clone();
        let changed = self
            .db
            .run(move |c| {
                c.execute(
                    "UPDATE calendar_reminders SET snoozed_until = ?4 \
                     WHERE calendar_id = ?1 AND uid = ?2 AND occurrence_start = ?3",
                    params![
                        key.calendar.get(),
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
        let deleted = self
            .db
            .run(move |c| {
                c.execute(
                    "DELETE FROM calendar_reminders \
                     WHERE calendar_id = ?1 AND uid = ?2 AND occurrence_start = ?3",
                    params![
                        key.calendar.get(),
                        key.uid,
                        key.occurrence_start.unix_seconds(),
                    ],
                )
                .map_err(store_error)
            })
            .await?;
        Ok(deleted > 0)
    }

    async fn forget_reminders_before(&self, before: Instant) -> Result<usize, StoreError> {
        self.db
            .run(move |c| {
                c.execute(
                    "DELETE FROM calendar_reminders WHERE fire_at < ?1",
                    params![before.unix_seconds()],
                )
                .map_err(store_error)
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{CalendarStore, CalendarStoreError};
    use norelly_test_support::reminder_contracts::reminder_store_contract;

    use super::*;
    use crate::calendar::SqliteCalendarStore;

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

    #[tokio::test]
    async fn sqlite_reminder_store_passes_contract() -> Result<(), CalendarStoreError> {
        let db = database().await?;
        let (a, b) = (calendar(&db, "A").await?, calendar(&db, "B").await?);
        reminder_store_contract(&SqliteReminderStore::new(db.clone()), a, b).await?;
        assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
        Ok(())
    }

    #[tokio::test]
    async fn rappels_supprimes_avec_leur_agenda() -> Result<(), CalendarStoreError> {
        let db = database().await?;
        let a = calendar(&db, "A").await?;
        let store = SqliteReminderStore::new(db.clone());
        let key = ReminderKey {
            calendar: a,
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
