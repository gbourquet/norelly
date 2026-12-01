//! Préférences de lecture ([`ReadingPreferences`]) : expéditeurs dont les
//! images distantes sont autorisées, préférence pour le texte brut.

use norelly_domain::address::EmailAddress;
use norelly_domain::ports::{ReadingPreferences, SettingsStore, StoreError};
use norelly_domain::settings::{
    Language, Settings, UpdateCheck, default_reminder_code, mark_seen_delay_code,
    parse_default_reminder, parse_mark_seen_delay,
};
use rusqlite::{OptionalExtension, params};

use crate::{Database, store_error};

/// Clé du réglage « texte brut ».
const PLAIN_TEXT_KEY: &str = "reading.prefer_plain_text";

/// Préférences de lecture en base.
#[derive(Debug, Clone)]
pub struct SqliteReadingPreferences {
    db: Database,
}

impl SqliteReadingPreferences {
    #[must_use]
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

impl ReadingPreferences for SqliteReadingPreferences {
    async fn remote_images_allowed(&self, sender: &EmailAddress) -> Result<bool, StoreError> {
        let address = sender.to_string();
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT 1 FROM remote_image_senders WHERE address = ?1",
                    [address],
                    |_| Ok(()),
                )
                .optional()
                .map(|found| found.is_some())
                .map_err(store_error)
            })
            .await
    }

    async fn allow_remote_images(&self, sender: &EmailAddress) -> Result<(), StoreError> {
        let address = sender.to_string();
        self.db
            .run(move |c| {
                c.execute(
                    "INSERT OR IGNORE INTO remote_image_senders (address) VALUES (?1)",
                    [address],
                )
                .map(|_| ())
                .map_err(store_error)
            })
            .await
    }

    async fn revoke_remote_images(&self, sender: &EmailAddress) -> Result<(), StoreError> {
        let address = sender.to_string();
        self.db
            .run(move |c| {
                c.execute(
                    "DELETE FROM remote_image_senders WHERE address = ?1",
                    [address],
                )
                .map(|_| ())
                .map_err(store_error)
            })
            .await
    }

    async fn prefer_plain_text(&self) -> Result<bool, StoreError> {
        self.db
            .read(|c| {
                let value: Option<String> = c
                    .query_row(
                        "SELECT value FROM settings WHERE key = ?1",
                        [PLAIN_TEXT_KEY],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(store_error)?;
                // Valeur inconnue : réglage par défaut.
                Ok(value.as_deref() == Some("1"))
            })
            .await
    }

    async fn set_prefer_plain_text(&self, prefer: bool) -> Result<(), StoreError> {
        self.db
            .run(move |c| {
                c.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    params![PLAIN_TEXT_KEY, if prefer { "1" } else { "0" }],
                )
                .map(|_| ())
                .map_err(store_error)
            })
            .await
    }
}

// --- Paramètres de l'application ---

const LANGUAGE_KEY: &str = "app.language";
const UPDATE_KEY: &str = "app.update_check";
const NOTIFY_KEY: &str = "notify.enabled";
const PRIVACY_KEY: &str = "notify.privacy";
const THRESHOLD_KEY: &str = "fetch.attachment_threshold";
const MARK_SEEN_DELAY_KEY: &str = "app.mark_seen_delay";
const DEFAULT_REMINDER_KEY: &str = "app.default_reminder";

const fn flag(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

/// Paramètres relus : chaque valeur absente, illisible ou hors bornes
/// reprend sa valeur par défaut (base modifiée à la main), sauf les options
/// de vie privée illisibles, qui s'appliquent.
fn settings_of(rows: &[(String, String)]) -> Settings {
    let defaults = Settings::default();
    let value = |key: &str| rows.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
    let flag_of = |key: &str, default: bool| match value(key) {
        Some("1") => true,
        Some("0") => false,
        _ => default,
    };
    Settings {
        language: value(LANGUAGE_KEY)
            .and_then(Language::parse)
            .unwrap_or(defaults.language),
        update_check: value(UPDATE_KEY)
            .and_then(UpdateCheck::parse)
            .unwrap_or(defaults.update_check),
        notifications: flag_of(NOTIFY_KEY, defaults.notifications),
        // Présente mais illisible : la confidentialité s'applique (échec
        // fermé sur une option de vie privée).
        notification_privacy: match value(PRIVACY_KEY) {
            None => defaults.notification_privacy,
            Some(v) => v != "0",
        },
        attachment_threshold: value(THRESHOLD_KEY)
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.attachment_threshold),
        // Présent mais illisible : aucun marquage automatique (échec fermé
        // sur une option de vie privée) ; hors bornes : valeur par défaut.
        mark_seen_delay_secs: match value(MARK_SEEN_DELAY_KEY) {
            None => defaults.mark_seen_delay_secs,
            Some(v) => parse_mark_seen_delay(v).unwrap_or(None),
        },
        // Absent, illisible ou hors bornes : valeur par défaut.
        default_reminder_minutes: value(DEFAULT_REMINDER_KEY)
            .and_then(parse_default_reminder)
            .unwrap_or(defaults.default_reminder_minutes),
    }
    .sanitized()
}

/// Paramètres de l'application en base (table `settings`, une clé par
/// réglage).
#[derive(Debug, Clone)]
pub struct SqliteSettingsStore {
    db: Database,
}

impl SqliteSettingsStore {
    #[must_use]
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

impl SettingsStore for SqliteSettingsStore {
    async fn settings(&self) -> Result<Settings, StoreError> {
        self.db
            .read(|c| {
                let mut stmt = c
                    .prepare_cached(
                        "SELECT key, value FROM settings WHERE key LIKE 'app.%' \
                                     OR key LIKE 'notify.%' OR key LIKE 'fetch.%'",
                    )
                    .map_err(store_error)?;
                let rows: Vec<(String, String)> = stmt
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map_err(store_error)?
                    .collect::<Result<_, _>>()
                    .map_err(store_error)?;
                Ok(settings_of(&rows))
            })
            .await
    }

    async fn save_settings(&self, settings: &Settings) -> Result<(), StoreError> {
        settings.validate().map_err(|e| StoreError(e.to_string()))?;
        let values = [
            (LANGUAGE_KEY, settings.language.code().to_owned()),
            (UPDATE_KEY, settings.update_check.code().to_owned()),
            (NOTIFY_KEY, flag(settings.notifications).to_owned()),
            (PRIVACY_KEY, flag(settings.notification_privacy).to_owned()),
            (THRESHOLD_KEY, settings.attachment_threshold.to_string()),
            (
                MARK_SEEN_DELAY_KEY,
                mark_seen_delay_code(settings.mark_seen_delay_secs),
            ),
            (
                DEFAULT_REMINDER_KEY,
                default_reminder_code(settings.default_reminder_minutes),
            ),
        ];
        self.db
            .run(move |c| {
                let tx = c.transaction().map_err(store_error)?;
                {
                    let mut stmt = tx
                        .prepare_cached(
                            "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                        )
                        .map_err(store_error)?;
                    for (key, value) in &values {
                        stmt.execute(params![key, value]).map_err(store_error)?;
                    }
                }
                tx.commit().map_err(store_error)
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use norelly_test_support::reading_contracts::{
        reading_preferences_contract, settings_store_contract,
    };

    use super::*;

    #[tokio::test]
    async fn sqlite_preferences_pass_contract() -> Result<(), StoreError> {
        let db = Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
            .map_err(|e| StoreError(e.to_string()))?;
        reading_preferences_contract(&SqliteReadingPreferences::new(db)).await
    }

    #[tokio::test]
    async fn sqlite_settings_pass_contract() -> Result<(), StoreError> {
        let db = Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
            .map_err(|e| StoreError(e.to_string()))?;
        settings_store_contract(&SqliteSettingsStore::new(db)).await
    }

    /// Base modifiée à la main : une valeur illisible ou hors bornes
    /// reprend sa valeur par défaut, les autres sont gardées.
    #[tokio::test]
    async fn tampered_settings_fall_back_to_defaults() -> Result<(), StoreError> {
        let db = Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
            .map_err(|e| StoreError(e.to_string()))?;
        let store = SqliteSettingsStore::new(db.clone());
        let chosen = Settings {
            notifications: false,
            attachment_threshold: 8 * 1024 * 1024,
            mark_seen_delay_secs: Some(12),
            ..Settings::default()
        };
        store.save_settings(&chosen).await?;
        db.write_for_tests(
            "UPDATE settings SET value = 'klingon' WHERE key = 'app.language'; \
             UPDATE settings SET value = '1' WHERE key = 'fetch.attachment_threshold';",
        )
        .await?;
        let read = store.settings().await?;
        assert_eq!(
            read,
            Settings {
                attachment_threshold: Settings::default().attachment_threshold,
                ..chosen
            },
            "seul le seuil hors bornes reprend sa valeur par défaut"
        );
        db.write_for_tests("UPDATE settings SET value = '3600' WHERE key = 'app.mark_seen_delay'")
            .await?;
        assert_eq!(
            store.settings().await?,
            Settings {
                mark_seen_delay_secs: Settings::default().mark_seen_delay_secs,
                ..read
            },
            "seul le délai hors bornes reprend sa valeur par défaut"
        );
        Ok(())
    }

    /// Délai enregistré en secondes avant l'option « jamais » : relu tel
    /// quel ; « jamais » est stocké sous un code lisible ; un code illisible
    /// vaut « jamais ».
    #[tokio::test]
    async fn stored_mark_seen_delays_stay_readable() -> Result<(), StoreError> {
        let db = Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
            .map_err(|e| StoreError(e.to_string()))?;
        let store = SqliteSettingsStore::new(db.clone());
        store.save_settings(&Settings::default()).await?;
        for (update, read) in [
            (
                "UPDATE settings SET value = '0' WHERE key = 'app.mark_seen_delay'",
                Some(0),
            ),
            (
                "UPDATE settings SET value = '12' WHERE key = 'app.mark_seen_delay'",
                Some(12),
            ),
            (
                "UPDATE settings SET value = 'never' WHERE key = 'app.mark_seen_delay'",
                None,
            ),
            // Présente mais illisible : aucun marquage automatique (échec
            // fermé sur une option de vie privée).
            (
                "UPDATE settings SET value = 'jamais' WHERE key = 'app.mark_seen_delay'",
                None,
            ),
            (
                "UPDATE settings SET value = '' WHERE key = 'app.mark_seen_delay'",
                None,
            ),
        ] {
            db.write_for_tests(update).await?;
            assert_eq!(
                store.settings().await?.mark_seen_delay_secs,
                read,
                "{update}"
            );
        }
        store
            .save_settings(&Settings {
                mark_seen_delay_secs: None,
                ..Settings::default()
            })
            .await?;
        let stored = db
            .read(|c| {
                c.query_row(
                    "SELECT value FROM settings WHERE key = 'app.mark_seen_delay'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .map_err(store_error)
            })
            .await?;
        assert_eq!(stored, "never");
        Ok(())
    }

    /// Tous les réglages bornés hors bornes à la fois : relecture aux
    /// valeurs par défaut, sans blocage.
    #[tokio::test]
    async fn all_out_of_bounds_settings_reload_to_defaults() -> Result<(), StoreError> {
        let db = Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
            .map_err(|e| StoreError(e.to_string()))?;
        let store = SqliteSettingsStore::new(db.clone());
        store.save_settings(&Settings::default()).await?;
        db.write_for_tests(
            "UPDATE settings SET value = '1' WHERE key = 'fetch.attachment_threshold'; \
             UPDATE settings SET value = '3600' WHERE key = 'app.mark_seen_delay';",
        )
        .await?;
        assert_eq!(store.settings().await?, Settings::default());
        Ok(())
    }

    /// Une option de confidentialité
    /// illisible s'applique (échec fermé), les autres réglages illisibles
    /// reprennent leur valeur par défaut.
    #[tokio::test]
    async fn unreadable_privacy_fails_closed() -> Result<(), StoreError> {
        let db = Database::open_in_memory(norelly_test_support::contact_import_contracts::FakeNfc)
            .map_err(|e| StoreError(e.to_string()))?;
        let store = SqliteSettingsStore::new(db.clone());
        store.save_settings(&Settings::default()).await?;
        db.write_for_tests("UPDATE settings SET value = 'oui' WHERE key = 'notify.privacy'")
            .await?;
        assert!(store.settings().await?.notification_privacy);
        Ok(())
    }
}
