//! Tâche validée (VTODO, RFC 5545 § 3.6.2), calquée sur iCalendar.
//!
//! Une tâche garde son `UID`, son titre (`SUMMARY`), ses notes
//! (`DESCRIPTION`), son échéance (`DUE`) en date seule, en heure flottante
//! ou à une heure UTC ou d'un fuseau, son état (`STATUS`), l'instant où
//! elle a été faite (`COMPLETED`), sa priorité (`PRIORITY`), son
//! avancement (`PERCENT-COMPLETE`), sa répétition (`RRULE`, appliquée
//! à l'échéance) et ses rappels (`VALARM` rapportés à l'échéance ou à
//! un instant fixé). Les autres propriétés et sous-composants restent
//! opaques, réécrits tels quels.

use crate::calendar::event::{
    EventError, EventTime, NoZones, OpaqueProperties, TextFault, check_rule_fits, check_uid,
    text_fault,
};
use crate::calendar::mail_link::MailLink;
use crate::calendar::recurrence::RecurrenceRule;
use crate::calendar::reminder::{
    MAX_REMINDERS_PER_EVENT, Reminder, ReminderAnchor, ReminderTrigger,
};
use crate::calendar::time::Instant;
use crate::calendar::zone::TimeZoneError;
use crate::ports::TimeZones;
use crate::tasks::import::next_sequence;
use crate::tasks::priority::{PriorityLevel, TaskPercent, TaskPriority, level_of, priority_for};

/// Longueur maximale d'un titre, en caractères.
pub const MAX_TASK_TITLE_CHARS: usize = 1000;
/// Longueur maximale des notes, en caractères.
pub const MAX_TASK_NOTES_CHARS: usize = 100_000;

/// État d'une tâche (`STATUS`, RFC 5545 § 3.8.1.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskStatus {
    /// À faire (`NEEDS-ACTION`).
    NeedsAction,
    /// En cours (`IN-PROCESS`).
    InProcess,
    /// Faite (`COMPLETED`).
    Completed,
    /// Annulée (`CANCELLED`).
    Cancelled,
}

/// Champ texte d'une tâche, pour situer une erreur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskField {
    Uid,
    Title,
    Notes,
    /// `UID` de la tâche parente (`RELATED-TO;RELTYPE=PARENT`).
    Parent,
}

/// Tâche refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TaskError {
    #[error("tâche sans UID")]
    NoUid,
    /// Une tâche saisie a un titre ([`super::edit`]).
    #[error("tâche sans titre")]
    NoTitle,
    #[error("champ {0:?} trop long")]
    TooLong(TaskField),
    #[error("champ {0:?} avec un caractère interdit")]
    InvalidCharacter(TaskField),
    #[error("fuseau inconnu")]
    UnknownTimeZone,
    #[error("heure hors des années 1 à 9999")]
    OutOfRange,
    /// Une tâche n'est pas sa propre parente.
    #[error("tâche parente d'elle-même")]
    OwnParent,
    /// Une tâche répétée a une échéance, à laquelle la règle s'applique.
    #[error("répétition sans échéance")]
    RuleWithoutDue,
    /// Échéance d'un jour entier : la règle ne fixe pas d'heure.
    #[error("règle à heure fixe pour une échéance sans heure")]
    RuleNotAllDay,
    /// `UNTIL` d'une autre forme que l'échéance (date, flottant, UTC).
    #[error("fin de répétition d'une autre forme que l'échéance")]
    UntilKindMismatch,
    /// Répétition saisie refusée (jours, fin, intervalle, nombre).
    #[error("répétition refusée")]
    InvalidRepeat,
    /// Rappel qui ne se rapporte ni à l'échéance ni à un instant fixé, ou
    /// plus de [`MAX_REMINDERS_PER_EVENT`] rappels.
    #[error("rappels refusés")]
    Reminder,
}

impl From<TimeZoneError> for TaskError {
    fn from(error: TimeZoneError) -> Self {
        match error {
            TimeZoneError::UnknownZone => Self::UnknownTimeZone,
            TimeZoneError::OutOfRange => Self::OutOfRange,
        }
    }
}

/// Tâche saisie ou lue, non validée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskInput {
    pub uid: String,
    /// Titre (`SUMMARY`), d'une ligne ; peut être vide pour une tâche lue.
    pub title: String,
    /// Notes (`DESCRIPTION`), sur plusieurs lignes.
    pub notes: String,
    /// Échéance (`DUE`) : un jour, ou un jour et une heure.
    pub due: Option<EventTime>,
    /// État (`STATUS`) ; absent s'il n'est pas donné.
    pub status: Option<TaskStatus>,
    /// Instant où la tâche a été faite (`COMPLETED`, UTC).
    pub completed: Option<Instant>,
    /// `UID` de la tâche parente (`RELATED-TO;RELTYPE=PARENT`), pour une
    /// sous-tâche ([`super::subtasks`]).
    pub parent: Option<String>,
    /// Priorité (`PRIORITY`), telle que reçue.
    pub priority: Option<TaskPriority>,
    /// Avancement (`PERCENT-COMPLETE`), tel que reçu.
    pub percent: Option<TaskPercent>,
    /// Répétition (`RRULE`), appliquée à l'échéance : chaque fois qu'elle
    /// est cochée, la tâche avance à l'échéance suivante
    /// ([`super::repeat`]).
    pub rule: Option<RecurrenceRule>,
    /// Rappels (`VALARM` `ACTION:DISPLAY`) : décalage de l'échéance
    /// (`RELATED=END`, RFC 5545 § 3.8.6.3) ou instant fixé.
    pub reminders: Vec<Reminder>,
    /// Propriétés et sous-composants inconnus, réécrits tels quels.
    pub extra: OpaqueProperties,
    /// Lien vers le mail d'où la tâche a été créée, propre au poste :
    /// jamais écrit dans un VTODO exporté ou synchronisé.
    pub mail_link: Option<MailLink>,
}

impl TaskInput {
    /// Tâche `uid` sans titre, notes, échéance ni état.
    #[must_use]
    pub fn new(uid: impl Into<String>) -> Self {
        Self {
            uid: uid.into(),
            title: String::new(),
            notes: String::new(),
            due: None,
            status: None,
            completed: None,
            parent: None,
            priority: None,
            percent: None,
            rule: None,
            reminders: Vec::new(),
            extra: OpaqueProperties::default(),
            mail_link: None,
        }
    }
}

/// Tâche validée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task(TaskInput);

impl Task {
    /// Tâche validée :
    /// - `UID` accepté par [`check_uid`] (celui des événements) ;
    /// - titre sans caractère de contrôle, notes sans autre que saut de
    ///   ligne et tabulation, aucun caractère de mise en forme invisible
    ///   ou bidirectionnel hormis un liant entre deux caractères visibles,
    ///   longueurs bornées ([`MAX_TASK_TITLE_CHARS`],
    ///   [`MAX_TASK_NOTES_CHARS`]) ;
    /// - parent, s'il y en a un, accepté comme un `UID` et autre que la
    ///   tâche elle-même ([`TaskError::OwnParent`]) ;
    /// - au plus [`MAX_REMINDERS_PER_EVENT`] rappels, chacun rapporté à
    ///   l'échéance (`RELATED=END`) ou à un instant fixé : un décalage du
    ///   début (`DTSTART`, que le modèle ne lit pas) est refusé ;
    /// - fuseau de l'échéance connu du port `zones` ;
    /// - répétition seulement avec une échéance (`RuleWithoutDue`), à
    ///   laquelle elle s'applique ([`check_rule_fits`]).
    pub fn new(input: TaskInput, zones: &impl TimeZones) -> Result<Self, TaskError> {
        Self::validate(input, Some(zones))
    }

    /// Tâche relue par un adaptateur de stockage, et seulement pour cela
    /// (toute saisie passe par [`Self::new`]) : mêmes règles, sans
    /// consulter les fuseaux (un fuseau retiré de la base depuis
    /// l'écriture ne rend pas la tâche illisible).
    pub fn from_stored(input: TaskInput) -> Result<Self, TaskError> {
        Self::validate(input, None::<&NoZones>)
    }

    fn validate<Z: TimeZones>(input: TaskInput, zones: Option<&Z>) -> Result<Self, TaskError> {
        check_uid(&input.uid).map_err(uid_error)?;
        check(TaskField::Title, &input.title, MAX_TASK_TITLE_CHARS, false)?;
        check(TaskField::Notes, &input.notes, MAX_TASK_NOTES_CHARS, true)?;
        if let Some(parent) = &input.parent {
            check_parent(&input.uid, parent)?;
        }
        let on_start = |reminder: &Reminder| {
            matches!(
                reminder.trigger(),
                ReminderTrigger::Relative {
                    anchor: ReminderAnchor::Start,
                    ..
                }
            )
        };
        if input.reminders.len() > MAX_REMINDERS_PER_EVENT || input.reminders.iter().any(on_start) {
            return Err(TaskError::Reminder);
        }
        if let (Some(EventTime::Zoned { local, zone }), Some(zones)) = (&input.due, zones) {
            zones.resolve(zone, *local)?;
        }
        if let Some(rule) = &input.rule {
            let due = input.due.as_ref().ok_or(TaskError::RuleWithoutDue)?;
            check_rule_fits(rule, due).map_err(|error| match error {
                EventError::RuleNotAllDay => TaskError::RuleNotAllDay,
                _ => TaskError::UntilKindMismatch,
            })?;
        }
        Ok(Self(input))
    }

    #[must_use]
    pub const fn input(&self) -> &TaskInput {
        &self.0
    }

    #[must_use]
    pub fn into_input(self) -> TaskInput {
        self.0
    }

    #[must_use]
    pub fn uid(&self) -> &str {
        &self.0.uid
    }

    /// `UID` de la tâche parente, pour une sous-tâche.
    #[must_use]
    pub fn parent(&self) -> Option<&str> {
        self.0.parent.as_deref()
    }

    /// Faite : état `COMPLETED`, ou sans état mais datée de sa fin
    /// (`COMPLETED`, que certains clients écrivent seule).
    #[must_use]
    pub fn is_done(&self) -> bool {
        match self.0.status {
            Some(status) => status == TaskStatus::Completed,
            None => self.0.completed.is_some(),
        }
    }

    /// La même tâche cochée à l'instant `at` : état `COMPLETED`, datée de
    /// `at`, révision augmentée. Une tâche déjà faite et datée de sa fin
    /// reste inchangée.
    #[must_use]
    pub fn completed_at(&self, at: Instant) -> Self {
        if self.is_done() && self.0.completed.is_some() {
            return self.clone();
        }
        let mut input = self.0.clone();
        input.completed = Some(at);
        input.status = Some(TaskStatus::Completed);
        input.extra = next_sequence(&input.extra);
        Self(input)
    }

    /// La même tâche sans aucun rappel, lu dans le modèle (échéance,
    /// instant fixé) ou gardé parmi ses propriétés inconnues (`VALARM`) :
    /// ceux d'une tâche reçue sont ceux de l'expéditeur.
    #[must_use]
    pub fn without_reminders(&self) -> Self {
        let mut input = self.0.clone();
        input.reminders.clear();
        input.extra = input.extra.without_alarms();
        Self(input)
    }

    /// La même tâche au premier niveau, sans parente.
    #[must_use]
    pub fn without_parent(&self) -> Self {
        let mut input = self.0.clone();
        input.parent = None;
        Self(input)
    }

    /// La même tâche sans lien vers un mail, pour la partager hors de
    /// Norelly (export, synchronisation).
    #[must_use]
    pub fn without_mail_link(&self) -> Self {
        self.with_mail_link(None)
    }

    /// La même tâche reliée au mail `link` (aucun : sans lien).
    #[must_use]
    pub fn with_mail_link(&self, link: Option<MailLink>) -> Self {
        let mut input = self.0.clone();
        input.mail_link = link;
        Self(input)
    }

    /// Niveau de priorité affiché ([`level_of`]).
    #[must_use]
    pub fn priority_level(&self) -> Option<PriorityLevel> {
        level_of(self.0.priority)
    }

    /// La même tâche réglée au niveau de priorité `level` ([`priority_for`] :
    /// une priorité reçue de même niveau est gardée).
    #[must_use]
    pub fn with_priority(&self, level: Option<PriorityLevel>) -> Self {
        let mut input = self.0.clone();
        input.priority = priority_for(input.priority, level);
        Self(input)
    }

    /// En cours : état `IN-PROCESS`.
    #[must_use]
    pub fn is_in_process(&self) -> bool {
        self.0.status == Some(TaskStatus::InProcess)
    }

    /// La même tâche marquée en cours (`on` : état `IN-PROCESS`, sans
    /// instant de fin) ou plus en cours (`IN-PROCESS` devient
    /// `NEEDS-ACTION` ; une tâche qui n'était pas en cours ne change pas).
    /// L'avancement reçu est gardé.
    #[must_use]
    pub fn in_process(&self, on: bool) -> Self {
        let mut input = self.0.clone();
        if on {
            input.status = Some(TaskStatus::InProcess);
            input.completed = None;
        } else if self.is_in_process() {
            input.status = Some(TaskStatus::NeedsAction);
        }
        Self(input)
    }

    /// La même tâche décochée : à faire (`NEEDS-ACTION`), sans instant de
    /// fin.
    #[must_use]
    pub fn reopened(&self) -> Self {
        let mut input = self.0.clone();
        input.status = Some(TaskStatus::NeedsAction);
        input.completed = None;
        input.extra = next_sequence(&input.extra);
        Self(input)
    }

    /// La même tâche remise à zéro : décochée ([`Task::reopened`]), ni en
    /// cours ni avancée.
    #[must_use]
    pub(crate) fn restarted(&self) -> Self {
        let mut input = self.reopened().0;
        input.percent = None;
        Self(input)
    }
}

/// Parent reçu d'un fichier ou d'un serveur (`raw`) pour la tâche
/// `own_uid`.
#[must_use]
pub fn received_parent(own_uid: &str, raw: &str) -> Option<String> {
    let parent = raw.trim();
    (check_parent(own_uid, parent).is_ok()).then(|| parent.to_owned())
}

/// Parent `parent` accepté pour la tâche `own_uid` : un `UID` accepté par
/// [`check_uid`], autre que le sien.
fn check_parent(own_uid: &str, parent: &str) -> Result<(), TaskError> {
    check_uid(parent).map_err(|error| match error {
        EventError::TooLong(_) => TaskError::TooLong(TaskField::Parent),
        _ => TaskError::InvalidCharacter(TaskField::Parent),
    })?;
    if parent == own_uid {
        return Err(TaskError::OwnParent);
    }
    Ok(())
}

/// Erreur d'un `UID` refusé par [`check_uid`].
const fn uid_error(error: EventError) -> TaskError {
    match error {
        EventError::NoUid => TaskError::NoUid,
        EventError::TooLong(_) => TaskError::TooLong(TaskField::Uid),
        _ => TaskError::InvalidCharacter(TaskField::Uid),
    }
}

/// Texte `text` du champ `field` accepté ([`text_fault`]).
fn check(
    field: TaskField,
    text: &str,
    max_chars: usize,
    multi_line: bool,
) -> Result<(), TaskError> {
    match text_fault(text, max_chars, multi_line) {
        None => Ok(()),
        Some(TextFault::TooLong) => Err(TaskError::TooLong(field)),
        Some(TextFault::InvalidCharacter) => Err(TaskError::InvalidCharacter(field)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
