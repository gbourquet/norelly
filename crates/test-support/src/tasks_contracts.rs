//! Tâches (VTODO) : exemples, faux stockage en mémoire
//! ([`InMemoryTaskStore`]) et suites de contrat du stockage
//! ([`TaskStore`], [`TaskQuery`]) et de la lecture et de l'écriture des
//! tâches par le traducteur iCalendar ([`CalendarCodec`]), jouées contre
//! les faux et contre SQLite et l'adaptateur `calendar`.

use std::sync::{Mutex, PoisonError};

use norelly_domain::calendar::codec::{CalendarCodecError, MAX_ICALENDAR_TASKS};
use norelly_domain::calendar::event::{EventTime, OpaqueProperties};
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
};
use norelly_domain::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId, Weekday};
use norelly_domain::ports::{
    CalendarCodec, StoreError, TaskListSummary, TaskQuery, TaskStore, TaskStoreError,
};
use norelly_domain::tasks::agenda::{
    DueCursor, DueDays, DueScope, DueTasks, MAX_AGENDA_TASKS, due_day,
};
use norelly_domain::tasks::list::{StoredTaskList, TaskList, TaskListId, TaskListName};
use norelly_domain::tasks::page::{
    MAX_TASK_PAGE, StoredTask, TaskCursor, TaskDueKey, TaskFilter, TaskId, TaskNow, TaskOrder,
    TaskPage, TaskPageSize, TaskView,
};
use norelly_domain::tasks::priority::{PriorityLevel, TaskPercent, TaskPriority};
use norelly_domain::tasks::subtasks::TaskLink;
use norelly_domain::tasks::task::{Task, TaskInput, TaskStatus};

use crate::calendar_contracts::FakeTimeZones;

// ---------------------------------------------------------------------
// Exemples
// ---------------------------------------------------------------------

fn date(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap_or_else(|_| panic!("date"))
}

fn wall(d: Date, h: u8, mi: u8) -> DateTime {
    DateTime::new(d, Time::new(h, mi, 0).unwrap_or_else(|_| panic!("heure")))
}

fn task(input: TaskInput) -> Task {
    Task::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("tâche : {e}"))
}

/// Rappel `offset_seconds` secondes après l'échéance (avant si négatif).
fn on_due(offset_seconds: i64) -> Reminder {
    Reminder::new(ReminderTrigger::Relative {
        anchor: ReminderAnchor::End,
        offset_seconds,
    })
    .unwrap_or_else(|_| panic!("rappel"))
}

fn opaque(raw: &str) -> OpaqueProperties {
    OpaqueProperties::new(raw.to_owned()).unwrap_or_else(|_| panic!("opaque"))
}

/// Tâches de [`crate::calendar_contracts::SAMPLE_ICALENDAR`] : une tâche
/// à faire (échéance à Paris, priorité haute, rappel gardé opaque) et une
/// tâche faite (échéance en date seule).
#[must_use]
pub fn sample_tasks() -> Vec<Task> {
    let mut report = TaskInput::new("rapport@norelly.test");
    report.title = "Rendre le rapport".to_owned();
    report.notes = "Relire\nla conclusion".to_owned();
    report.due = Some(EventTime::Zoned {
        local: wall(date(2025, 6, 3), 18, 0),
        zone: TimeZoneId::new("Europe/Paris").unwrap_or_else(|_| panic!("fuseau")),
    });
    report.status = Some(TaskStatus::NeedsAction);
    report.priority = TaskPriority::new(1);
    report.extra = opaque(
        "BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT1H\r\n\
         DESCRIPTION:Rappel\r\nEND:VALARM\r\n",
    );

    let mut bill = TaskInput::new("facture@norelly.test");
    bill.title = "Payer la facture".to_owned();
    bill.due = Some(EventTime::Date(date(2025, 5, 30)));
    bill.status = Some(TaskStatus::Completed);
    bill.completed = Some(Instant::from_utc(wall(date(2025, 5, 29), 12, 0)));

    vec![task(report), task(bill)]
}

/// Tâches de formes variées : échéance flottante, en UTC, sans état ni
/// échéance, en cours (avancée de 40 %), annulée, faite sans état,
/// répétées ; priorités normale, non définie (0) et basse reçue (7) ;
/// rappels de l'échéance et à un instant fixé.
#[must_use]
pub fn other_tasks() -> Vec<Task> {
    let mut floating = TaskInput::new("flottante@norelly.test");
    floating.title = "Arroser les plantes".to_owned();
    floating.due = Some(EventTime::Floating(wall(date(2025, 6, 4), 8, 30)));
    floating.status = Some(TaskStatus::InProcess);
    floating.priority = TaskPriority::new(5);
    floating.percent = TaskPercent::new(40);
    floating.reminders = vec![on_due(-15 * 60), on_due(0)];

    let mut utc = TaskInput::new("utc@norelly.test");
    utc.title = "Envoyer le dossier".to_owned();
    utc.due = Some(EventTime::Utc(wall(date(2025, 6, 5), 9, 0)));
    utc.status = Some(TaskStatus::Cancelled);
    utc.priority = TaskPriority::new(0);
    utc.reminders = vec![
        Reminder::new(ReminderTrigger::Absolute(Instant::from_utc(wall(
            date(2025, 6, 4),
            18,
            0,
        ))))
        .unwrap_or_else(|_| panic!("rappel")),
    ];

    let mut bare = TaskInput::new("nue@norelly.test");
    bare.title = "Tâche nue, \u{1F468}\u{200D}\u{1F469} ; virgule".to_owned();
    bare.priority = TaskPriority::new(7);

    let mut dated = TaskInput::new("datee@norelly.test");
    dated.title = "Faite sans état".to_owned();
    dated.completed = Some(Instant::from_utc(wall(date(2025, 6, 1), 7, 0)));

    // Sous-tâche (RELATED-TO;RELTYPE=PARENT) d'une tâche de
    // `sample_tasks`, avec un lien d'un autre type gardé opaque.
    let mut step = TaskInput::new("etape@norelly.test");
    step.title = "Relire le premier chapitre".to_owned();
    step.status = Some(TaskStatus::NeedsAction);
    step.parent = Some("rapport@norelly.test".to_owned());
    step.extra = opaque("RELATED-TO;RELTYPE=SIBLING:autre@norelly.test\r\n");

    vec![
        task(floating),
        task(utc),
        task(bare),
        task(dated),
        task(step),
        task(weekly_bins()),
        task(monthly_rent()),
    ]
}

/// Tâche répétée chaque semaine le mardi et le vendredi, échéance à Paris,
/// jusqu'au 31 décembre 2025 (`UNTIL` en UTC).
fn weekly_bins() -> TaskInput {
    let mut input = TaskInput::new("poubelles@norelly.test");
    input.title = "Sortir les poubelles".to_owned();
    input.due = Some(EventTime::Zoned {
        local: wall(date(2025, 6, 3), 19, 0),
        zone: TimeZoneId::new("Europe/Paris").unwrap_or_else(|_| panic!("fuseau")),
    });
    input.status = Some(TaskStatus::NeedsAction);
    let mut rule = RecurrenceRuleInput::new(Frequency::Weekly);
    rule.by_day = vec![
        WeekdayNum::every(Weekday::Tuesday),
        WeekdayNum::every(Weekday::Friday),
    ];
    rule.end = RecurrenceEnd::Until(EventTime::Utc(wall(date(2025, 12, 31), 22, 59)));
    input.rule = Some(RecurrenceRule::new(rule).unwrap_or_else(|e| panic!("règle : {e}")));
    input
}

/// Tâche répétée chaque mois, échéance en date seule, douze fois.
fn monthly_rent() -> TaskInput {
    let mut input = TaskInput::new("loyer@norelly.test");
    input.title = "Payer le loyer".to_owned();
    input.due = Some(EventTime::Date(date(2025, 6, 5)));
    let mut rule = RecurrenceRuleInput::new(Frequency::Monthly);
    rule.end = RecurrenceEnd::Count(12);
    input.rule = Some(RecurrenceRule::new(rule).unwrap_or_else(|e| panic!("règle : {e}")));
    input
}

/// Instant d'écriture des ressources du contrat.
#[must_use]
pub fn task_stamp() -> Instant {
    Instant::saturating_from_unix_seconds(1_796_117_400)
}

/// La tâche sans horodatage ni date de modification (`DTSTAMP`,
/// `LAST-MODIFIED`, gardés parmi ses propriétés inconnues) : ils changent à
/// chaque écriture.
#[must_use]
pub fn task_without_stamp(written: &Task) -> Task {
    let mut input = written.input().clone();
    let kept: String = input
        .extra
        .as_str()
        .split_inclusive("\r\n")
        .filter(|line| {
            let upper = line.to_ascii_uppercase();
            !upper.starts_with("DTSTAMP:") && !upper.starts_with("LAST-MODIFIED:")
        })
        .collect();
    input.extra = opaque(&kept);
    task(input)
}

/// Contrat des tâches du traducteur iCalendar : une tâche écrite seule
/// (ressource) ou avec sa liste (export) se relit en la même tâche, à
/// l'horodatage près, sans objet d'agenda ; trop de tâches refusées.
pub fn task_codec_contract(codec: &impl CalendarCodec) {
    let tasks: Vec<Task> = sample_tasks().into_iter().chain(other_tasks()).collect();
    for task in &tasks {
        let written = codec
            .encode_task(task, task_stamp())
            .unwrap_or_else(|e| panic!("écriture refusée : {e}"));
        let decoded = codec
            .decode(&written)
            .unwrap_or_else(|e| panic!("relecture refusée : {e}"));
        assert_eq!(decoded.objects, vec![], "objet d'agenda inattendu");
        assert_eq!(decoded.tasks.skipped, 0, "{}", task.uid());
        assert_eq!(
            decoded
                .tasks
                .tasks
                .iter()
                .map(task_without_stamp)
                .collect::<Vec<_>>(),
            vec![task_without_stamp(task)],
            "tâche relue différente"
        );
    }

    let name = TaskListName::new("Courses, maison").unwrap_or_else(|_| panic!("nom"));
    let written = codec
        .encode_task_list(&name, &tasks, task_stamp())
        .unwrap_or_else(|e| panic!("export refusé : {e}"));
    let decoded = codec
        .decode(&written)
        .unwrap_or_else(|e| panic!("relecture de l'export refusée : {e}"));
    assert_eq!(decoded.method, None);
    assert_eq!(decoded.objects, vec![]);
    assert_eq!(
        decoded
            .tasks
            .tasks
            .iter()
            .map(task_without_stamp)
            .collect::<Vec<_>>(),
        tasks.iter().map(task_without_stamp).collect::<Vec<_>>(),
        "export relu différent"
    );

    let too_many: Vec<Task> = (0..=MAX_ICALENDAR_TASKS)
        .map(|i| task(TaskInput::new(format!("{i}@norelly.test"))))
        .collect();
    assert_eq!(
        codec.encode_task_list(&name, &too_many, task_stamp()),
        Err(CalendarCodecError::TooManyEvents)
    );
}

// ---------------------------------------------------------------------
// Faux stockage en mémoire
// ---------------------------------------------------------------------

#[derive(Debug, Default)]
pub(crate) struct FakeTaskState {
    last_list: i64,
    last_task: i64,
    /// Dans l'ordre de création.
    lists: Vec<StoredTaskList>,
    /// Dans l'ordre d'ajout.
    pub(crate) tasks: Vec<StoredTask>,
    /// Suivi des listes reliées à un agenda en ligne
    /// ([`crate::task_sync_contracts`]).
    pub(crate) sync: crate::task_sync_contracts::FakeTaskSync,
    /// Appels d'écriture de [`TaskStore`] reçus, chacun d'un seul tenant.
    writes: usize,
}

/// Faux stockage des tâches, en mémoire : `TaskStore` et `TaskQuery`.
#[derive(Debug, Default)]
pub struct InMemoryTaskStore {
    state: Mutex<FakeTaskState>,
}

impl InMemoryTaskStore {
    pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, FakeTaskState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// État d'un appel d'écriture de [`TaskStore`], compté.
    fn write(&self) -> std::sync::MutexGuard<'_, FakeTaskState> {
        let mut state = self.state();
        state.writes += 1;
        state
    }

    /// Appels d'écriture reçus (refusés compris) : une action de
    /// l'utilisateur écrite d'un seul tenant n'en compte qu'un.
    #[must_use]
    pub fn writes(&self) -> usize {
        self.state().writes
    }
}

impl FakeTaskState {
    fn has_list(&self, id: TaskListId) -> bool {
        self.lists.iter().any(|stored| stored.id == id)
    }

    /// Refus d'écrire dans la liste `list` si elle est en lecture seule.
    fn check_writable(&self, list: TaskListId) -> Result<(), TaskStoreError> {
        if self.sync.refuses_writes(list) {
            return Err(TaskStoreError::ReadOnlyList);
        }
        Ok(())
    }

    /// Refus d'écrire l'une des tâches `ids` si sa liste est en lecture
    /// seule.
    fn check_writable_tasks(&self, ids: &[TaskId]) -> Result<(), TaskStoreError> {
        self.tasks
            .iter()
            .filter(|stored| ids.contains(&stored.id))
            .try_for_each(|stored| self.check_writable(stored.list))
    }

    fn uid_taken(&self, list: TaskListId, uid: &str, except: Option<TaskId>) -> bool {
        self.tasks.iter().any(|stored| {
            stored.list == list && stored.task.uid() == uid && Some(stored.id) != except
        })
    }
}

fn new_id(raw: i64) -> Result<TaskId, StoreError> {
    TaskId::new(raw).ok_or_else(|| StoreError(format!("identifiant de tâche {raw}")))
}

impl TaskStore for InMemoryTaskStore {
    async fn create_task_list(
        &self,
        list: &TaskList,
        default: bool,
    ) -> Result<StoredTaskList, TaskStoreError> {
        let mut state = self.write();
        if default && state.lists.iter().any(|stored| stored.default) {
            return Err(TaskStoreError::DuplicateDefault);
        }
        state.last_list += 1;
        let id = TaskListId::new(state.last_list)
            .ok_or_else(|| StoreError("identifiant de liste".to_owned()))?;
        let stored = StoredTaskList {
            id,
            list: list.clone(),
            default,
        };
        state.lists.push(stored.clone());
        Ok(stored)
    }

    async fn rename_task_list(
        &self,
        id: TaskListId,
        name: &TaskListName,
    ) -> Result<(), TaskStoreError> {
        let mut state = self.write();
        let stored = state
            .lists
            .iter_mut()
            .find(|stored| stored.id == id)
            .ok_or(TaskStoreError::UnknownList)?;
        stored.list.name = name.clone();
        Ok(())
    }

    async fn delete_task_list(&self, id: TaskListId) -> Result<usize, TaskStoreError> {
        let mut state = self.write();
        let stored = state
            .lists
            .iter()
            .find(|stored| stored.id == id)
            .ok_or(TaskStoreError::UnknownList)?;
        if !stored.can_be_deleted() {
            return Err(TaskStoreError::DefaultList);
        }
        state.lists.retain(|stored| stored.id != id);
        let removed: Vec<TaskId> = state
            .tasks
            .iter()
            .filter(|stored| stored.list == id)
            .map(|stored| stored.id)
            .collect();
        state.tasks.retain(|stored| stored.list != id);
        for task in &removed {
            state.sync.deleted(*task);
        }
        state.sync.list_deleted(id);
        Ok(removed.len())
    }

    async fn create_task(
        &self,
        list: TaskListId,
        task: &Task,
    ) -> Result<StoredTask, TaskStoreError> {
        let mut state = self.write();
        if !state.has_list(list) {
            return Err(TaskStoreError::UnknownList);
        }
        state.check_writable(list)?;
        if state.uid_taken(list, task.uid(), None) {
            return Err(TaskStoreError::DuplicateUid);
        }
        state.last_task += 1;
        let stored = StoredTask {
            id: new_id(state.last_task)?,
            list,
            task: task.clone(),
        };
        state.tasks.push(stored.clone());
        state.sync.written(stored.id);
        Ok(stored)
    }

    async fn replace_task(&self, id: TaskId, task: &Task) -> Result<(), TaskStoreError> {
        let mut state = self.write();
        let list = state
            .tasks
            .iter()
            .find(|stored| stored.id == id)
            .map(|stored| stored.list)
            .ok_or(TaskStoreError::UnknownTask)?;
        state.check_writable(list)?;
        if state.uid_taken(list, task.uid(), Some(id)) {
            return Err(TaskStoreError::DuplicateUid);
        }
        if let Some(stored) = state.tasks.iter_mut().find(|stored| stored.id == id) {
            stored.task = task.clone();
        }
        state.sync.written(id);
        Ok(())
    }

    async fn delete_tasks(&self, ids: &[TaskId]) -> Result<usize, TaskStoreError> {
        let mut state = self.write();
        state.check_writable_tasks(ids)?;
        let before = state.tasks.len();
        state.tasks.retain(|stored| !ids.contains(&stored.id));
        for id in ids {
            state.sync.deleted(*id);
        }
        Ok(before - state.tasks.len())
    }

    async fn delete_task(&self, id: TaskId) -> Result<bool, TaskStoreError> {
        let mut state = self.write();
        state.check_writable_tasks(&[id])?;
        let before = state.tasks.len();
        state.tasks.retain(|stored| stored.id != id);
        let removed = state.tasks.len() < before;
        if removed {
            state.sync.deleted(id);
        }
        Ok(removed)
    }

    async fn import_tasks(
        &self,
        list: TaskListId,
        create: &[Task],
        replace: &[Task],
    ) -> Result<(), TaskStoreError> {
        let mut state = self.write();
        if !state.has_list(list) {
            return Err(TaskStoreError::UnknownList);
        }
        state.check_writable(list)?;
        // Tout est vérifié avant la moindre écriture : un refus n'écrit rien.
        if replace
            .iter()
            .any(|task| !state.uid_taken(list, task.uid(), None))
        {
            return Err(TaskStoreError::UnknownTask);
        }
        let mut uids = std::collections::HashSet::new();
        if create
            .iter()
            .any(|task| state.uid_taken(list, task.uid(), None) || !uids.insert(task.uid()))
        {
            return Err(TaskStoreError::DuplicateUid);
        }
        for task in replace {
            if let Some(stored) = state
                .tasks
                .iter_mut()
                .find(|stored| stored.list == list && stored.task.uid() == task.uid())
            {
                stored.task = task.clone();
            }
        }
        for task in create {
            state.last_task += 1;
            let stored = StoredTask {
                id: new_id(state.last_task)?,
                list,
                task: task.clone(),
            };
            state.tasks.push(stored);
        }
        Ok(())
    }

    async fn advance_task(
        &self,
        id: TaskId,
        next: &Task,
        done: &Task,
        subtasks: &[StoredTask],
    ) -> Result<StoredTask, TaskStoreError> {
        let mut state = self.write();
        let list = state
            .tasks
            .iter()
            .find(|stored| stored.id == id)
            .map(|stored| stored.list)
            .ok_or(TaskStoreError::UnknownTask)?;
        state.check_writable(list)?;
        // Tout est vérifié avant la moindre écriture : un refus n'écrit rien.
        if subtasks.iter().any(|sub| {
            !state
                .tasks
                .iter()
                .any(|stored| stored.id == sub.id && stored.list == list)
        }) {
            return Err(TaskStoreError::UnknownTask);
        }
        if next.uid() == done.uid()
            || state.uid_taken(list, next.uid(), Some(id))
            || state.uid_taken(list, done.uid(), Some(id))
            || subtasks
                .iter()
                .any(|sub| state.uid_taken(list, sub.task.uid(), Some(sub.id)))
        {
            return Err(TaskStoreError::DuplicateUid);
        }
        for (target, task) in
            std::iter::once((id, next)).chain(subtasks.iter().map(|sub| (sub.id, &sub.task)))
        {
            if let Some(stored) = state.tasks.iter_mut().find(|stored| stored.id == target) {
                stored.task = task.clone();
            }
            state.sync.written(target);
        }
        state.last_task += 1;
        let added = StoredTask {
            id: new_id(state.last_task)?,
            list,
            task: done.clone(),
        };
        state.tasks.push(added.clone());
        state.sync.written(added.id);
        Ok(added)
    }

    async fn complete_tasks(
        &self,
        id: TaskId,
        done: &Task,
        subtasks: &[StoredTask],
    ) -> Result<(), TaskStoreError> {
        let mut state = self.write();
        let list = state
            .tasks
            .iter()
            .find(|stored| stored.id == id)
            .map(|stored| stored.list)
            .ok_or(TaskStoreError::UnknownTask)?;
        state.check_writable(list)?;
        // Tout est vérifié avant la moindre écriture : un refus n'écrit rien.
        if subtasks.iter().any(|sub| {
            !state
                .tasks
                .iter()
                .any(|stored| stored.id == sub.id && stored.list == list)
        }) {
            return Err(TaskStoreError::UnknownTask);
        }
        let replaced: Vec<(TaskId, &Task)> = std::iter::once((id, done))
            .chain(subtasks.iter().map(|sub| (sub.id, &sub.task)))
            .collect();
        if replaced
            .iter()
            .any(|(target, task)| state.uid_taken(list, task.uid(), Some(*target)))
        {
            return Err(TaskStoreError::DuplicateUid);
        }
        for (target, task) in replaced {
            if let Some(stored) = state.tasks.iter_mut().find(|stored| stored.id == target) {
                stored.task = task.clone();
            }
            state.sync.written(target);
        }
        Ok(())
    }
}

impl TaskQuery for InMemoryTaskStore {
    async fn task_links(&self, list: TaskListId) -> Result<Vec<TaskLink>, StoreError> {
        Ok(self
            .state()
            .tasks
            .iter()
            .filter(|stored| stored.list == list)
            .map(|stored| TaskLink::of(stored, &FakeTimeZones))
            .collect())
    }

    async fn tasks_by_id(&self, ids: &[TaskId]) -> Result<Vec<StoredTask>, StoreError> {
        Ok(self
            .state()
            .tasks
            .iter()
            .filter(|stored| ids.contains(&stored.id))
            .cloned()
            .collect())
    }

    async fn task_lists(&self) -> Result<Vec<TaskListSummary>, StoreError> {
        let state = self.state();
        let mut lists: Vec<TaskListSummary> = state
            .lists
            .iter()
            .map(|stored| {
                let (done, open): (Vec<&StoredTask>, Vec<&StoredTask>) = state
                    .tasks
                    .iter()
                    .filter(|task| task.list == stored.id)
                    .partition(|task| task.task.is_done());
                TaskListSummary {
                    stored: stored.clone(),
                    open: open.len(),
                    done: done.len(),
                    read_only: state.sync.read_only(stored.id),
                }
            })
            .collect();
        lists.sort_by_key(|summary| (!summary.stored.default, summary.stored.id));
        Ok(lists)
    }

    async fn tasks(
        &self,
        list: TaskListId,
        view: &TaskView,
        after: Option<TaskCursor>,
        size: TaskPageSize,
    ) -> Result<TaskPage, StoreError> {
        let state = self.state();
        Ok(view.page_of(with_due_keys(&state.tasks, list), after, size))
    }

    async fn task(&self, id: TaskId) -> Result<Option<StoredTask>, StoreError> {
        Ok(self
            .state()
            .tasks
            .iter()
            .find(|stored| stored.id == id)
            .cloned())
    }

    async fn tasks_with_uids(&self, uids: &[String]) -> Result<Vec<StoredTask>, StoreError> {
        Ok(self
            .state()
            .tasks
            .iter()
            .filter(|stored| uids.iter().any(|uid| uid == stored.task.uid()))
            .cloned()
            .collect())
    }

    async fn tasks_due(
        &self,
        days: DueDays,
        scope: DueScope,
        after: Option<DueCursor>,
    ) -> Result<DueTasks, StoreError> {
        let mut tasks: Vec<(Date, StoredTask)> = self
            .state()
            .tasks
            .iter()
            .filter_map(|stored| {
                let day = due_day(stored.task.input().due.as_ref()?);
                days.contains(day).then(|| (day, stored.clone()))
            })
            .filter(|(day, stored)| {
                after.is_none_or(|cursor| (*day, stored.id) > (cursor.day(), cursor.last()))
            })
            .filter(|(_, stored)| scope.keeps(&stored.task))
            .collect();
        tasks.sort_by_key(|(day, stored)| (*day, stored.id));
        let next = (tasks.len() > MAX_AGENDA_TASKS)
            .then(|| tasks.get(MAX_AGENDA_TASKS - 1))
            .flatten()
            .map(|(day, stored)| DueCursor::after(*day, stored.id));
        tasks.truncate(MAX_AGENDA_TASKS);
        Ok(DueTasks {
            tasks: tasks.into_iter().map(|(_, stored)| stored).collect(),
            next,
        })
    }
}

/// Tâches de la liste `list` parmi `tasks`, avec la clé de leur échéance
/// ([`FakeTimeZones`]).
fn with_due_keys(tasks: &[StoredTask], list: TaskListId) -> Vec<(StoredTask, TaskDueKey)> {
    tasks
        .iter()
        .filter(|stored| stored.list == list)
        .map(|stored| (stored.clone(), TaskDueKey::of(&stored.task, &FakeTimeZones)))
        .collect()
}

// ---------------------------------------------------------------------
// Contrat du stockage
// ---------------------------------------------------------------------

/// Instant courant du contrat : le 4 juin 2025 à 10 h UTC (midi à Paris).
#[must_use]
pub fn contract_now() -> TaskNow {
    let paris = TimeZoneId::new("Europe/Paris").unwrap_or_else(|_| panic!("fuseau"));
    TaskNow::new(
        Instant::from_utc(wall(date(2025, 6, 4), 10, 0)),
        &paris,
        &FakeTimeZones,
    )
    .unwrap_or_else(|e| panic!("instant courant : {e}"))
}

/// Ce que lit une page : `filter` dans l'ordre `order`, à
/// [`contract_now`].
#[must_use]
pub fn view(filter: TaskFilter, order: TaskOrder) -> TaskView {
    TaskView {
        filter,
        order,
        now: contract_now(),
    }
}

const FILTERS: [TaskFilter; 5] = [
    TaskFilter::Open,
    TaskFilter::Today,
    TaskFilter::Overdue,
    TaskFilter::Done,
    TaskFilter::All,
];
const ORDERS: [TaskOrder; 3] = [TaskOrder::Added, TaskOrder::Due, TaskOrder::Priority];

fn list_name(raw: &str) -> TaskListName {
    TaskListName::new(raw).unwrap_or_else(|_| panic!("nom de liste"))
}

fn named(raw: &str) -> TaskList {
    TaskList {
        name: list_name(raw),
    }
}

fn titled(uid: &str, title: &str) -> Task {
    let mut input = TaskInput::new(uid);
    input.title = title.to_owned();
    input.status = Some(TaskStatus::NeedsAction);
    task(input)
}

fn unknown_list() -> TaskListId {
    TaskListId::new(9_999).unwrap_or_else(|| panic!("identifiant"))
}

fn unknown_task() -> TaskId {
    TaskId::new(9_999).unwrap_or_else(|| panic!("identifiant"))
}

/// Toutes les tâches de `list` que lit `view`, page après page de
/// `size` ; vérifie que chaque page reprend après la précédente.
async fn all_pages<S: TaskQuery>(
    store: &S,
    list: TaskListId,
    view: TaskView,
    size: usize,
) -> Result<Vec<StoredTask>, StoreError> {
    let size = TaskPageSize::new(size);
    let mut found = Vec::new();
    let mut after = None;
    for _ in 0..1000 {
        let page = store.tasks(list, &view, after, size).await?;
        assert!(page.tasks.len() <= size.get(), "page trop longue");
        found.extend(page.tasks);
        match page.next {
            Some(next) => after = Some(next),
            None => return Ok(found),
        }
    }
    panic!("pagination sans fin");
}

fn summary(lists: &[TaskListSummary], id: TaskListId) -> (usize, usize) {
    lists
        .iter()
        .find(|summary| summary.stored.id == id)
        .map_or((usize::MAX, usize::MAX), |summary| {
            (summary.open, summary.done)
        })
}

/// Contrat d'une tâche répétée cochée ([`TaskStore::advance_task`]) : la
/// tâche avancée remplace la tâche répétée, à sa place ; la tâche faite
/// est ajoutée en fin de liste ; un refus est sans effet. `created` : les
/// tâches de la liste, dont une répétée.
async fn advance_contract<S>(store: &S, created: &[StoredTask]) -> Result<(), TaskStoreError>
where
    S: TaskStore + TaskQuery,
{
    let Some(repeating) = created
        .iter()
        .find(|stored| stored.task.input().rule.is_some())
    else {
        panic!("tâche répétée parmi les exemples");
    };
    let Some(other) = created.iter().find(|stored| stored.id != repeating.id) else {
        panic!("deux tâches");
    };
    let mut next = repeating.task.input().clone();
    next.title = "Avancée".to_owned();
    // Sous-tâches : la parente de l'une et de l'autre est gardée.
    next.parent = Some("projet@norelly.test".to_owned());
    // Échéance suivante : le vendredi 1er août 2025, de même forme.
    let august = date(2025, 8, 1);
    next.due = next.due.map(|due| match due {
        EventTime::Date(_) => EventTime::Date(august),
        EventTime::Floating(_) => EventTime::Floating(wall(august, 19, 0)),
        EventTime::Utc(_) => EventTime::Utc(wall(august, 19, 0)),
        EventTime::Zoned { zone, .. } => EventTime::Zoned {
            local: wall(august, 19, 0),
            zone,
        },
    });
    // Priorité changée : filtres et ordres la suivent, avec l'échéance.
    next.priority = TaskPriority::new(1);
    let next = task(next);
    let mut done = repeating.task.input().clone();
    done.uid = "fait@norelly.test".to_owned();
    done.rule = None;
    done.parent = Some("projet@norelly.test".to_owned());
    let done = task(done).completed_at(task_stamp());

    // Une autre tâche de la liste remise à faire avec elle (une sous-tâche
    // pour le domaine ; le stockage ne fait que la remplacer), telle
    // qu'enregistrée maintenant.
    let Some(other) = store.task(other.id).await? else {
        panic!("tâche enregistrée");
    };
    let reset = StoredTask {
        task: other.task.reopened(),
        ..other.clone()
    };
    let subtasks = [reset.clone()];

    // Refus sans effet : tâche inconnue, UID déjà pris dans la liste.
    assert_eq!(
        store
            .advance_task(unknown_task(), &next, &done, &subtasks)
            .await,
        Err(TaskStoreError::UnknownTask)
    );
    let missing = StoredTask {
        id: unknown_task(),
        ..reset.clone()
    };
    assert_eq!(
        store
            .advance_task(repeating.id, &next, &done, &[reset.clone(), missing])
            .await,
        Err(TaskStoreError::UnknownTask),
        "sous-tâche inconnue"
    );
    let mut taken = done.input().clone();
    taken.uid = other.task.uid().to_owned();
    assert_eq!(
        store
            .advance_task(repeating.id, &next, &task(taken), &subtasks)
            .await,
        Err(TaskStoreError::DuplicateUid)
    );
    assert_eq!(
        store
            .advance_task(repeating.id, &next, &next, &subtasks)
            .await,
        Err(TaskStoreError::DuplicateUid),
        "même UID pour les deux"
    );
    let stolen = StoredTask {
        task: task(next.input().clone()),
        ..reset.clone()
    };
    assert_eq!(
        store
            .advance_task(repeating.id, &next, &done, &[stolen])
            .await,
        Err(TaskStoreError::DuplicateUid),
        "sous-tâche à l'UID d'une autre tâche"
    );
    assert_eq!(
        store.task(repeating.id).await?,
        Some(repeating.clone()),
        "refus sans effet"
    );
    assert_eq!(
        store.task(other.id).await?,
        Some(other.clone()),
        "refus sans effet sur les sous-tâches"
    );

    let added = store
        .advance_task(repeating.id, &next, &done, &subtasks)
        .await?;
    assert_eq!(added.list, repeating.list);
    assert_eq!(added.task, done);
    assert_eq!(
        store.task(other.id).await?,
        Some(reset),
        "sous-tâche remise à faire, à sa place"
    );
    assert!(
        created.iter().all(|stored| stored.id < added.id),
        "tâche faite en fin de liste"
    );
    assert_eq!(store.task(added.id).await?, Some(added.clone()));
    assert_eq!(
        store.task(repeating.id).await?.map(|stored| stored.task),
        Some(next),
        "tâche répétée avancée à sa place"
    );
    // Dans l'agenda : la tâche avancée au jour de sa nouvelle échéance, la
    // tâche faite à celui de l'ancienne.
    let on = |day: Date| DueDays::new(day, day).unwrap_or_else(|| panic!("jours"));
    let ids = |found: Vec<StoredTask>| found.iter().map(|s| s.id).collect::<Vec<_>>();
    assert_eq!(
        ids(store
            .tasks_due(on(august), DueScope::All, None)
            .await?
            .tasks),
        vec![repeating.id]
    );
    let Some(old) = repeating.task.input().due.as_ref() else {
        panic!("tâche répétée à échéance");
    };
    assert!(
        ids(store
            .tasks_due(on(due_day(old)), DueScope::All, None)
            .await?
            .tasks)
        .contains(&added.id),
        "tâche faite au jour de l'ancienne échéance"
    );
    let list = repeating.list;
    let all = all_pages(store, list, view(TaskFilter::All, TaskOrder::Added), 50).await?;
    let keyed = with_due_keys(&all, list);
    for filter in FILTERS {
        for order in ORDERS {
            let view = view(filter, order);
            assert_eq!(
                all_pages(store, list, view, 50).await?,
                view.page_of(keyed.clone(), None, TaskPageSize::new(MAX_TASK_PAGE))
                    .tasks,
                "{filter:?}, {order:?} après l'avance"
            );
        }
    }
    Ok(())
}

/// Contrat du stockage des tâches (base sans liste au départ).
#[allow(clippy::too_many_lines)]
pub async fn task_store_contract<S>(store: &S) -> Result<(), TaskStoreError>
where
    S: TaskStore + TaskQuery,
{
    assert_eq!(store.task_lists().await?, vec![], "listes au départ");

    // Listes : une seule par défaut, la liste par défaut en tête.
    let shopping = store.create_task_list(&named("Courses"), false).await?;
    assert!(!shopping.default);
    assert_eq!(shopping.list, named("Courses"));
    let mine = store.create_task_list(&named("Mes tâches"), true).await?;
    assert!(mine.default);
    assert_eq!(
        store.create_task_list(&named("Autre"), true).await,
        Err(TaskStoreError::DuplicateDefault)
    );
    let work = store.create_task_list(&named("Travail"), false).await?;
    let lists = store.task_lists().await?;
    assert_eq!(
        lists
            .iter()
            .map(|summary| summary.stored.clone())
            .collect::<Vec<_>>(),
        vec![mine.clone(), shopping.clone(), work.clone()],
        "ordre des listes"
    );
    assert!(lists.iter().all(|s| s.open == 0 && s.done == 0));

    store
        .rename_task_list(shopping.id, &list_name("Courses de la semaine"))
        .await?;
    assert_eq!(
        store
            .rename_task_list(unknown_list(), &list_name("X"))
            .await,
        Err(TaskStoreError::UnknownList)
    );
    let renamed = store.task_lists().await?;
    assert_eq!(
        renamed.get(1).map(|s| s.stored.list.name.as_str()),
        Some("Courses de la semaine")
    );

    // Tâches : relues telles quelles, propriétés inconnues comprises.
    let mut created = Vec::new();
    for task in sample_tasks().into_iter().chain(other_tasks()) {
        let stored = store.create_task(shopping.id, &task).await?;
        assert_eq!(stored.list, shopping.id);
        assert_eq!(stored.task, task, "tâche enregistrée différente");
        assert_eq!(store.task(stored.id).await?, Some(stored.clone()));
        if let Some(previous) = created.last() {
            let previous: &StoredTask = previous;
            assert!(stored.id > previous.id, "identifiants croissants");
        }
        created.push(stored);
    }
    assert_eq!(
        store
            .create_task(shopping.id, &titled("rapport@norelly.test", "Doublon"))
            .await,
        Err(TaskStoreError::DuplicateUid)
    );
    assert_eq!(
        store
            .create_task(unknown_list(), &titled("x@norelly.test", "X"))
            .await,
        Err(TaskStoreError::UnknownList)
    );
    // Même UID dans une autre liste : accepté.
    let elsewhere = store
        .create_task(work.id, &titled("rapport@norelly.test", "Autre liste"))
        .await?;

    // Tâches par jour d'échéance tel qu'écrit, toutes listes, faites ou
    // non, par jour d'échéance puis ordre d'ajout.
    let due_ids = |found: Vec<StoredTask>| -> Vec<String> {
        found
            .iter()
            .map(|stored| stored.task.uid().to_owned())
            .collect()
    };
    let days =
        |first: Date, last: Date| DueDays::new(first, last).unwrap_or_else(|| panic!("jours"));
    assert_eq!(
        due_ids(
            store
                .tasks_due(
                    days(date(2025, 6, 3), date(2025, 6, 4)),
                    DueScope::All,
                    None
                )
                .await?
                .tasks
        ),
        vec![
            "rapport@norelly.test",
            "poubelles@norelly.test",
            "flottante@norelly.test"
        ]
    );
    assert_eq!(
        due_ids(
            store
                .tasks_due(
                    days(date(2025, 5, 30), date(2025, 6, 5)),
                    DueScope::All,
                    None
                )
                .await?
                .tasks
        ),
        vec![
            "facture@norelly.test",
            "rapport@norelly.test",
            "poubelles@norelly.test",
            "flottante@norelly.test",
            "utc@norelly.test",
            "loyer@norelly.test"
        ]
    );
    assert_eq!(
        store
            .tasks_due(
                days(date(2025, 6, 6), date(2026, 1, 1)),
                DueScope::All,
                None
            )
            .await?
            .tasks,
        vec![]
    );

    // Pages : à faire et faites, à part, par ordre d'ajout.
    let open: Vec<StoredTask> = created
        .iter()
        .filter(|stored| !stored.task.is_done())
        .cloned()
        .collect();
    let done: Vec<StoredTask> = created
        .iter()
        .filter(|stored| stored.task.is_done())
        .cloned()
        .collect();
    assert!(!open.is_empty() && !done.is_empty(), "exemples variés");
    for size in [1, 2, 50] {
        assert_eq!(
            all_pages(
                store,
                shopping.id,
                view(TaskFilter::Open, TaskOrder::Added),
                size
            )
            .await?,
            open,
            "tâches à faire, pages de {size}"
        );
        assert_eq!(
            all_pages(
                store,
                shopping.id,
                view(TaskFilter::Done, TaskOrder::Added),
                size
            )
            .await?,
            done,
            "tâches faites, pages de {size}"
        );
    }
    let first = store
        .tasks(
            shopping.id,
            &view(TaskFilter::Open, TaskOrder::Added),
            None,
            TaskPageSize::new(1),
        )
        .await?;
    assert_eq!(first.tasks, open.get(..1).unwrap_or_default().to_vec());
    assert!(first.next.is_some());
    assert_eq!(
        store
            .tasks(
                unknown_list(),
                &view(TaskFilter::Open, TaskOrder::Added),
                None,
                TaskPageSize::new(10)
            )
            .await?,
        TaskPage::default()
    );
    assert_eq!(
        summary(&store.task_lists().await?, shopping.id),
        (open.len(), done.len())
    );
    filters_and_orders_contract(store, shopping.id, &created).await?;

    // Cocher : la tâche passe des tâches à faire aux faites, à sa place.
    let Some(target) = open.first() else {
        panic!("tâche à faire");
    };
    let checked = target.task.completed_at(task_stamp());
    store.replace_task(target.id, &checked).await?;
    assert_eq!(
        store.task(target.id).await?.map(|stored| stored.task),
        Some(checked.clone())
    );
    let now_done = all_pages(
        store,
        shopping.id,
        view(TaskFilter::Done, TaskOrder::Added),
        50,
    )
    .await?;
    assert!(now_done.iter().any(|stored| stored.id == target.id));
    assert!(
        now_done.windows(2).all(|pair| pair[0].id < pair[1].id),
        "ordre d'ajout gardé"
    );
    assert_eq!(
        summary(&store.task_lists().await?, shopping.id),
        (open.len() - 1, done.len() + 1)
    );
    // Une tâche faite reste dans l'agenda ; une échéance déplacée suit.
    assert!(
        store
            .tasks_due(
                days(date(2025, 6, 3), date(2025, 6, 3)),
                DueScope::All,
                None
            )
            .await?
            .tasks
            .iter()
            .any(|stored| stored.id == target.id)
    );
    let mut moved = checked.input().clone();
    moved.due = Some(EventTime::Date(date(2025, 7, 1)));
    store.replace_task(target.id, &task(moved)).await?;
    assert_eq!(
        store
            .tasks_due(
                days(date(2025, 7, 1), date(2025, 7, 1)),
                DueScope::All,
                None
            )
            .await?
            .tasks
            .into_iter()
            .map(|stored| stored.id)
            .collect::<Vec<_>>(),
        vec![target.id]
    );
    assert!(
        !store
            .tasks_due(
                days(date(2025, 6, 3), date(2025, 6, 3)),
                DueScope::All,
                None
            )
            .await?
            .tasks
            .iter()
            .any(|stored| stored.id == target.id),
        "plus au jour de son ancienne échéance"
    );
    store.replace_task(target.id, &checked).await?;

    // Décocher : elle revient parmi les tâches à faire.
    store.replace_task(target.id, &checked.reopened()).await?;
    assert_eq!(
        all_pages(
            store,
            shopping.id,
            view(TaskFilter::Open, TaskOrder::Added),
            50
        )
        .await?
        .first()
        .map(|s| s.id),
        Some(target.id)
    );

    assert_eq!(
        store.replace_task(unknown_task(), &checked).await,
        Err(TaskStoreError::UnknownTask)
    );
    let Some(other) = created.get(1) else {
        panic!("deux tâches");
    };
    assert_eq!(
        store.replace_task(target.id, &other.task).await,
        Err(TaskStoreError::DuplicateUid),
        "UID d'une autre tâche de la liste"
    );

    // Tâche répétée cochée : une tâche faite de plus dans la liste.
    advance_contract(store, &created).await?;

    // Suppression d'une tâche.
    assert!(store.delete_task(other.id).await?);
    assert!(!store.delete_task(other.id).await?);
    assert_eq!(store.task(other.id).await?, None);

    // Suppression d'une liste : ses tâches avec elle ; la liste par
    // défaut reste.
    assert_eq!(
        store.delete_task_list(mine.id).await,
        Err(TaskStoreError::DefaultList)
    );
    assert_eq!(
        store.delete_task_list(unknown_list()).await,
        Err(TaskStoreError::UnknownList)
    );
    assert_eq!(
        store.delete_task_list(shopping.id).await?,
        created.len(),
        "tâches créées et tâche faite ajoutée, moins la supprimée"
    );
    assert_eq!(store.task(target.id).await?, None);
    assert_eq!(
        store
            .tasks_due(
                days(date(2025, 5, 30), date(2025, 6, 5)),
                DueScope::All,
                None
            )
            .await?
            .tasks,
        vec![],
        "tâches supprimées avec leur liste"
    );
    assert_eq!(
        store
            .tasks(
                shopping.id,
                &view(TaskFilter::Open, TaskOrder::Added),
                None,
                TaskPageSize::new(10)
            )
            .await?,
        TaskPage::default()
    );
    assert_eq!(
        store.task(elsewhere.id).await?,
        Some(elsewhere.clone()),
        "tâche d'une autre liste gardée"
    );
    assert_eq!(
        store
            .task_lists()
            .await?
            .into_iter()
            .map(|summary| summary.stored.id)
            .collect::<Vec<_>>(),
        vec![mine.id, work.id]
    );
    Ok(())
}

/// Contrat de l'import des tâches (base sans liste au départ) : tâches
/// lues par `UID` dans toutes les listes ; import d'un seul tenant, rien
/// d'écrit sur un refus.
pub async fn task_import_contract<S>(store: &S) -> Result<(), TaskStoreError>
where
    S: TaskStore + TaskQuery,
{
    let mine = store.create_task_list(&named("Mes tâches"), true).await?;
    let other = store.create_task_list(&named("Travail"), false).await?;
    let first = store.create_task(mine.id, &titled("a@t", "A")).await?;
    let elsewhere = store
        .create_task(other.id, &titled("a@t", "A ailleurs"))
        .await?;
    let second = store.create_task(mine.id, &titled("b@t", "B")).await?;

    // Lecture par UID, dans toutes les listes, par ordre d'ajout.
    let uids = |raw: &[&str]| raw.iter().map(|uid| (*uid).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        store.tasks_with_uids(&uids(&["a@t", "inconnu@t"])).await?,
        vec![first.clone(), elsewhere.clone()]
    );
    assert_eq!(store.tasks_with_uids(&[]).await?, vec![]);

    // Import : remplacement à sa place, ajouts après les autres.
    store
        .import_tasks(
            mine.id,
            &[
                titled("c@t", "C"),
                titled("d@t", "D").with_priority(Some(PriorityLevel::Low)),
            ],
            &[titled("a@t", "A remplacée").with_priority(Some(PriorityLevel::High))],
        )
        .await?;
    let open = all_pages(store, mine.id, view(TaskFilter::Open, TaskOrder::Added), 10).await?;
    let titles: Vec<&str> = open
        .iter()
        .map(|stored| stored.task.input().title.as_str())
        .collect();
    assert_eq!(titles, ["A remplacée", "B", "C", "D"]);
    assert_eq!(open[0].id, first.id, "tâche remplacée à sa place");
    assert_eq!(open[1], second);
    assert_eq!(
        store.task(elsewhere.id).await?,
        Some(elsewhere.clone()),
        "même UID dans une autre liste : intouchée"
    );
    // Tâches importées triables par priorité.
    let by_priority = all_pages(
        store,
        mine.id,
        view(TaskFilter::Open, TaskOrder::Priority),
        10,
    )
    .await?
    .iter()
    .map(|stored| stored.task.input().title.clone())
    .collect::<Vec<_>>();
    assert_eq!(by_priority, ["A remplacée", "D", "B", "C"]);

    // Tâches importées, ajoutées ou remplacées, lues dans l'agenda par
    // leur jour d'échéance.
    let due_on = |uid: &str, title: &str| {
        let mut input = titled(uid, title).input().clone();
        input.due = Some(EventTime::Date(date(2025, 7, 1)));
        task(input)
    };
    store
        .import_tasks(mine.id, &[due_on("e@t", "E")], &[due_on("b@t", "B datée")])
        .await?;
    let july = DueDays::new(date(2025, 6, 30), date(2025, 7, 2)).unwrap_or_else(|| panic!("jours"));
    let dated: Vec<String> = store
        .tasks_due(july, DueScope::All, None)
        .await?
        .tasks
        .iter()
        .map(|stored| stored.task.input().title.clone())
        .collect();
    assert_eq!(
        dated,
        ["B datée", "E"],
        "jour d'échéance des tâches importées"
    );

    // Refus : rien n'est écrit.
    let before = all_pages(store, mine.id, view(TaskFilter::Open, TaskOrder::Added), 10).await?;
    assert_eq!(
        store
            .import_tasks(mine.id, &[titled("e@t", "E"), titled("b@t", "B")], &[])
            .await,
        Err(TaskStoreError::DuplicateUid)
    );
    assert_eq!(
        store
            .import_tasks(mine.id, &[titled("e@t", "E")], &[titled("z@t", "Z")])
            .await,
        Err(TaskStoreError::UnknownTask)
    );
    assert_eq!(
        store
            .import_tasks(unknown_list(), &[titled("e@t", "E")], &[])
            .await,
        Err(TaskStoreError::UnknownList)
    );
    assert_eq!(
        all_pages(store, mine.id, view(TaskFilter::Open, TaskOrder::Added), 10).await?,
        before
    );
    Ok(())
}

fn child(uid: &str, title: &str, parent: &str) -> Task {
    let mut input = titled(uid, title).into_input();
    input.parent = Some(parent.to_owned());
    task(input)
}

/// Contrat d'une tâche cochée avec ses sous-tâches
/// ([`TaskStore::complete_tasks`]) : toutes remplacées d'un coup, à leur
/// place ; un refus, même sur la dernière sous-tâche, n'écrit rien.
/// `created` : une parente, deux enfants, une petite-fille, une orpheline ;
/// `elsewhere` : une tâche d'une autre liste.
async fn complete_contract<S>(
    store: &S,
    created: &[StoredTask],
    elsewhere: &StoredTask,
) -> Result<(), TaskStoreError>
where
    S: TaskStore + TaskQuery,
{
    let [parent, c1, _, grandchild, orphan] = created else {
        panic!("cinq tâches");
    };
    let at = task_stamp();
    let done = parent.task.completed_at(at);
    let checked = |stored: &StoredTask| StoredTask {
        task: stored.task.completed_at(at),
        ..stored.clone()
    };
    let subtasks = [checked(c1), checked(grandchild)];
    let ids: Vec<TaskId> = created.iter().map(|s| s.id).collect();

    // Refus sans effet, même quand seule la dernière sous-tâche est en
    // cause : tâche ou sous-tâche inconnue, sous-tâche d'une autre liste,
    // UID d'une autre tâche de la liste.
    assert_eq!(
        store.complete_tasks(unknown_task(), &done, &subtasks).await,
        Err(TaskStoreError::UnknownTask)
    );
    let missing = StoredTask {
        id: unknown_task(),
        ..checked(orphan)
    };
    assert_eq!(
        store
            .complete_tasks(parent.id, &done, &[subtasks[0].clone(), missing])
            .await,
        Err(TaskStoreError::UnknownTask),
        "sous-tâche inconnue"
    );
    assert_eq!(
        store
            .complete_tasks(parent.id, &done, &[subtasks[0].clone(), checked(elsewhere)])
            .await,
        Err(TaskStoreError::UnknownTask),
        "sous-tâche d'une autre liste"
    );
    let stolen = StoredTask {
        task: orphan.task.completed_at(at),
        ..checked(grandchild)
    };
    assert_eq!(
        store
            .complete_tasks(parent.id, &done, &[subtasks[0].clone(), stolen])
            .await,
        Err(TaskStoreError::DuplicateUid),
        "sous-tâche à l'UID d'une autre tâche"
    );
    assert_eq!(
        store
            .complete_tasks(parent.id, &orphan.task, &subtasks)
            .await,
        Err(TaskStoreError::DuplicateUid),
        "tâche à l'UID d'une autre tâche"
    );
    assert_eq!(
        store.tasks_by_id(&ids).await?,
        created.to_vec(),
        "refus sans effet"
    );
    assert_eq!(store.task(elsewhere.id).await?, Some(elsewhere.clone()));

    // Accepté : la parente et ses sous-tâches cochées, à leur place.
    store.complete_tasks(parent.id, &done, &subtasks).await?;
    let mut expected = created.to_vec();
    expected[0].task = done;
    expected[1] = subtasks[0].clone();
    expected[3] = subtasks[1].clone();
    assert_eq!(
        store.tasks_by_id(&ids).await?,
        expected,
        "cochées, à leur place"
    );
    assert_eq!(
        store.task_links(created[0].list).await?,
        expected
            .iter()
            .map(|stored| TaskLink::of(stored, &FakeTimeZones))
            .collect::<Vec<_>>(),
        "liens suivis"
    );
    // Sans sous-tâche : la tâche seule.
    store
        .complete_tasks(orphan.id, &orphan.task.completed_at(at), &[])
        .await?;
    assert!(
        store
            .task(orphan.id)
            .await?
            .is_some_and(|stored| stored.task.is_done())
    );
    Ok(())
}

/// Contrat des sous-tâches du stockage (base sans liste au départ) : la
/// parente relue telle quelle, liens d'une liste, tâches lues par
/// identifiants, suppression groupée.
pub async fn subtask_store_contract<S>(store: &S) -> Result<(), TaskStoreError>
where
    S: TaskStore + TaskQuery,
{
    let list = store.create_task_list(&named("Projet"), false).await?;
    let other = store.create_task_list(&named("Ailleurs"), false).await?;
    let mut created = Vec::new();
    for task in [
        titled("p@norelly.test", "Déménager"),
        child("c1@norelly.test", "Cartons", "p@norelly.test"),
        child("c2@norelly.test", "Adresse", "p@norelly.test"),
        child("g@norelly.test", "Scotch", "c1@norelly.test"),
        child("o@norelly.test", "Orpheline", "absente@norelly.test"),
    ] {
        created.push(store.create_task(list.id, &task).await?);
    }
    let elsewhere = store
        .create_task(other.id, &child("x@norelly.test", "X", "p@norelly.test"))
        .await?;
    let [parent, c1, c2, grandchild, orphan] = created.as_slice() else {
        panic!("cinq tâches");
    };
    assert_eq!(
        store.task(c1.id).await?.map(|stored| stored.task),
        Some(c1.task.clone()),
        "parente relue"
    );
    assert_eq!(c1.task.parent(), Some("p@norelly.test"));

    assert_eq!(
        store.task_links(list.id).await?,
        created
            .iter()
            .map(|stored| TaskLink::of(stored, &FakeTimeZones))
            .collect::<Vec<_>>(),
        "liens de la liste, par ordre d'ajout"
    );
    assert_eq!(store.task_links(unknown_list()).await?, vec![]);

    assert_eq!(
        store
            .tasks_by_id(&[grandchild.id, parent.id, unknown_task()])
            .await?,
        vec![parent.clone(), grandchild.clone()],
        "par ordre d'ajout, inconnue ignorée"
    );
    assert_eq!(store.tasks_by_id(&[]).await?, vec![]);

    // Cochées d'un coup : la parente, la première enfant et la
    // petite-fille, puis l'orpheline seule.
    complete_contract(store, &created, &elsewhere).await?;

    // Détachée de sa parente : le lien suit la tâche remplacée.
    let mut detached = c2.task.clone().into_input();
    detached.parent = None;
    let detached = task(detached);
    store.replace_task(c2.id, &detached).await?;
    let links = store.task_links(list.id).await?;
    assert_eq!(
        links
            .iter()
            .find(|link| link.id == c2.id)
            .map(|l| l.parent.clone()),
        Some(None)
    );

    // Suppression groupée : une tâche et ses sous-tâches.
    assert_eq!(
        store
            .delete_tasks(&[parent.id, c1.id, grandchild.id, unknown_task()])
            .await?,
        3
    );
    assert_eq!(store.delete_tasks(&[]).await?, 0);
    assert_eq!(
        store
            .task_links(list.id)
            .await?
            .into_iter()
            .map(|link| link.id)
            .collect::<Vec<_>>(),
        vec![c2.id, orphan.id]
    );
    assert_eq!(store.task(elsewhere.id).await?, Some(elsewhere.clone()));
    Ok(())
}

/// Filtres et ordres : chaque page est celle de [`TaskView::page_of`] sur
/// les tâches de la liste, quelle que soit la taille des pages ;
/// « aujourd'hui » et « en retard » à [`contract_now`].
async fn filters_and_orders_contract<S: TaskQuery>(
    store: &S,
    list: TaskListId,
    created: &[StoredTask],
) -> Result<(), StoreError> {
    let keyed = with_due_keys(created, list);
    for filter in FILTERS {
        for order in ORDERS {
            let view = view(filter, order);
            let expected = view
                .page_of(keyed.clone(), None, TaskPageSize::new(MAX_TASK_PAGE))
                .tasks;
            for size in [1, 2, 50] {
                assert_eq!(
                    all_pages(store, list, view, size).await?,
                    expected,
                    "{filter:?}, {order:?}, pages de {size}"
                );
            }
        }
    }
    let uids = |tasks: Vec<StoredTask>| -> Vec<String> {
        tasks.iter().map(|s| s.task.uid().to_owned()).collect()
    };
    assert_eq!(
        uids(all_pages(store, list, view(TaskFilter::Today, TaskOrder::Added), 50).await?),
        ["flottante@norelly.test"],
        "aujourd'hui"
    );
    assert_eq!(
        uids(all_pages(store, list, view(TaskFilter::Overdue, TaskOrder::Due), 50).await?),
        [
            "rapport@norelly.test",
            "poubelles@norelly.test",
            "flottante@norelly.test"
        ],
        "en retard, par échéance"
    );
    assert_eq!(
        uids(all_pages(store, list, view(TaskFilter::All, TaskOrder::Priority), 50).await?),
        [
            "rapport@norelly.test",
            "flottante@norelly.test",
            "nue@norelly.test",
            "facture@norelly.test",
            "poubelles@norelly.test",
            "utc@norelly.test",
            "loyer@norelly.test",
            "datee@norelly.test",
            "etape@norelly.test",
        ],
        "par priorité, puis échéance"
    );
    Ok(())
}

/// Contrat de la lecture des tâches à échéance (base sans liste au
/// départ) : par jour d'échéance puis ordre d'ajout ; les rappels ne
/// lisent que les tâches qui sonnent encore et ont au moins un rappel ;
/// au plus [`MAX_AGENDA_TASKS`], troncature signalée. Des tâches faites,
/// ou sans rappel, reçues en masse ne masquent pas celles qui sonnent.
pub async fn due_tasks_contract<S>(store: &S) -> Result<(), TaskStoreError>
where
    S: TaskStore + TaskQuery,
{
    let mine = store.create_task_list(&named("Mes tâches"), true).await?;
    let received = store.create_task_list(&named("Reçue"), false).await?;
    let reminded = |uid: &str, on: Date, status: TaskStatus, reminders: usize| {
        let mut input = TaskInput::new(uid);
        input.title = "Tâche".to_owned();
        input.due = Some(EventTime::Date(on));
        input.status = Some(status);
        if status == TaskStatus::Completed {
            input.completed = Some(Instant::from_utc(wall(on, 12, 0)));
        }
        input.reminders = (0..reminders)
            .map(|_| {
                Reminder::new(ReminderTrigger::Relative {
                    anchor: ReminderAnchor::End,
                    offset_seconds: -3600,
                })
                .unwrap_or_else(|_| panic!("rappel"))
            })
            .collect();
        task(input)
    };
    let due_task = |uid: &str, on: Date, status: TaskStatus| reminded(uid, on, status, 1);
    let ids = |found: &[StoredTask]| found.iter().map(|s| s.id).collect::<Vec<_>>();
    let (tenth, eleventh, twelfth) = (date(2025, 6, 10), date(2025, 6, 11), date(2025, 6, 12));
    let window = DueDays::new(tenth, twelfth).unwrap_or_else(|| panic!("jours"));

    // Par jour d'échéance, puis ordre d'ajout ; une tâche annulée paraît
    // dans l'agenda mais ne sonne pas.
    let later = store
        .create_task(
            mine.id,
            &due_task("tard@t", twelfth, TaskStatus::NeedsAction),
        )
        .await?;
    let sooner = store
        .create_task(
            mine.id,
            &due_task("tot@t", eleventh, TaskStatus::NeedsAction),
        )
        .await?;
    let cancelled = store
        .create_task(
            mine.id,
            &due_task("annulee@t", eleventh, TaskStatus::Cancelled),
        )
        .await?;
    let done = store
        .create_task(
            mine.id,
            &due_task("faite@t", eleventh, TaskStatus::Completed),
        )
        .await?;
    let all = store.tasks_due(window, DueScope::All, None).await?;
    assert_eq!(
        ids(&all.tasks),
        vec![sooner.id, cancelled.id, done.id, later.id],
        "par jour d'échéance, puis ordre d'ajout"
    );
    assert!(!all.truncated());
    let ringing = store.tasks_due(window, DueScope::Ringing, None).await?;
    assert_eq!(
        ids(&ringing.tasks),
        vec![sooner.id, later.id],
        "ni faite ni annulée"
    );
    assert!(!ringing.truncated());

    // Tâches faites reçues en masse, au premier jour de la période : elles
    // remplissent l'agenda (troncature signalée), pas les rappels.
    let flood: Vec<Task> = (0..MAX_AGENDA_TASKS)
        .map(|i| due_task(&format!("{i}@recu"), tenth, TaskStatus::Completed))
        .collect();
    store.import_tasks(received.id, &flood, &[]).await?;
    let all = store.tasks_due(window, DueScope::All, None).await?;
    assert_eq!(all.tasks.len(), MAX_AGENDA_TASKS);
    assert!(all.truncated(), "troncature signalée");
    assert!(
        all.tasks.iter().all(|stored| stored.list == received.id),
        "les échéances les plus proches du début d'abord"
    );
    let ringing = store.tasks_due(window, DueScope::Ringing, None).await?;
    assert_eq!(
        ids(&ringing.tasks),
        vec![sooner.id, later.id],
        "les tâches faites ne masquent pas celles qui sonnent"
    );
    assert!(!ringing.truncated());

    // Tâches à faire sans rappel reçues en masse, au premier jour : elles
    // paraissent dans l'agenda, pas dans les rappels.
    let silent: Vec<Task> = (0..=MAX_AGENDA_TASKS)
        .map(|i| reminded(&format!("{i}@muette"), tenth, TaskStatus::NeedsAction, 0))
        .collect();
    store.import_tasks(received.id, &silent, &[]).await?;
    let ringing = store.tasks_due(window, DueScope::Ringing, None).await?;
    assert_eq!(
        ids(&ringing.tasks),
        vec![sooner.id, later.id],
        "les tâches sans rappel ne masquent pas celles qui sonnent"
    );
    assert!(!ringing.truncated());

    // Tâches à rappel reçues en masse, au premier jour : une lecture en
    // rend au plus la borne, la suite se lit au curseur, jusqu'à la plus
    // tardive.
    let loud: Vec<Task> = (0..=MAX_AGENDA_TASKS)
        .map(|i| due_task(&format!("{i}@bruyante"), tenth, TaskStatus::NeedsAction))
        .collect();
    store.import_tasks(received.id, &loud, &[]).await?;
    let first = store.tasks_due(window, DueScope::Ringing, None).await?;
    assert_eq!(first.tasks.len(), MAX_AGENDA_TASKS);
    assert!(first.truncated());
    assert!(
        first.tasks.iter().all(|stored| stored.list == received.id),
        "les échéances les plus proches du début d'abord"
    );
    let mut read = ids(&first.tasks);
    let mut next = first.next;
    let mut pages = 1;
    while let Some(cursor) = next {
        let page = store
            .tasks_due(window, DueScope::Ringing, Some(cursor))
            .await?;
        assert!(page.tasks.len() <= MAX_AGENDA_TASKS);
        read.extend(ids(&page.tasks));
        next = page.next;
        pages += 1;
        assert!(pages <= 3, "la lecture avance");
    }
    assert_eq!(read.len(), MAX_AGENDA_TASKS + 3, "chaque tâche une fois");
    assert_eq!(
        read.get(MAX_AGENDA_TASKS + 1..),
        Some([sooner.id, later.id].as_slice()),
        "la plus tardive est lue"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar_contracts::FakeCalendarCodec;

    #[tokio::test]
    async fn faux_stockage_respecte_le_contrat_des_echeances() -> Result<(), TaskStoreError> {
        due_tasks_contract(&InMemoryTaskStore::default()).await
    }

    #[tokio::test]
    async fn faux_stockage_respecte_le_contrat() -> Result<(), TaskStoreError> {
        task_store_contract(&InMemoryTaskStore::default()).await
    }

    #[tokio::test]
    async fn faux_stockage_respecte_le_contrat_de_l_import() -> Result<(), TaskStoreError> {
        task_import_contract(&InMemoryTaskStore::default()).await
    }

    #[tokio::test]
    async fn faux_stockage_respecte_le_contrat_des_sous_taches() -> Result<(), TaskStoreError> {
        subtask_store_contract(&InMemoryTaskStore::default()).await
    }

    #[test]
    fn faux_traducteur_respecte_le_contrat_des_taches() {
        task_codec_contract(&FakeCalendarCodec::new(
            Vec::new(),
            crate::calendar_contracts::sample_calendar(),
        ));
    }
}
