//! Tâche telle que stockée en JSON (colonne `tasks.data`), relue puis
//! revalidée par le domaine ([`Task::from_stored`]). Le `UID` est dans sa
//! propre colonne, la parente (`parent_uid`) et les propriétés inconnues
//! aussi. Les dates, la règle de répétition et les rappels sont stockés
//! comme ceux des événements ([`TimeRecord`], [`RuleRecord`],
//! [`ReminderRecord`]) ; l'instant de fin en secondes Unix ; la priorité
//! et l'avancement tels que reçus ; le lien vers le mail d'origine comme
//! celui d'un événement (compte, `Message-ID`).

use std::fmt;

use norelly_domain::account::AccountId;
use norelly_domain::calendar::event::OpaqueProperties;
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::calendar::recurrence::MAX_RULE_PART_VALUES;
use norelly_domain::calendar::reminder::MAX_REMINDERS_PER_EVENT;
use norelly_domain::calendar::time::{Instant, MAX_TIME_ZONE_ID_LEN};
use norelly_domain::compose::draft::MAX_MESSAGE_ID_LEN;
use norelly_domain::ports::StoreError;
use norelly_domain::tasks::priority::{TaskPercent, TaskPriority};
use norelly_domain::tasks::task::{
    MAX_TASK_NOTES_CHARS, MAX_TASK_TITLE_CHARS, Task, TaskError, TaskInput, TaskStatus,
};
use serde::{Deserialize, Serialize};

use crate::calendar::record::{ReminderRecord, RuleRecord, TimeRecord};

/// Octets au plus d'une chaîne JSON de `chars` caractères (échappement
/// `\u00XX` dans le pire cas).
const fn json_text(chars: usize) -> usize {
    2 + 6 * chars
}

/// Octets au plus du JSON d'une tâche que le domaine accepte : titre,
/// notes, échéance, lien vers un mail, règle (neuf parties d'au plus
/// [`MAX_RULE_PART_VALUES`] valeurs, au plus 16 octets chacune), rappels
/// (une quarantaine d'octets chacun), plus 256 octets de clés et de
/// nombres.
const WORST_TASK_BYTES: usize = 256
    + 40 * MAX_REMINDERS_PER_EVENT
    + json_text(MAX_TASK_TITLE_CHARS)
    + json_text(MAX_TASK_NOTES_CHARS)
    + 64
    + json_text(MAX_TIME_ZONE_ID_LEN)
    + json_text(MAX_MESSAGE_ID_LEN)
    + 9 * MAX_RULE_PART_VALUES * 16;

/// Taille maximale relue de la colonne `data` : le double de
/// [`WORST_TASK_BYTES`], marge pour les champs à venir. Au-delà, la ligne
/// est écartée sans être lue.
pub(super) const MAX_TASK_DATA_BYTES: usize = 2 * WORST_TASK_BYTES;

/// Défaut d'une tâche en base, sans rien de son contenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TaskDefect {
    TooLarge,
    Json,
    Time,
    MailLink,
    /// Priorité ou avancement hors bornes.
    Value,
    Rule,
    Task(TaskError),
}

impl fmt::Display for TaskDefect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("JSON trop gros"),
            Self::Json => f.write_str("JSON illisible"),
            Self::Time => f.write_str("date, fuseau ou instant hors bornes"),
            Self::MailLink => f.write_str("lien vers un mail invalide"),
            Self::Value => f.write_str("priorité ou avancement hors bornes"),
            Self::Rule => f.write_str("règle de répétition refusée"),
            // Refus du domaine : une nature, jamais une valeur.
            Self::Task(e) => write!(f, "tâche refusée : {e}"),
        }
    }
}

/// État d'une tâche annulée tel qu'écrit dans le JSON
/// ([`StatusRecord::Cancelled`]).
pub(super) const CANCELLED: &str = "CANCELLED";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
enum StatusRecord {
    #[serde(rename = "NEEDS-ACTION")]
    NeedsAction,
    #[serde(rename = "IN-PROCESS")]
    InProcess,
    #[serde(rename = "COMPLETED")]
    Completed,
    #[serde(rename = "CANCELLED")]
    Cancelled,
}

impl StatusRecord {
    const fn of(status: TaskStatus) -> Self {
        match status {
            TaskStatus::NeedsAction => Self::NeedsAction,
            TaskStatus::InProcess => Self::InProcess,
            TaskStatus::Completed => Self::Completed,
            TaskStatus::Cancelled => Self::Cancelled,
        }
    }

    const fn status(self) -> TaskStatus {
        match self {
            Self::NeedsAction => TaskStatus::NeedsAction,
            Self::InProcess => TaskStatus::InProcess,
            Self::Completed => TaskStatus::Completed,
            Self::Cancelled => TaskStatus::Cancelled,
        }
    }
}

/// Tâche en JSON : les champs vides ne sont pas écrits.
#[derive(Debug, Serialize, Deserialize)]
struct TaskRecord {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    due: Option<TimeRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<StatusRecord>,
    /// Instant de fin, secondes Unix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    completed: Option<i64>,
    /// Lien vers le mail d'origine : compte, `Message-ID`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mail: Option<(i64, String)>,
    /// Priorité (0 à 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    priority: Option<u8>,
    /// Avancement (0 à 100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule: Option<RuleRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reminders: Vec<ReminderRecord>,
}

/// JSON de la tâche `task` (sans son `UID` ni ses propriétés inconnues).
pub(super) fn encode(task: &Task) -> Result<String, StoreError> {
    let input = task.input();
    let record = TaskRecord {
        title: input.title.clone(),
        notes: input.notes.clone(),
        due: input.due.as_ref().map(TimeRecord::of),
        status: input.status.map(StatusRecord::of),
        completed: input.completed.map(Instant::unix_seconds),
        mail: input
            .mail_link
            .as_ref()
            .map(|link| (link.account().get(), link.message_id().to_owned())),
        priority: input.priority.map(TaskPriority::get),
        percent: input.percent.map(TaskPercent::get),
        rule: input.rule.as_ref().map(RuleRecord::of),
        reminders: input.reminders.iter().map(ReminderRecord::of).collect(),
    };
    serde_json::to_string(&record).map_err(|e| StoreError(format!("tâche en JSON : {e}")))
}

/// Tâche `uid`, de parente `parent` (colonne `parent_uid`), relue de
/// `data` et de ses propriétés inconnues `extra`, revalidée par le domaine.
pub(super) fn decode(
    uid: &str,
    parent: Option<String>,
    data: &str,
    extra: String,
) -> Result<Task, TaskDefect> {
    if data.len() > MAX_TASK_DATA_BYTES {
        return Err(TaskDefect::TooLarge);
    }
    let record: TaskRecord = serde_json::from_str(data).map_err(|_| TaskDefect::Json)?;
    let mut input = TaskInput::new(uid);
    input.title = record.title;
    input.notes = record.notes;
    input.due = record
        .due
        .map(TimeRecord::into_time)
        .transpose()
        .map_err(|_| TaskDefect::Time)?;
    input.status = record.status.map(StatusRecord::status);
    input.completed = record
        .completed
        .map(Instant::from_unix_seconds)
        .transpose()
        .map_err(|_| TaskDefect::Time)?;
    input.parent = parent;
    input.mail_link = record
        .mail
        .map(|(account, message_id)| {
            let account = AccountId::new(account).map_err(|_| TaskDefect::MailLink)?;
            MailLink::new(account, &message_id).map_err(|_| TaskDefect::MailLink)
        })
        .transpose()?;
    input.priority = record
        .priority
        .map(|raw| TaskPriority::new(raw).ok_or(TaskDefect::Value))
        .transpose()?;
    input.percent = record
        .percent
        .map(|raw| TaskPercent::new(raw).ok_or(TaskDefect::Value))
        .transpose()?;
    input.rule = record
        .rule
        .map(RuleRecord::into_rule)
        .transpose()
        .map_err(|_| TaskDefect::Rule)?;
    if record.reminders.len() > MAX_REMINDERS_PER_EVENT {
        return Err(TaskDefect::Task(TaskError::Reminder));
    }
    input.reminders = record
        .reminders
        .into_iter()
        .map(ReminderRecord::into_reminder)
        .collect::<Result<_, _>>()
        .map_err(|_| TaskDefect::Time)?;
    input.extra = OpaqueProperties::new(extra).map_err(|_| TaskDefect::TooLarge)?;
    Task::from_stored(input).map_err(TaskDefect::Task)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use norelly_test_support::tasks_contracts::{other_tasks, sample_tasks};

    #[test]
    fn aller_retour_de_chaque_forme() {
        for task in sample_tasks().into_iter().chain(other_tasks()) {
            let data = encode(&task).unwrap();
            let extra = task.input().extra.as_str().to_owned();
            let parent = task.parent().map(str::to_owned);
            assert_eq!(decode(task.uid(), parent, &data, extra).unwrap(), task);
        }
    }

    #[test]
    fn lien_vers_le_mail_garde() {
        use norelly_domain::account::AccountId;
        use norelly_domain::calendar::mail_link::MailLink;
        let mut input = sample_tasks().remove(0).into_input();
        input.mail_link =
            Some(MailLink::new(AccountId::new(3).unwrap(), "abc@example.org").unwrap());
        let task = Task::from_stored(input).unwrap();
        let data = encode(&task).unwrap();
        let extra = task.input().extra.as_str().to_owned();
        assert_eq!(decode(task.uid(), None, &data, extra).unwrap(), task);
        // Lien invalide en base : la tâche est écartée.
        for data in [r#"{"mail":[0,"abc@x"]}"#, r#"{"mail":[3,"a b"]}"#] {
            assert_eq!(
                decode("u", None, data, String::new()),
                Err(TaskDefect::MailLink),
                "{data}"
            );
        }
    }

    #[test]
    fn json_hostile_ecarte() {
        assert_eq!(decode("u", None, "{", String::new()), Err(TaskDefect::Json));
        assert_eq!(
            decode("u", None, r#"{"title":"a\nb"}"#, String::new()),
            Err(TaskDefect::Task(TaskError::InvalidCharacter(
                norelly_domain::tasks::task::TaskField::Title
            )))
        );
        assert_eq!(
            decode("u", None, r#"{"due":{"d":99999999}}"#, String::new()),
            Err(TaskDefect::Time)
        );
        assert_eq!(
            decode("u", None, r#"{"status":"X-INCONNU"}"#, String::new()),
            Err(TaskDefect::Json)
        );
        assert_eq!(
            decode("u", None, r#"{"priority":10}"#, String::new()),
            Err(TaskDefect::Value)
        );
        assert_eq!(
            decode("u", None, r#"{"percent":101}"#, String::new()),
            Err(TaskDefect::Value)
        );
        assert_eq!(
            decode("u", None, r#"{"priority":300}"#, String::new()),
            Err(TaskDefect::Json)
        );
        assert_eq!(
            decode(
                "u",
                None,
                &" ".repeat(MAX_TASK_DATA_BYTES + 1),
                String::new()
            ),
            Err(TaskDefect::TooLarge)
        );
        // Règle refusée par le domaine (intervalle nul), ou sans échéance.
        assert_eq!(
            decode(
                "u",
                None,
                r#"{"due":{"d":20000},"rule":{"freq":"DAILY","interval":0,"end":"forever","week_start":0}}"#,
                String::new()
            ),
            Err(TaskDefect::Rule)
        );
        assert_eq!(
            decode(
                "u",
                None,
                r#"{"rule":{"freq":"DAILY","interval":1,"end":"forever","week_start":0}}"#,
                String::new()
            ),
            Err(TaskDefect::Task(TaskError::RuleWithoutDue))
        );
        assert_eq!(
            decode("", None, "{}", String::new()),
            Err(TaskDefect::Task(TaskError::NoUid))
        );
    }
}
