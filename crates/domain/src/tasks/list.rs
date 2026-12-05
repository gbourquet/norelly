//! Listes de tâches : un nom ; une liste par défaut, « Mes tâches », créée
//! d'office et jamais supprimée.

use crate::calendar::event::{TextFault, text_fault};

/// Longueur maximale du nom d'une liste, en caractères.
pub const MAX_TASK_LIST_NAME_CHARS: usize = 100;

/// Liste refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TaskListError {
    #[error("une liste a un nom")]
    NoName,
    #[error("nom de liste trop long")]
    TooLong,
    #[error("nom de liste avec un caractère interdit")]
    InvalidCharacter,
    /// Une autre liste porte déjà ce nom ([`check_list_name_free`]).
    #[error("nom de liste déjà pris")]
    NameTaken,
}

/// Nom d'une liste : sans blanc de début ni de fin, non vide, sans
/// caractère de contrôle ni de mise en forme (hormis un liant entre deux
/// caractères visibles), au plus [`MAX_TASK_LIST_NAME_CHARS`] caractères.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TaskListName(String);

impl TaskListName {
    pub fn new(raw: &str) -> Result<Self, TaskListError> {
        let name = raw.trim();
        if name.is_empty() {
            return Err(TaskListError::NoName);
        }
        match text_fault(name, MAX_TASK_LIST_NAME_CHARS, false) {
            None => Ok(Self(name.to_owned())),
            Some(TextFault::TooLong) => Err(TaskListError::TooLong),
            Some(TextFault::InvalidCharacter) => Err(TaskListError::InvalidCharacter),
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Liste de tâches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskList {
    pub name: TaskListName,
}

/// Identifiant d'une liste enregistrée (strictement positif).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskListId(i64);

impl TaskListId {
    #[must_use]
    pub fn new(raw: i64) -> Option<Self> {
        (raw > 0).then_some(Self(raw))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Liste enregistrée. La liste par défaut existe d'office
/// ([`needs_default_list`]), une seule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTaskList {
    pub id: TaskListId,
    pub list: TaskList,
    pub default: bool,
}

impl StoredTaskList {
    /// La liste par défaut ne se supprime pas : elle serait recréée.
    #[must_use]
    pub const fn can_be_deleted(&self) -> bool {
        !self.default
    }
}

/// Le nom `name` est libre : aucune liste de `existing`, sauf `except` (la
/// liste renommée), ne porte ce nom, à la casse près.
///
/// # Errors
/// [`TaskListError::NameTaken`] si le nom est déjà pris.
pub fn check_list_name_free(
    name: &TaskListName,
    existing: &[StoredTaskList],
    except: Option<TaskListId>,
) -> Result<(), TaskListError> {
    let key = name.as_str().to_lowercase();
    let taken = existing
        .iter()
        .any(|stored| Some(stored.id) != except && stored.list.name.as_str().to_lowercase() == key);
    if taken {
        return Err(TaskListError::NameTaken);
    }
    Ok(())
}

/// Il manque la liste par défaut parmi `existing`.
#[must_use]
pub fn needs_default_list(existing: &[StoredTaskList]) -> bool {
    !existing.iter().any(|stored| stored.default)
}

/// Liste par défaut nommée `name` (nom choisi par l'interface, dans la
/// langue de l'utilisateur : « Mes tâches »).
#[must_use]
pub fn default_task_list(name: TaskListName) -> TaskList {
    TaskList { name }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn stored(id: i64, name: &str, default: bool) -> StoredTaskList {
        StoredTaskList {
            id: TaskListId::new(id).unwrap(),
            list: TaskList {
                name: TaskListName::new(name).unwrap(),
            },
            default,
        }
    }

    #[test]
    fn nom_valide_et_nettoye() {
        assert_eq!(TaskListName::new("  Courses ").unwrap().as_str(), "Courses");
        assert_eq!(TaskListName::new("  "), Err(TaskListError::NoName));
        assert_eq!(
            TaskListName::new(&"a".repeat(MAX_TASK_LIST_NAME_CHARS + 1)),
            Err(TaskListError::TooLong)
        );
        assert!(TaskListName::new(&"é".repeat(MAX_TASK_LIST_NAME_CHARS)).is_ok());
        assert_eq!(
            TaskListName::new("Courses\nMaison"),
            Err(TaskListError::InvalidCharacter)
        );
        assert_eq!(
            TaskListName::new("Courses\u{202E}"),
            Err(TaskListError::InvalidCharacter)
        );
        let family = "Famille \u{1F468}\u{200D}\u{1F469}";
        assert_eq!(TaskListName::new(family).unwrap().as_str(), family);
    }

    #[test]
    fn identifiant_positif() {
        assert_eq!(TaskListId::new(0), None);
        assert_eq!(TaskListId::new(-3), None);
        assert_eq!(TaskListId::new(4).unwrap().get(), 4);
    }

    #[test]
    fn liste_par_defaut_creee_d_office_et_non_supprimable() {
        assert!(needs_default_list(&[]));
        assert!(needs_default_list(&[stored(1, "Courses", false)]));
        assert!(!needs_default_list(&[
            stored(1, "Courses", false),
            stored(2, "Mes tâches", true)
        ]));
        assert!(!stored(2, "Mes tâches", true).can_be_deleted());
        assert!(stored(1, "Courses", false).can_be_deleted());
        let name = TaskListName::new("Mes tâches").unwrap();
        assert_eq!(default_task_list(name.clone()).name, name);
    }

    #[test]
    fn nom_libre_a_la_casse_pres() {
        let existing = [stored(1, "Mes tâches", true), stored(2, "Courses", false)];
        let name = |raw: &str| TaskListName::new(raw).unwrap();
        assert_eq!(
            check_list_name_free(&name("COURSES"), &existing, None),
            Err(TaskListError::NameTaken)
        );
        assert_eq!(
            check_list_name_free(&name("MES TÂCHES"), &existing, None),
            Err(TaskListError::NameTaken)
        );
        assert_eq!(
            check_list_name_free(&name("Travail"), &existing, None),
            Ok(())
        );
        // Renommer une liste en elle-même (autre casse) : accepté.
        assert_eq!(
            check_list_name_free(&name("courses"), &existing, TaskListId::new(2)),
            Ok(())
        );
        assert_eq!(
            check_list_name_free(&name("Courses"), &existing, TaskListId::new(1)),
            Err(TaskListError::NameTaken)
        );
    }
}
