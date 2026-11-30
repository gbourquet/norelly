//! Agenda (ADR-018) : un nom, une couleur, un état affiché ou masqué ;
//! rattaché à un compte mail ou « Sur cet ordinateur » (hors compte).

use crate::account::AccountId;
use crate::connection::is_format_char;
use crate::labels::LabelColor;

/// Longueur maximale du nom d'un agenda, en caractères.
pub const MAX_CALENDAR_NAME_CHARS: usize = 100;

/// Agenda refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CalendarError {
    #[error("un agenda a un nom")]
    NoName,
    #[error("nom d'agenda trop long")]
    TooLong,
    #[error("nom d'agenda avec un caractère interdit")]
    InvalidCharacter,
}

/// Nom d'un agenda : sans blanc de début ni de fin, non vide, sans
/// caractère de contrôle ni de mise en forme, au plus
/// [`MAX_CALENDAR_NAME_CHARS`] caractères.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CalendarName(String);

impl CalendarName {
    pub fn new(raw: &str) -> Result<Self, CalendarError> {
        let name = raw.trim();
        if name.is_empty() {
            return Err(CalendarError::NoName);
        }
        if name.chars().count() > MAX_CALENDAR_NAME_CHARS {
            return Err(CalendarError::TooLong);
        }
        if name.chars().any(|c| c.is_control() || is_format_char(c)) {
            return Err(CalendarError::InvalidCharacter);
        }
        Ok(Self(name.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// À qui est rattaché un agenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CalendarOwner {
    /// Un compte mail (son agenda principal ou un autre).
    Account(AccountId),
    /// « Sur cet ordinateur » : hors compte (usage sans compte,
    /// abonnements).
    ThisComputer,
}

/// Agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calendar {
    pub name: CalendarName,
    pub color: LabelColor,
    pub visible: bool,
    pub owner: CalendarOwner,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn nom_valide_et_nettoye() {
        assert_eq!(CalendarName::new("  Travail ").unwrap().as_str(), "Travail");
        assert_eq!(CalendarName::new("   "), Err(CalendarError::NoName));
        assert_eq!(
            CalendarName::new(&"a".repeat(MAX_CALENDAR_NAME_CHARS + 1)),
            Err(CalendarError::TooLong)
        );
        assert!(CalendarName::new(&"é".repeat(MAX_CALENDAR_NAME_CHARS)).is_ok());
        assert_eq!(
            CalendarName::new("Travail\nPerso"),
            Err(CalendarError::InvalidCharacter)
        );
        assert_eq!(
            CalendarName::new("Travail\u{202E}"),
            Err(CalendarError::InvalidCharacter)
        );
    }

    #[test]
    fn agenda_d_un_compte_ou_de_cet_ordinateur() {
        let calendar = Calendar {
            name: CalendarName::new("Famille").unwrap(),
            color: LabelColor::parse("#3366cc").unwrap(),
            visible: true,
            owner: CalendarOwner::ThisComputer,
        };
        assert_eq!(calendar.name.as_str(), "Famille");
        let account = CalendarOwner::Account(AccountId::new(1).unwrap());
        assert_ne!(account, CalendarOwner::ThisComputer);
    }
}
