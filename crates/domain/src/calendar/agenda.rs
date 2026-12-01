//! Agenda (ADR-018) : un nom, une couleur, un état affiché ou masqué ;
//! rattaché à un compte mail ou « Sur cet ordinateur » (hors compte).

use super::event::has_hidden_format;
use crate::account::AccountId;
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
    /// Le propriétaire a déjà un agenda de ce nom ([`check_name_free`]).
    #[error("nom d'agenda déjà pris")]
    NameTaken,
}

/// Nom d'un agenda : sans blanc de début ni de fin, non vide, sans
/// caractère de contrôle ni de mise en forme (hormis un liant entre deux
/// caractères visibles, comme dans les textes d'événement), au plus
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
        if name.chars().any(char::is_control) || has_hidden_format(name) {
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

/// Identifiant d'un agenda enregistré (strictement positif).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CalendarId(i64);

impl CalendarId {
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Agenda enregistré. Chaque compte et cet ordinateur ont un agenda
/// principal, créé d'office ([`missing_primary_owners`]), au plus un
/// chacun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCalendar {
    pub id: CalendarId,
    pub calendar: Calendar,
    pub primary: bool,
}

impl StoredCalendar {
    /// Un agenda principal ne se supprime pas : il serait recréé.
    #[must_use]
    pub const fn can_be_deleted(&self) -> bool {
        !self.primary
    }
}

/// Le nom `name` est libre chez `owner` : aucun de ses agendas de
/// `existing`, sauf `except` (l'agenda renommé), ne porte ce nom, à la
/// casse près. Deux propriétaires peuvent avoir un agenda du même nom (les
/// agendas principaux des comptes s'appellent tous pareil) : la liste les
/// range sous leur propriétaire.
///
/// # Errors
/// [`CalendarError::NameTaken`] si le nom est déjà pris.
pub fn check_name_free(
    name: &CalendarName,
    owner: CalendarOwner,
    existing: &[StoredCalendar],
    except: Option<CalendarId>,
) -> Result<(), CalendarError> {
    let key = name.as_str().to_lowercase();
    let taken = existing.iter().any(|stored| {
        Some(stored.id) != except
            && stored.calendar.owner == owner
            && stored.calendar.name.as_str().to_lowercase() == key
    });
    if taken {
        return Err(CalendarError::NameTaken);
    }
    Ok(())
}

/// Couleurs des agendas principaux : cet ordinateur prend la première,
/// les comptes les suivantes à tour de rôle (selon leur identifiant).
pub const PRIMARY_CALENDAR_COLORS: [LabelColor; 8] = [
    LabelColor::new(0x33, 0x66, 0xcc),
    LabelColor::new(0x2e, 0x85, 0x40),
    LabelColor::new(0xd9, 0x82, 0x2b),
    LabelColor::new(0x7d, 0x4c, 0xdb),
    LabelColor::new(0xc0, 0x39, 0x2b),
    LabelColor::new(0x13, 0x8d, 0x90),
    LabelColor::new(0xc2, 0x18, 0x5b),
    LabelColor::new(0x8d, 0x6e, 0x63),
];

/// Propriétaires qui n'ont pas encore d'agenda principal : cet
/// ordinateur, puis chaque compte de `accounts` dans leur ordre. Les
/// agendas d'un compte absent de `accounts` sont ignorés.
#[must_use]
pub fn missing_primary_owners(
    accounts: &[AccountId],
    existing: &[StoredCalendar],
) -> Vec<CalendarOwner> {
    let has_primary = |owner: CalendarOwner| {
        existing
            .iter()
            .any(|stored| stored.primary && stored.calendar.owner == owner)
    };
    std::iter::once(CalendarOwner::ThisComputer)
        .chain(accounts.iter().copied().map(CalendarOwner::Account))
        .filter(|owner| !has_primary(*owner))
        .collect()
}

/// Agenda principal de `owner`, affiché, nommé `name` (nom choisi par
/// l'interface, dans la langue de l'utilisateur), de la couleur de
/// [`PRIMARY_CALENDAR_COLORS`] qui revient au propriétaire.
#[must_use]
pub fn primary_calendar(owner: CalendarOwner, name: CalendarName) -> Calendar {
    let rank = match owner {
        CalendarOwner::ThisComputer => 0,
        CalendarOwner::Account(id) => {
            usize::try_from(id.get().rem_euclid(PRIMARY_CALENDAR_COLORS.len() as i64)).unwrap_or(0)
        }
    };
    Calendar {
        name,
        color: PRIMARY_CALENDAR_COLORS[rank],
        visible: true,
        owner,
    }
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
        assert_eq!(
            CalendarName::new("Travail\u{200D}"),
            Err(CalendarError::InvalidCharacter)
        );
    }

    #[test]
    fn nom_avec_liants_accepte() {
        for name in [
            "Famille \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
            "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}",
        ] {
            assert_eq!(CalendarName::new(name).unwrap().as_str(), name);
        }
    }

    fn stored(id: i64, owner: CalendarOwner, primary: bool) -> StoredCalendar {
        StoredCalendar {
            id: CalendarId::new(id).unwrap(),
            calendar: Calendar {
                name: CalendarName::new("Agenda").unwrap(),
                color: LabelColor::new(1, 2, 3),
                visible: true,
                owner,
            },
            primary,
        }
    }

    #[test]
    fn identifiant_positif() {
        assert_eq!(CalendarId::new(0), None);
        assert_eq!(CalendarId::new(-1), None);
        assert_eq!(CalendarId::new(7).unwrap().get(), 7);
    }

    #[test]
    fn agendas_principaux_manquants() {
        let one = AccountId::new(1).unwrap();
        let two = AccountId::new(2).unwrap();
        // Base vide : cet ordinateur puis chaque compte, dans l'ordre.
        assert_eq!(
            missing_primary_owners(&[one, two], &[]),
            vec![
                CalendarOwner::ThisComputer,
                CalendarOwner::Account(one),
                CalendarOwner::Account(two)
            ]
        );
        // Un agenda qui n'est pas principal ne compte pas.
        let existing = [
            stored(1, CalendarOwner::ThisComputer, true),
            stored(2, CalendarOwner::Account(one), false),
            stored(3, CalendarOwner::Account(two), true),
        ];
        assert_eq!(
            missing_primary_owners(&[one, two], &existing),
            vec![CalendarOwner::Account(one)]
        );
        // Agenda d'un compte disparu : ignoré.
        assert_eq!(missing_primary_owners(&[two], &existing), vec![]);
    }

    #[test]
    fn agenda_principal_cree_affiche_et_colore() {
        let name = CalendarName::new("Agenda").unwrap();
        let local = primary_calendar(CalendarOwner::ThisComputer, name.clone());
        assert_eq!(local.name, name);
        assert!(local.visible);
        assert_eq!(local.owner, CalendarOwner::ThisComputer);
        assert_eq!(local.color, PRIMARY_CALENDAR_COLORS[0]);
        // Les comptes prennent les couleurs suivantes, à tour de rôle.
        let account = |id| {
            primary_calendar(
                CalendarOwner::Account(AccountId::new(id).unwrap()),
                name.clone(),
            )
            .color
        };
        assert_eq!(account(1), PRIMARY_CALENDAR_COLORS[1]);
        assert_ne!(account(1), account(2));
        let n = i64::try_from(PRIMARY_CALENDAR_COLORS.len()).unwrap();
        assert_eq!(account(n), PRIMARY_CALENDAR_COLORS[0]);
        // Couleurs du design : lisibles avec un texte blanc ou noir.
        assert!(PRIMARY_CALENDAR_COLORS.len() >= 6);
    }

    #[test]
    fn agenda_principal_non_supprimable() {
        assert!(!stored(1, CalendarOwner::ThisComputer, true).can_be_deleted());
        assert!(stored(2, CalendarOwner::ThisComputer, false).can_be_deleted());
    }

    #[test]
    fn nom_libre_chez_le_proprietaire_a_la_casse_pres() {
        let one = CalendarOwner::Account(AccountId::new(1).unwrap());
        let named = |id, owner, raw: &str| {
            let mut s = stored(id, owner, false);
            s.calendar.name = CalendarName::new(raw).unwrap();
            s
        };
        let existing = [
            named(1, CalendarOwner::ThisComputer, "Famille"),
            named(2, one, "Travail"),
        ];
        let name = |raw: &str| CalendarName::new(raw).unwrap();
        // Même nom chez le même propriétaire, casse comprise : refusé.
        assert_eq!(
            check_name_free(
                &name("FAMILLE"),
                CalendarOwner::ThisComputer,
                &existing,
                None
            ),
            Err(CalendarError::NameTaken)
        );
        // Chez un autre propriétaire : accepté.
        assert_eq!(
            check_name_free(&name("Famille"), one, &existing, None),
            Ok(())
        );
        assert_eq!(
            check_name_free(
                &name("Travail"),
                CalendarOwner::ThisComputer,
                &existing,
                None
            ),
            Ok(())
        );
        // Renommer un agenda en lui-même (autre casse) : accepté.
        assert_eq!(
            check_name_free(&name("travail"), one, &existing, CalendarId::new(2)),
            Ok(())
        );
        assert_eq!(
            check_name_free(&name("Travail"), one, &existing, CalendarId::new(1)),
            Err(CalendarError::NameTaken)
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
