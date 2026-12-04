//! Priorité (`PRIORITY`, RFC 5545 § 3.8.1.9) et avancement
//! (`PERCENT-COMPLETE`, § 3.8.1.8) d'une tâche.
//!
//! La priorité reçue (0 à 9, 0 : non définie) est gardée telle quelle ;
//! l'interface la lit en trois niveaux ([`PriorityLevel`]) : haute (1 à
//! 4), normale (5), basse (6 à 9), comme le propose RFC 5545 pour un
//! client à trois niveaux. Choisir un niveau écrit sa valeur
//! représentative (1, 5, 9).

/// Niveau de priorité affiché.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PriorityLevel {
    High,
    Normal,
    Low,
}

/// Rang de tri d'une tâche sans priorité (ou de priorité 0) : après
/// toutes les autres.
pub const NO_PRIORITY_RANK: i64 = 10;

/// Priorité d'une tâche, de 0 (non définie) à 9 (la plus basse).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskPriority(u8);

impl TaskPriority {
    /// Priorité `raw`, de 0 à 9 ; `None` au-delà.
    #[must_use]
    pub const fn new(raw: u8) -> Option<Self> {
        if raw <= 9 { Some(Self(raw)) } else { None }
    }

    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Valeur représentative du niveau `level` : 1, 5 ou 9.
    #[must_use]
    pub const fn of_level(level: PriorityLevel) -> Self {
        match level {
            PriorityLevel::High => Self(1),
            PriorityLevel::Normal => Self(5),
            PriorityLevel::Low => Self(9),
        }
    }

    /// Niveau affiché : haute (1 à 4), normale (5), basse (6 à 9) ;
    /// aucun pour 0.
    #[must_use]
    pub const fn level(self) -> Option<PriorityLevel> {
        match self.0 {
            1..=4 => Some(PriorityLevel::High),
            5 => Some(PriorityLevel::Normal),
            6..=9 => Some(PriorityLevel::Low),
            _ => None,
        }
    }
}

/// Niveau de la priorité `priority` (aucun si elle est absente ou à 0).
#[must_use]
pub fn level_of(priority: Option<TaskPriority>) -> Option<PriorityLevel> {
    priority.and_then(TaskPriority::level)
}

/// Rang de tri : de 1 (la plus haute) à 9, puis [`NO_PRIORITY_RANK`] pour
/// une tâche sans priorité.
#[must_use]
pub fn priority_rank(priority: Option<TaskPriority>) -> i64 {
    match priority {
        Some(priority) if priority.get() > 0 => i64::from(priority.get()),
        _ => NO_PRIORITY_RANK,
    }
}

/// Priorité d'une tâche réglée au niveau `level` (aucun : sans
/// priorité). Si la priorité `current` est déjà de ce niveau, elle est
/// gardée telle quelle (une priorité 2 reçue reste 2).
#[must_use]
pub fn priority_for(
    current: Option<TaskPriority>,
    level: Option<PriorityLevel>,
) -> Option<TaskPriority> {
    if level_of(current) == level {
        return current;
    }
    level.map(TaskPriority::of_level)
}

/// Avancement d'une tâche (`PERCENT-COMPLETE`), de 0 à 100 %.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskPercent(u8);

impl TaskPercent {
    /// Avancement `raw`, de 0 à 100 ; `None` au-delà.
    #[must_use]
    pub const fn new(raw: u8) -> Option<Self> {
        if raw <= 100 { Some(Self(raw)) } else { None }
    }

    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn p(raw: u8) -> Option<TaskPriority> {
        Some(TaskPriority::new(raw).unwrap())
    }

    #[test]
    fn priorite_de_0_a_9() {
        assert_eq!(TaskPriority::new(10), None);
        assert_eq!(TaskPriority::new(9).unwrap().get(), 9);
        assert_eq!(TaskPriority::new(0).unwrap().get(), 0);
    }

    #[test]
    fn trois_niveaux_a_l_affichage() {
        let levels: Vec<Option<PriorityLevel>> = (0..=9).map(|raw| level_of(p(raw))).collect();
        assert_eq!(
            levels,
            vec![
                None,
                Some(PriorityLevel::High),
                Some(PriorityLevel::High),
                Some(PriorityLevel::High),
                Some(PriorityLevel::High),
                Some(PriorityLevel::Normal),
                Some(PriorityLevel::Low),
                Some(PriorityLevel::Low),
                Some(PriorityLevel::Low),
                Some(PriorityLevel::Low),
            ]
        );
        assert_eq!(level_of(None), None);
    }

    #[test]
    fn niveau_saisi_ecrit_une_valeur_representative() {
        assert_eq!(priority_for(None, Some(PriorityLevel::High)), p(1));
        assert_eq!(priority_for(p(0), Some(PriorityLevel::Normal)), p(5));
        assert_eq!(priority_for(p(2), Some(PriorityLevel::Low)), p(9));
        assert_eq!(priority_for(p(7), None), None);
    }

    #[test]
    fn niveau_inchange_garde_la_valeur_recue() {
        assert_eq!(priority_for(p(2), Some(PriorityLevel::High)), p(2));
        assert_eq!(priority_for(p(8), Some(PriorityLevel::Low)), p(8));
        assert_eq!(priority_for(p(0), None), p(0));
    }

    #[test]
    fn rang_de_tri_sans_priorite_en_dernier() {
        assert_eq!(priority_rank(p(1)), 1);
        assert_eq!(priority_rank(p(9)), 9);
        assert_eq!(priority_rank(p(0)), NO_PRIORITY_RANK);
        assert_eq!(priority_rank(None), NO_PRIORITY_RANK);
    }

    #[test]
    fn avancement_de_0_a_100() {
        assert_eq!(TaskPercent::new(101), None);
        assert_eq!(TaskPercent::new(100).unwrap().get(), 100);
        assert_eq!(TaskPercent::new(0).unwrap().get(), 0);
    }
}
