use norelly_domain::ports::CalendarStoreError;
use norelly_test_support::calendar_search_contracts::calendar_search_contract;

use super::*;
use crate::Database;

#[tokio::test]
async fn sqlite_calendar_search_passes_contract() -> Result<(), CalendarStoreError> {
    let db = Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
        .map_err(|e| StoreError(e.to_string()))?;
    calendar_search_contract(&SqliteCalendarStore::new(db.clone())).await?;
    assert_eq!(db.integrity_problems().await?, Vec::<String>::new());
    Ok(())
}
