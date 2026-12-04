//! Invitations envoyées par le serveur de l'agenda en ligne (RFC 6638,
//! ADR-019) : `ServerSchedulingStore`.
//!
//! Table de la migration 38 : `caldav_scheduling`, une ligne par compte
//! relié, supprimée avec ses réglages (`caldav_accounts`). Les adresses
//! relues sont revalidées par le domaine ; une boîte ou une adresse
//! illisible est écartée (l'envoi revient au mail si la boîte d'envoi
//! manque).

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::remote::DavUrl;
use norelly_domain::calendar::remote::scheduling::ServerScheduling;
use norelly_domain::ports::{CalendarSyncStoreError, ServerSchedulingStore, StoreError};
use rusqlite::{OptionalExtension, Row, params};

use super::SqliteCalendarStore;
use crate::contact_lists::tolerant;
use crate::store_error;

/// Envoi d'une ligne (`auto_schedule`, `inbox`, `outbox`, `addresses`),
/// revalidé.
fn read_scheduling(r: &Row<'_>) -> rusqlite::Result<ServerScheduling> {
    let auto: bool = tolerant(r.get(0))?.unwrap_or(false);
    let url = |raw: Option<Option<String>>| raw.flatten().and_then(|raw| DavUrl::parse(&raw).ok());
    let inbox = url(tolerant(r.get::<_, Option<String>>(1))?);
    let outbox = url(tolerant(r.get::<_, Option<String>>(2))?);
    let addresses = tolerant(r.get::<_, String>(3))?
        .unwrap_or_default()
        .lines()
        .filter_map(|line| EmailAddress::parse(line).ok())
        .collect();
    Ok(ServerScheduling::new(auto, inbox, outbox, addresses))
}

impl ServerSchedulingStore for SqliteCalendarStore {
    async fn save_scheduling(
        &self,
        account: AccountId,
        scheduling: &ServerScheduling,
    ) -> Result<(), CalendarSyncStoreError> {
        let auto = scheduling.auto_schedule();
        let inbox = scheduling.inbox().map(ToString::to_string);
        let outbox = scheduling.outbox().map(ToString::to_string);
        let addresses = scheduling
            .addresses()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        let written = self
            .db
            .run(move |c| {
                // Rien n'est écrit pour un compte qui n'est pas relié.
                c.execute(
                    "INSERT INTO caldav_scheduling \
                     (account_id, auto_schedule, inbox, outbox, addresses) \
                     SELECT account_id, ?2, ?3, ?4, ?5 FROM caldav_accounts \
                     WHERE account_id = ?1 \
                     ON CONFLICT (account_id) DO UPDATE SET \
                     auto_schedule = excluded.auto_schedule, inbox = excluded.inbox, \
                     outbox = excluded.outbox, addresses = excluded.addresses",
                    params![account.get(), auto, inbox, outbox, addresses],
                )
                .map_err(store_error)
            })
            .await?;
        if written == 0 {
            return Err(CalendarSyncStoreError::NotLinked);
        }
        Ok(())
    }

    async fn scheduling(&self, account: AccountId) -> Result<Option<ServerScheduling>, StoreError> {
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT auto_schedule, inbox, outbox, addresses FROM caldav_scheduling \
                     WHERE account_id = ?1",
                    [account.get()],
                    read_scheduling,
                )
                .optional()
                .map_err(store_error)
            })
            .await
    }

    async fn calendar_scheduling(
        &self,
        calendar: CalendarId,
    ) -> Result<Option<ServerScheduling>, StoreError> {
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT s.auto_schedule, s.inbox, s.outbox, s.addresses \
                     FROM caldav_calendars AS k \
                     JOIN caldav_scheduling AS s ON s.account_id = k.account_id \
                     WHERE k.calendar_id = ?1 AND k.writable = 1",
                    [calendar.get()],
                    read_scheduling,
                )
                .optional()
                .map_err(store_error)
            })
            .await
    }
}
