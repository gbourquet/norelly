//! Agendas partagés avec l'utilisateur : `CalendarShareStore`.
//!
//! Un agenda accepté est relié au compte comme ceux choisis en reliant
//! l'agenda en ligne (tables de la migration 37) : nouvel agenda du
//! compte et son lien, dans une même transaction.

use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::remote::{
    CollectionState, LinkTarget, PlannedLink, RemoteCalendarLink,
};
use norelly_domain::ports::{CalendarShareStore, CalendarSyncStoreError, StoreError};
use rusqlite::{OptionalExtension, params};

use super::{SqliteCalendarStore, owner_column};
use crate::store_error;

impl CalendarShareStore for SqliteCalendarStore {
    async fn link_shared(
        &self,
        account: AccountId,
        planned: &PlannedLink,
    ) -> Result<RemoteCalendarLink, CalendarSyncStoreError> {
        let LinkTarget::New(calendar) = planned.target.clone() else {
            return Err(CalendarSyncStoreError::AlreadyLinked);
        };
        let remote = planned.remote.clone();
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                let linked = tx
                    .query_row(
                        "SELECT 1 FROM caldav_accounts WHERE account_id = ?1",
                        [account.get()],
                        |_| Ok(()),
                    )
                    .optional()
                    .map_err(store_error)?;
                if linked.is_none() {
                    return Ok(Err(CalendarSyncStoreError::NotLinked));
                }
                let url = remote.url.collection().to_string();
                let known = tx
                    .query_row(
                        "SELECT 1 FROM caldav_calendars WHERE account_id = ?1 AND url = ?2",
                        params![account.get(), url],
                        |_| Ok(()),
                    )
                    .optional()
                    .map_err(store_error)?;
                if known.is_some() {
                    return Ok(Err(CalendarSyncStoreError::AlreadyLinked));
                }
                tx.execute(
                    "INSERT INTO calendars (account_id, name, color, visible, is_primary) \
                     VALUES (?1, ?2, ?3, ?4, 0)",
                    params![
                        owner_column(calendar.owner),
                        calendar.name.as_str(),
                        calendar.color.to_hex(),
                        calendar.visible
                    ],
                )
                .map_err(store_error)?;
                let raw = tx.last_insert_rowid();
                let id = CalendarId::new(raw)
                    .ok_or_else(|| StoreError(format!("identifiant d'agenda {raw}")))?;
                let linked_at: i64 = tx
                    .query_row(
                        "INSERT INTO caldav_calendars \
                         (calendar_id, account_id, url, writable, supports_sync, linked_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, unixepoch()) RETURNING linked_at",
                        params![
                            id.get(),
                            account.get(),
                            url,
                            remote.writable,
                            remote.supports_sync
                        ],
                        |r| r.get(0),
                    )
                    .map_err(store_error)?;
                let link = RemoteCalendarLink {
                    calendar: id,
                    url: remote.url.collection(),
                    writable: remote.writable,
                    supports_sync: remote.supports_sync,
                    state: CollectionState::default(),
                    linked_at,
                };
                tx.commit().map_err(store_error)?;
                Ok(Ok(link))
            })
            .await?
    }
}
