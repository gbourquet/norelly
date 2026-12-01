//! Paramètres de l'application, revalidés par le domaine.
//!
//! - langue de l'interface : celle du système par défaut (ADR-011) ;
//! - recherche de mises à jour : demandée au premier lancement, « oui »
//!   présélectionné ([`UpdateCheck::PROPOSED`]), modifiable ensuite ;
//! - notifications des nouveaux messages, avec une option de
//!   confidentialité qui retire expéditeur et sujet ;
//! - rapatriement : seuil au-delà duquel les pièces jointes ne sont pas
//!   téléchargées pendant la synchronisation ;
//! - lecture : délai au bout duquel une conversation non lue restée
//!   ouverte est marquée comme lue, ou jamais de marquage automatique ;
//! - agenda : rappel proposé pour un nouvel événement (minutes avant son
//!   début), ou aucun.

use crate::calendar::reminder::MAX_REMINDER_OFFSET_SECONDS;
use crate::fetch_policy::{DEFAULT_ATTACHMENT_THRESHOLD, FetchPolicy};
use crate::notify::NewMail;

/// Seuil minimal de rapatriement des pièces jointes (64 Kio).
pub const MIN_ATTACHMENT_THRESHOLD: u32 = 64 * 1024;
/// Seuil maximal de rapatriement des pièces jointes (64 Mio).
pub const MAX_ATTACHMENT_THRESHOLD: u32 = 64 * 1024 * 1024;

/// Délai par défaut du marquage comme lu à l'ouverture (secondes).
pub const DEFAULT_MARK_SEEN_DELAY_SECS: u32 = 5;
/// Délai maximal du marquage comme lu à l'ouverture (secondes).
pub const MAX_MARK_SEEN_DELAY_SECS: u32 = 60;
/// Code stocké du réglage « jamais » du marquage comme lu ; un délai est
/// stocké en secondes décimales.
pub const MARK_SEEN_NEVER_CODE: &str = "never";

/// Rappel par défaut d'un nouvel événement, en minutes avant son début.
pub const DEFAULT_REMINDER_MINUTES: u32 = 10;
/// Rappel par défaut le plus éloigné, en minutes (la borne d'un rappel).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub const MAX_DEFAULT_REMINDER_MINUTES: u32 = (MAX_REMINDER_OFFSET_SECONDS / 60) as u32;
/// Code stocké du réglage « aucun rappel » ; un rappel est stocké en
/// minutes décimales.
pub const NO_REMINDER_CODE: &str = "none";

/// Code stocké du rappel par défaut (`None` : aucun).
#[must_use]
pub fn default_reminder_code(minutes: Option<u32>) -> String {
    match minutes {
        None => NO_REMINDER_CODE.to_owned(),
        Some(minutes) => minutes.to_string(),
    }
}

/// Rappel par défaut relu de son code stocké ; `None` si le code est
/// illisible.
#[must_use]
pub fn parse_default_reminder(code: &str) -> Option<Option<u32>> {
    if code == NO_REMINDER_CODE {
        return Some(None);
    }
    if code.is_empty() || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    code.parse().ok().map(Some)
}

/// Code stocké d'un délai du marquage comme lu (`None` : jamais).
#[must_use]
pub fn mark_seen_delay_code(delay: Option<u32>) -> String {
    match delay {
        None => MARK_SEEN_NEVER_CODE.to_owned(),
        Some(secs) => secs.to_string(),
    }
}

/// Délai du marquage comme lu relu de son code stocké : « jamais », ou
/// des secondes (valeurs enregistrées avant l'option « jamais » comprises) ;
/// `None` si le code est illisible.
#[must_use]
pub fn parse_mark_seen_delay(code: &str) -> Option<Option<u32>> {
    if code == MARK_SEEN_NEVER_CODE {
        return Some(None);
    }
    if code.is_empty() || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    code.parse().ok().map(Some)
}

/// Langue de l'interface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    /// Celle du système.
    #[default]
    System,
    French,
    English,
}

/// Recherche de mises à jour.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UpdateCheck {
    /// Question pas encore posée (premier lancement).
    #[default]
    NotAsked,
    Enabled,
    Disabled,
}

impl UpdateCheck {
    /// Réponse présélectionnée au premier lancement.
    pub const PROPOSED: Self = Self::Enabled;

    /// Une recherche de mises à jour est permise : seulement après un
    /// « oui » explicite (jamais avant que la question soit répondue).
    #[must_use]
    pub const fn allows_check(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

/// Intervalle entre deux recherches de mises à jour pendant que
/// l'application tourne (une au lancement, puis une par jour).
pub const UPDATE_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// Une recherche de mises à jour est due : permise, et jamais faite pendant
/// cette exécution (`last` : secondes Unix de la dernière) ou faite il y a
/// au moins [`UPDATE_CHECK_INTERVAL_SECS`]. Une horloge revenue en arrière
/// ne déclenche rien.
#[must_use]
pub const fn update_check_due(check: UpdateCheck, last: Option<u64>, now: u64) -> bool {
    if !check.allows_check() {
        return false;
    }
    match last {
        None => true,
        Some(last) => now >= last && now - last >= UPDATE_CHECK_INTERVAL_SECS,
    }
}

/// Une version proposée par le manifeste de mise à jour peut être offerte
/// à la version installée : jamais une préversion (suffixe semver après un
/// tiret, avant d'éventuelles métadonnées `+…`) à une version stable, qui
/// ne reçoit que des versions stables même si une préversion est publiée
/// comme dernière version. Une préversion installée reçoit tout.
#[must_use]
pub fn update_offer_allowed(installed: &str, offered: &str) -> bool {
    fn is_prerelease(version: &str) -> bool {
        version
            .split('+')
            .next()
            .is_some_and(|core| core.contains('-'))
    }
    is_prerelease(installed) || !is_prerelease(offered)
}

/// Paramètres de l'application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub language: Language,
    pub update_check: UpdateCheck,
    pub notifications: bool,
    pub notification_privacy: bool,
    pub attachment_threshold: u32,
    /// Délai au bout duquel une conversation non lue restée ouverte est
    /// marquée comme lue (secondes ; 0 : à l'ouverture ; `None` : jamais,
    /// seul le marquage demandé par l'utilisateur s'applique).
    pub mark_seen_delay_secs: Option<u32>,
    /// Rappel proposé pour un nouvel événement, en minutes avant son
    /// début ; `None` : aucun.
    pub default_reminder_minutes: Option<u32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::System,
            update_check: UpdateCheck::NotAsked,
            notifications: true,
            notification_privacy: false,
            attachment_threshold: DEFAULT_ATTACHMENT_THRESHOLD,
            mark_seen_delay_secs: Some(DEFAULT_MARK_SEEN_DELAY_SECS),
            default_reminder_minutes: Some(DEFAULT_REMINDER_MINUTES),
        }
    }
}

/// Paramètres refusés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("seuil de rapatriement hors bornes")]
    AttachmentThreshold,
    #[error("délai du marquage comme lu hors bornes")]
    MarkSeenDelay,
    #[error("rappel par défaut hors bornes")]
    DefaultReminder,
}

impl Language {
    /// Code stocké et échangé (`system`, `fr`, `en`).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::French => "fr",
            Self::English => "en",
        }
    }

    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        [Self::System, Self::French, Self::English]
            .into_iter()
            .find(|l| l.code() == code)
    }
}

impl UpdateCheck {
    /// Code stocké et échangé (`not_asked`, `enabled`, `disabled`).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotAsked => "not_asked",
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
        }
    }

    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        [Self::NotAsked, Self::Enabled, Self::Disabled]
            .into_iter()
            .find(|u| u.code() == code)
    }
}

impl Settings {
    /// Vérifie les bornes.
    ///
    /// # Errors
    /// [`SettingsError::AttachmentThreshold`] hors de
    /// [`MIN_ATTACHMENT_THRESHOLD`]..=[`MAX_ATTACHMENT_THRESHOLD`] ;
    /// [`SettingsError::MarkSeenDelay`] pour un délai au-delà de
    /// [`MAX_MARK_SEEN_DELAY_SECS`] (« jamais » est permis) ;
    /// [`SettingsError::DefaultReminder`] pour un rappel par défaut
    /// au-delà de [`MAX_DEFAULT_REMINDER_MINUTES`] (« aucun » est permis).
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !self.threshold_ok() {
            return Err(SettingsError::AttachmentThreshold);
        }
        if !self.mark_seen_delay_ok() {
            return Err(SettingsError::MarkSeenDelay);
        }
        if !self.default_reminder_ok() {
            return Err(SettingsError::DefaultReminder);
        }
        Ok(())
    }

    const fn default_reminder_ok(&self) -> bool {
        match self.default_reminder_minutes {
            None => true,
            Some(minutes) => minutes <= MAX_DEFAULT_REMINDER_MINUTES,
        }
    }

    fn threshold_ok(&self) -> bool {
        (MIN_ATTACHMENT_THRESHOLD..=MAX_ATTACHMENT_THRESHOLD).contains(&self.attachment_threshold)
    }

    const fn mark_seen_delay_ok(&self) -> bool {
        match self.mark_seen_delay_secs {
            None => true,
            Some(secs) => secs <= MAX_MARK_SEEN_DELAY_SECS,
        }
    }

    /// Chaque réglage hors bornes remplacé par sa valeur par défaut, les
    /// autres gardés (paramètres relus d'une base modifiée à la main).
    #[must_use]
    pub fn sanitized(self) -> Self {
        let defaults = Self::default();
        Self {
            attachment_threshold: if self.threshold_ok() {
                self.attachment_threshold
            } else {
                defaults.attachment_threshold
            },
            mark_seen_delay_secs: if self.mark_seen_delay_ok() {
                self.mark_seen_delay_secs
            } else {
                defaults.mark_seen_delay_secs
            },
            default_reminder_minutes: if self.default_reminder_ok() {
                self.default_reminder_minutes
            } else {
                defaults.default_reminder_minutes
            },
            ..self
        }
    }

    /// Le marquage automatique comme lu d'une conversation restée ouverte
    /// est permis : faux pour « jamais », vérifié par Rust à chaque
    /// demande (l'interface ne décide pas seule).
    #[must_use]
    pub const fn auto_marks_seen(&self) -> bool {
        self.mark_seen_delay_secs.is_some()
    }

    /// Politique de rapatriement correspondante.
    #[must_use]
    pub fn fetch_policy(&self) -> FetchPolicy {
        FetchPolicy {
            attachment_threshold: self.attachment_threshold,
        }
    }

    /// Notification à afficher pour des arrivées : aucune si les
    /// notifications sont désactivées, sans contenu avec l'option de
    /// confidentialité.
    #[must_use]
    pub fn notification(&self, mail: NewMail) -> Option<NewMail> {
        if !self.notifications {
            return None;
        }
        Some(if self.notification_privacy {
            mail.without_content()
        } else {
            mail
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::Arrival;

    fn mail() -> NewMail {
        NewMail {
            count: 2,
            latest: Some(Arrival {
                from: None,
                subject: "Bonjour".into(),
                date: 1,
            }),
        }
    }

    #[test]
    fn a_stable_install_is_never_offered_a_prerelease() {
        assert!(update_offer_allowed("0.1.0", "0.2.0"));
        assert!(update_offer_allowed("0.1.0", "0.2.0+build.5"));
        assert!(!update_offer_allowed("0.1.0", "0.2.0-beta.1"));
        assert!(!update_offer_allowed("0.1.0+build.5", "0.2.0-rc.1+build.7"));
        // Le tiret des métadonnées de build ne fait pas une préversion.
        assert!(update_offer_allowed("0.1.0", "0.2.0+build-5"));
        assert!(!update_offer_allowed("0.1.0+build-5", "0.2.0-beta.1"));
        assert!(update_offer_allowed("0.1.0-beta.1", "0.1.0-beta.2"));
        assert!(update_offer_allowed("0.1.0-beta.1", "0.1.0"));
    }

    #[test]
    fn defaults_follow_the_system_and_ask_for_updates() {
        let s = Settings::default();
        assert_eq!(s.language, Language::System);
        assert_eq!(s.update_check, UpdateCheck::NotAsked);
        assert_eq!(
            UpdateCheck::PROPOSED,
            UpdateCheck::Enabled,
            "oui présélectionné"
        );
        assert!(s.notifications && !s.notification_privacy);
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn updates_are_checked_only_after_an_explicit_yes() {
        assert!(UpdateCheck::Enabled.allows_check());
        assert!(!UpdateCheck::NotAsked.allows_check(), "pas de consentement");
        assert!(!UpdateCheck::Disabled.allows_check());
    }

    #[test]
    fn update_checks_are_due_at_start_then_daily() {
        let day = UPDATE_CHECK_INTERVAL_SECS;
        assert!(update_check_due(UpdateCheck::Enabled, None, 1_000));
        assert!(!update_check_due(
            UpdateCheck::Enabled,
            Some(1_000),
            1_000 + day - 1
        ));
        assert!(update_check_due(
            UpdateCheck::Enabled,
            Some(1_000),
            1_000 + day
        ));
        assert!(
            !update_check_due(UpdateCheck::Enabled, Some(5_000), 1_000),
            "horloge en arrière"
        );
        assert!(!update_check_due(UpdateCheck::NotAsked, None, 1_000));
        assert!(!update_check_due(UpdateCheck::Disabled, Some(0), day * 10));
    }

    #[test]
    fn codes_round_trip() {
        for l in [Language::System, Language::French, Language::English] {
            assert_eq!(Language::parse(l.code()), Some(l));
        }
        for u in [
            UpdateCheck::NotAsked,
            UpdateCheck::Enabled,
            UpdateCheck::Disabled,
        ] {
            assert_eq!(UpdateCheck::parse(u.code()), Some(u));
        }
        assert_eq!(Language::parse("de"), None);
        assert_eq!(UpdateCheck::parse(""), None);
    }

    #[test]
    fn attachment_threshold_is_bounded_and_drives_the_fetch_policy() {
        let mut s = Settings {
            attachment_threshold: MIN_ATTACHMENT_THRESHOLD - 1,
            ..Settings::default()
        };
        assert_eq!(s.validate(), Err(SettingsError::AttachmentThreshold));
        s.attachment_threshold = MAX_ATTACHMENT_THRESHOLD + 1;
        assert_eq!(s.validate(), Err(SettingsError::AttachmentThreshold));
        s.attachment_threshold = 5 * 1024 * 1024;
        assert_eq!(s.validate(), Ok(()));
        assert_eq!(s.fetch_policy().attachment_threshold, 5 * 1024 * 1024);
    }

    #[test]
    fn mark_seen_delay_defaults_to_five_seconds_and_is_bounded() {
        let mut s = Settings::default();
        assert_eq!(s.mark_seen_delay_secs, Some(DEFAULT_MARK_SEEN_DELAY_SECS));
        assert_eq!(DEFAULT_MARK_SEEN_DELAY_SECS, 5);
        s.mark_seen_delay_secs = Some(0);
        assert_eq!(s.validate(), Ok(()), "immédiat");
        s.mark_seen_delay_secs = Some(MAX_MARK_SEEN_DELAY_SECS);
        assert_eq!(s.validate(), Ok(()));
        s.mark_seen_delay_secs = Some(MAX_MARK_SEEN_DELAY_SECS + 1);
        assert_eq!(s.validate(), Err(SettingsError::MarkSeenDelay));
    }

    #[test]
    fn default_reminder_is_ten_minutes_and_bounded() {
        let s = Settings::default();
        assert_eq!(s.default_reminder_minutes, Some(10));
        let none = Settings {
            default_reminder_minutes: None,
            ..s
        };
        assert_eq!(none.validate(), Ok(()));
        let week = Settings {
            default_reminder_minutes: Some(7 * 24 * 60),
            ..s
        };
        assert_eq!(week.validate(), Ok(()));
        let max = Settings {
            default_reminder_minutes: Some(MAX_DEFAULT_REMINDER_MINUTES),
            ..s
        };
        assert_eq!(max.validate(), Ok(()));
        let too_far = Settings {
            default_reminder_minutes: Some(MAX_DEFAULT_REMINDER_MINUTES + 1),
            ..s
        };
        assert_eq!(too_far.validate(), Err(SettingsError::DefaultReminder));
        assert_eq!(too_far.sanitized().default_reminder_minutes, Some(10));
        assert_eq!(none.sanitized().default_reminder_minutes, None);
    }

    #[test]
    fn default_reminder_codes_round_trip() {
        for minutes in [None, Some(0), Some(10), Some(1440)] {
            assert_eq!(
                parse_default_reminder(&default_reminder_code(minutes)),
                Some(minutes)
            );
        }
        assert_eq!(default_reminder_code(None), "none");
        assert_eq!(parse_default_reminder(""), None);
        assert_eq!(parse_default_reminder("-5"), None);
        assert_eq!(parse_default_reminder("dix"), None);
    }

    #[test]
    fn mark_seen_can_be_turned_off() {
        let never = Settings {
            mark_seen_delay_secs: None,
            ..Settings::default()
        };
        assert_eq!(never.validate(), Ok(()), "jamais : permis");
        assert_eq!(never.sanitized(), never, "jamais : gardé à la relecture");
        assert!(!never.auto_marks_seen(), "aucun marquage automatique");
        assert!(Settings::default().auto_marks_seen());
        assert!(
            Settings {
                mark_seen_delay_secs: Some(0),
                ..never
            }
            .auto_marks_seen()
        );
    }

    #[test]
    fn mark_seen_delay_codes_round_trip_and_read_older_values() {
        for delay in [None, Some(0), Some(5), Some(MAX_MARK_SEEN_DELAY_SECS)] {
            assert_eq!(
                parse_mark_seen_delay(&mark_seen_delay_code(delay)),
                Some(delay)
            );
        }
        assert_eq!(mark_seen_delay_code(None), "never");
        assert_eq!(mark_seen_delay_code(Some(12)), "12");
        assert_eq!(
            parse_mark_seen_delay("12"),
            Some(Some(12)),
            "valeur enregistrée avant l'option « jamais »"
        );
        for unreadable in ["", "jamais", "-1", "+5", " 5", "5s", "99999999999"] {
            assert_eq!(parse_mark_seen_delay(unreadable), None, "{unreadable:?}");
        }
    }

    #[test]
    fn sanitized_resets_each_out_of_bounds_setting_to_its_default() {
        let chosen = Settings {
            notifications: false,
            attachment_threshold: 8 * 1024 * 1024,
            mark_seen_delay_secs: Some(12),
            ..Settings::default()
        };
        assert_eq!(chosen.sanitized(), chosen, "valide : inchangé");
        let all_wrong = Settings {
            attachment_threshold: 1,
            mark_seen_delay_secs: Some(MAX_MARK_SEEN_DELAY_SECS + 1),
            ..chosen
        };
        let fixed = all_wrong.sanitized();
        assert_eq!(fixed.validate(), Ok(()));
        assert_eq!(
            fixed,
            Settings {
                attachment_threshold: DEFAULT_ATTACHMENT_THRESHOLD,
                mark_seen_delay_secs: Some(DEFAULT_MARK_SEEN_DELAY_SECS),
                ..chosen
            },
            "les autres réglages sont gardés"
        );
    }

    #[test]
    fn notifications_follow_the_settings() {
        let mut s = Settings::default();
        assert_eq!(s.notification(mail()), Some(mail()));
        s.notification_privacy = true;
        assert_eq!(s.notification(mail()), Some(mail().without_content()));
        s.notifications = false;
        assert_eq!(s.notification(mail()), None);
    }
}
