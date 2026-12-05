//! Commandes IPC des tâches : listes (« Mes tâches » créée d'office,
//! créer, renommer, supprimer), tâches (ajouter, lire par pages, modifier,
//! cocher, décocher, supprimer, priorité, « en cours » ; pages filtrées
//! et triées).
//!
//! Identifiants, noms, dates, heures et fuseau reçus de l'interface sont
//! revalidés par le domaine (`TaskListId::new`, `TaskId::new`,
//! `TaskListName::new`, `Date::new`, `Time::new`, `TimeZoneId::new`,
//! `edit::new_task`) ; les refus deviennent des codes, aucun texte destiné
//! à l'utilisateur (ADR-011). L'`UID` d'une nouvelle tâche est tiré ici,
//! comme celui d'un événement ; l'instant d'une tâche cochée aussi, et
//! l'`UID` de l'occurrence faite d'une tâche répétée cochée.

use norelly_application::account_actor::unix_now;
use norelly_application::tasks::{
    CompleteTask, EditTasks, EnsureDefaultTaskList, ManageTaskLists, ReadTasks, TaskFailure,
    TaskOutlinePage,
};
use norelly_calendar::JiffTimeZones;
use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::reminder::MAX_REMINDERS_PER_EVENT;
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId};
use norelly_domain::ports::{TaskListSummary, TaskStoreError, TimeZones};
use norelly_domain::tasks::edit::TaskDraft;
use norelly_domain::tasks::list::{TaskListError, TaskListId, TaskListName};
use norelly_domain::tasks::page::{
    NotesBudget, NotesExcerpt, StoredTask, TaskCursor, TaskFilter, TaskId, TaskNow, TaskOrder,
    TaskPageSize, TaskSortKey, TaskView,
};
use norelly_domain::tasks::priority::PriorityLevel;
use norelly_domain::tasks::repeat::task_repeat_view;
use norelly_domain::tasks::task::{TaskError, TaskField};
use norelly_sqlite::tasks::SqliteTaskStore;
use tauri::State;

use crate::calendar::events::{new_uid, user_zone};
use crate::calendar::from_mail::{link_dto, link_of};
use crate::calendar::occurrences::{repeat_dto, repeat_of};
use crate::calendar::reminders::{reminder_dto, reminder_of};
use crate::ipc::{
    CivilDateDto, CivilDateTimeDto, ErrorCodeDto, FieldDto, IpcError, SubtaskDto, SubtaskGroupDto,
    TaskDraftDto, TaskDto, TaskDueDto, TaskFilterDto, TaskListDto, TaskOrderDto, TaskPageDto,
    TaskPriorityDto, TaskViewPageDto, id32,
};
use crate::state::AppState;

/// Tâches : stockage.
#[derive(Debug)]
pub struct TaskServices {
    pub store: SqliteTaskStore<JiffTimeZones>,
}

pub(crate) fn list_id(raw: u32) -> Result<TaskListId, IpcError> {
    TaskListId::new(i64::from(raw)).ok_or_else(|| IpcError::invalid(FieldDto::TaskList))
}

fn task_id(raw: u32) -> Result<TaskId, IpcError> {
    TaskId::new(i64::from(raw)).ok_or_else(|| IpcError::invalid(FieldDto::Task))
}

fn list_name(raw: &str) -> Result<TaskListName, IpcError> {
    TaskListName::new(raw).map_err(|_| IpcError::invalid(FieldDto::TaskListName))
}

/// Échéance saisie : un jour, ou un jour et une heure murale du fuseau
/// `zone` de l'utilisateur.
fn due_of(dto: TaskDueDto, zone: &TimeZoneId) -> Result<EventTime, IpcError> {
    let invalid = || IpcError::invalid(FieldDto::TaskDue);
    let date = |d: CivilDateDto| Date::new(d.year, d.month, d.day).map_err(|_| invalid());
    Ok(match dto {
        TaskDueDto::Day { date: day } => EventTime::Date(date(day)?),
        TaskDueDto::At { at } => EventTime::Zoned {
            local: DateTime::new(
                date(at.date)?,
                Time::new(at.hour, at.minute, 0).map_err(|_| invalid())?,
            ),
            zone: zone.clone(),
        },
    })
}

fn civil_date(date: Date) -> CivilDateDto {
    CivilDateDto {
        year: date.year(),
        month: date.month(),
        day: date.day(),
    }
}

fn civil_date_time(local: DateTime) -> CivilDateTimeDto {
    CivilDateTimeDto {
        date: civil_date(local.date()),
        hour: local.time().hour(),
        minute: local.time().minute(),
    }
}

/// Échéance présentée dans le fuseau `zone` de l'utilisateur : un jour
/// reste un jour, une heure flottante reste telle quelle, une heure UTC ou
/// d'un fuseau est ramenée à l'heure murale de l'utilisateur (gardée
/// telle quelle si son fuseau est inconnu).
fn due_dto(due: &EventTime, zone: &TimeZoneId, zones: &impl TimeZones) -> TaskDueDto {
    let at = |local| TaskDueDto::At {
        at: civil_date_time(local),
    };
    match due {
        EventTime::Date(date) => TaskDueDto::Day {
            date: civil_date(*date),
        },
        EventTime::Floating(local) => at(*local),
        EventTime::Utc(utc) => at(zones
            .to_local(zone, Instant::from_utc(*utc))
            .map_or(*utc, |time| time.local)),
        EventTime::Zoned { local, .. } => at(due
            .instant(zone, zones)
            .and_then(|instant| zones.to_local(zone, instant))
            .map_or(*local, |time| time.local)),
    }
}

/// Tâche lue seule ou rendue par une écriture, avec ses notes complètes.
fn task_dto(
    stored: &StoredTask,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<TaskDto, IpcError> {
    let notes = NotesExcerpt {
        text: stored.task.input().notes.clone(),
        truncated: false,
    };
    dto_with_notes(stored, notes, zone, zones)
}

fn dto_with_notes(
    stored: &StoredTask,
    notes: NotesExcerpt,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<TaskDto, IpcError> {
    let input = stored.task.input();
    Ok(TaskDto {
        id: id32(stored.id.get())?,
        list: id32(stored.list.get())?,
        title: input.title.clone(),
        notes: notes.text,
        notes_truncated: notes.truncated,
        due: input.due.as_ref().map(|due| due_dto(due, zone, zones)),
        done: stored.task.is_done(),
        mail: input.mail_link.as_ref().map(link_dto).transpose()?,
        priority: stored.task.priority_level().map(priority_dto),
        in_process: stored.task.is_in_process(),
        reminders: input.reminders.iter().map(reminder_dto).collect(),
        repeat: repeat_dto(task_repeat_view(&stored.task, zones)),
    })
}

fn priority_dto(level: PriorityLevel) -> TaskPriorityDto {
    match level {
        PriorityLevel::High => TaskPriorityDto::High,
        PriorityLevel::Normal => TaskPriorityDto::Normal,
        PriorityLevel::Low => TaskPriorityDto::Low,
    }
}

fn priority_level(dto: TaskPriorityDto) -> PriorityLevel {
    match dto {
        TaskPriorityDto::High => PriorityLevel::High,
        TaskPriorityDto::Normal => PriorityLevel::Normal,
        TaskPriorityDto::Low => PriorityLevel::Low,
    }
}

fn filter_of(dto: TaskFilterDto) -> TaskFilter {
    match dto {
        TaskFilterDto::Open => TaskFilter::Open,
        TaskFilterDto::Today => TaskFilter::Today,
        TaskFilterDto::Overdue => TaskFilter::Overdue,
        TaskFilterDto::Done => TaskFilter::Done,
        TaskFilterDto::All => TaskFilter::All,
    }
}

fn order_of(dto: TaskOrderDto) -> TaskOrder {
    match dto {
        TaskOrderDto::Added => TaskOrder::Added,
        TaskOrderDto::Due => TaskOrder::Due,
        TaskOrderDto::Priority => TaskOrder::Priority,
    }
}

/// Curseur rendu à l'interface : clé de tri et identifiant de la dernière
/// tâche lue, `premier:second:identifiant`.
fn cursor_text(cursor: TaskCursor) -> String {
    let key = cursor.key();
    format!("{}:{}:{}", key.first, key.second, cursor.last().get())
}

/// Curseur repassé par l'interface, revalidé : trois entiers, un
/// identifiant valide.
fn cursor_of(raw: &str) -> Result<TaskCursor, IpcError> {
    let invalid = || IpcError::invalid(FieldDto::Cursor);
    let parts = raw
        .split(':')
        .map(|part| part.parse::<i64>().map_err(|_| invalid()))
        .collect::<Result<Vec<_>, _>>()?;
    let [first, second, id] = parts[..] else {
        return Err(invalid());
    };
    let id = TaskId::new(id).ok_or_else(invalid)?;
    Ok(TaskCursor::after(TaskSortKey { first, second }, id))
}

/// Instant courant dans le fuseau `zone` de l'utilisateur.
fn task_now(zone: &TimeZoneId, zones: &impl TimeZones) -> Result<TaskNow, IpcError> {
    TaskNow::new(
        Instant::saturating_from_unix_seconds(unix_now()),
        zone,
        zones,
    )
    .map_err(|_| IpcError::invalid(FieldDto::TimeZone))
}

/// Tâche d'une page : comme [`task_dto`], avec l'extrait de ses notes
/// seulement, pris sur le budget de la page.
fn page_task_dto(
    stored: &StoredTask,
    budget: &mut NotesBudget,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<TaskDto, IpcError> {
    let notes = budget.excerpt(&stored.task.input().notes);
    dto_with_notes(stored, notes, zone, zones)
}

/// Tâches du premier niveau d'une page, puis les sous-tâches de celles
/// qui en ont, avec leur avancement. Les notes n'y sont qu'en extrait,
/// sur un budget d'octets pour toute la page (tâches du premier niveau
/// d'abord) : les notes complètes se lisent par [`get_task`].
fn outline_dtos(
    page: &TaskOutlinePage,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<(Vec<TaskDto>, Vec<SubtaskGroupDto>), IpcError> {
    let mut budget = NotesBudget::page();
    let tasks = page
        .entries
        .iter()
        .map(|entry| page_task_dto(&entry.stored, &mut budget, zone, zones))
        .collect::<Result<_, _>>()?;
    let mut subtasks = Vec::new();
    for entry in page
        .entries
        .iter()
        .filter(|entry| !entry.subtasks.is_empty())
    {
        subtasks.push(SubtaskGroupDto {
            parent: id32(entry.stored.id.get())?,
            done: u32::try_from(entry.progress.done).unwrap_or(u32::MAX),
            total: u32::try_from(entry.progress.total).unwrap_or(u32::MAX),
            items: entry
                .subtasks
                .iter()
                .map(|sub| {
                    Ok(SubtaskDto {
                        task: page_task_dto(&sub.stored, &mut budget, zone, zones)?,
                        below: u32::try_from(sub.below).unwrap_or(u32::MAX),
                    })
                })
                .collect::<Result<_, IpcError>>()?,
            hidden: u32::try_from(entry.hidden).unwrap_or(u32::MAX),
        });
    }
    Ok((tasks, subtasks))
}

fn list_dto(summary: &TaskListSummary) -> Result<TaskListDto, IpcError> {
    Ok(TaskListDto {
        id: id32(summary.stored.id.get())?,
        name: summary.stored.list.name.as_str().to_owned(),
        default: summary.stored.default,
        open: u32::try_from(summary.open).unwrap_or(u32::MAX),
        done: u32::try_from(summary.done).unwrap_or(u32::MAX),
        read_only: summary.read_only,
    })
}

/// Refus en code : saisie refusée (titre, notes, échéance, dont celle
/// qu'une tâche répétée ne peut perdre), nom de liste
/// pris ou invalide, liste par défaut, liste en lecture seule, liste ou
/// tâche inconnues ; le reste
/// est une erreur de stockage.
pub(crate) fn failure(e: TaskFailure) -> IpcError {
    match e {
        TaskFailure::Task(TaskError::NoTitle | TaskError::TooLong(TaskField::Title)) => {
            IpcError::invalid(FieldDto::TaskTitle)
        }
        TaskFailure::Task(TaskError::InvalidCharacter(TaskField::Title)) => {
            IpcError::invalid(FieldDto::TaskTitle)
        }
        TaskFailure::Task(TaskError::TooLong(TaskField::Notes))
        | TaskFailure::Task(TaskError::InvalidCharacter(TaskField::Notes)) => {
            IpcError::invalid(FieldDto::TaskNotes)
        }
        TaskFailure::Task(
            TaskError::UnknownTimeZone | TaskError::OutOfRange | TaskError::RuleWithoutDue,
        ) => IpcError::invalid(FieldDto::TaskDue),
        TaskFailure::Task(TaskError::Reminder) => IpcError::invalid(FieldDto::TaskReminders),
        TaskFailure::Task(
            TaskError::InvalidRepeat | TaskError::RuleNotAllDay | TaskError::UntilKindMismatch,
        ) => IpcError::invalid(FieldDto::TaskRepeat),
        TaskFailure::Task(_) => IpcError::invalid(FieldDto::Task),
        TaskFailure::List(TaskListError::NameTaken) => IpcError {
            field: Some(FieldDto::TaskListName),
            ..IpcError::new(ErrorCodeDto::TaskListExists)
        },
        TaskFailure::List(_) => IpcError::invalid(FieldDto::TaskListName),
        TaskFailure::Store(TaskStoreError::UnknownList) => IpcError::not_found(FieldDto::TaskList),
        TaskFailure::Store(TaskStoreError::UnknownTask) => IpcError::not_found(FieldDto::Task),
        TaskFailure::Store(TaskStoreError::DefaultList) => IpcError {
            field: Some(FieldDto::TaskList),
            ..IpcError::new(ErrorCodeDto::TaskListDefault)
        },
        TaskFailure::Store(TaskStoreError::ReadOnlyList) => IpcError {
            field: Some(FieldDto::TaskList),
            ..IpcError::new(ErrorCodeDto::TaskListReadOnly)
        },
        TaskFailure::Store(e) => IpcError::storage(e),
    }
}

/// Brouillon du domaine d'après la saisie (échéance et lien vers le mail
/// d'origine revalidés ici, le reste par le domaine). Le lien n'est lu
/// qu'à la création ; la répétition (date de fin revalidée ici) et les
/// rappels de la tâche modifiée sont gardés quand la saisie n'en porte
/// pas. Au plus [`MAX_REMINDERS_PER_EVENT`] rappels, chacun revalidé.
fn draft_of(dto: TaskDraftDto, zone: &TimeZoneId) -> Result<TaskDraft, IpcError> {
    let invalid = || IpcError::invalid(FieldDto::TaskReminders);
    let reminders = match &dto.reminders {
        Some(list) if list.len() > MAX_REMINDERS_PER_EVENT => return Err(invalid()),
        Some(list) => Some(
            list.iter()
                .map(|r| reminder_of(r).map_err(|_| invalid()))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        None => None,
    };
    Ok(TaskDraft {
        title: dto.title,
        notes: dto.notes,
        due: dto.due.map(|due| due_of(due, zone)).transpose()?,
        mail: dto.mail.as_ref().map(link_of).transpose()?,
        repeat: repeat_of(dto.repeat).map_err(|_| IpcError::invalid(FieldDto::TaskRepeat))?,
        reminders,
    })
}

/// Listes de tâches, la liste par défaut d'abord, avec leurs nombres de
/// tâches à faire et faites.
#[tauri::command]
#[specta::specta]
pub async fn list_task_lists(state: State<'_, AppState>) -> Result<Vec<TaskListDto>, IpcError> {
    ReadTasks {
        query: &state.tasks.store,
    }
    .lists()
    .await
    .map_err(IpcError::storage)?
    .iter()
    .map(list_dto)
    .collect()
}

/// Crée la liste par défaut nommée `name` (« Mes tâches », dans la langue
/// de l'utilisateur) si elle manque ; `true` si elle a été créée. Appelé
/// au démarrage.
#[tauri::command]
#[specta::specta]
pub async fn ensure_default_task_list(
    state: State<'_, AppState>,
    name: String,
) -> Result<bool, IpcError> {
    let name = list_name(&name)?;
    EnsureDefaultTaskList {
        store: &state.tasks.store,
    }
    .execute(&name)
    .await
    .map(|created| created.is_some())
    .map_err(failure)
}

/// Nouvelle liste nommée `name`, reliée à rien : rien à synchroniser.
#[tauri::command]
#[specta::specta]
pub async fn create_task_list(
    state: State<'_, AppState>,
    name: String,
) -> Result<TaskListDto, IpcError> {
    let name = list_name(&name)?;
    let stored = ManageTaskLists {
        store: &state.tasks.store,
    }
    .create(name)
    .await
    .map_err(failure)?;
    list_dto(&TaskListSummary {
        stored,
        open: 0,
        done: 0,
        read_only: false,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn rename_task_list(
    state: State<'_, AppState>,
    list: u32,
    name: String,
) -> Result<(), IpcError> {
    let (id, name) = (list_id(list)?, list_name(&name)?);
    ManageTaskLists {
        store: &state.tasks.store,
    }
    .rename(id, name)
    .await
    .map_err(failure)?;
    state.task_list_changed(&[id]);
    Ok(())
}

/// Supprime la liste et ses tâches ; renvoie leur nombre. Rien à
/// synchroniser : son lien avec une liste en ligne est oublié avec elle,
/// la liste du serveur reste.
#[tauri::command]
#[specta::specta]
pub async fn delete_task_list(state: State<'_, AppState>, list: u32) -> Result<u32, IpcError> {
    let id = list_id(list)?;
    let deleted = ManageTaskLists {
        store: &state.tasks.store,
    }
    .delete(id)
    .await
    .map_err(failure)?;
    Ok(u32::try_from(deleted).unwrap_or(u32::MAX))
}

/// Page des tâches du premier niveau de la liste `list`, à faire (`done`
/// faux) ou faites, par ordre d'ajout, après la tâche `after` ; au plus
/// `limit` (borné par le domaine). Chacune avec ses sous-tâches à plat
/// et son avancement (plan du domaine : un seul niveau, boucles rompues,
/// parente absente au premier niveau). Échéances rendues dans le fuseau
/// IANA `zone`.
#[tauri::command]
#[specta::specta]
pub async fn list_tasks(
    state: State<'_, AppState>,
    list: u32,
    done: bool,
    after: Option<u32>,
    limit: u32,
    zone: String,
) -> Result<TaskPageDto, IpcError> {
    let id = list_id(list)?;
    // Ordre d'ajout : la clé de tri est constante, le curseur est
    // l'identifiant de la dernière tâche lue.
    let after = after
        .map(|raw| task_id(raw).map(|id| TaskCursor::after(TaskSortKey::default(), id)))
        .transpose()
        .map_err(|_| IpcError::invalid(FieldDto::Cursor))?;
    let zone = user_zone(&state, &zone)?;
    let zones = &state.calendar.zones;
    let now = task_now(&zone, zones)?;
    let view = TaskView {
        filter: if done {
            TaskFilter::Done
        } else {
            TaskFilter::Open
        },
        order: TaskOrder::Added,
        now,
    };
    let size = TaskPageSize::new(usize::try_from(limit).unwrap_or(usize::MAX));
    let page = ReadTasks {
        query: &state.tasks.store,
    }
    .outline(id, view, after, size)
    .await
    .map_err(IpcError::storage)?;
    let (tasks, subtasks) = outline_dtos(&page, &zone, zones)?;
    Ok(TaskPageDto {
        tasks,
        next: page
            .next
            .map(|cursor| id32(cursor.last().get()))
            .transpose()?,
        subtasks,
    })
}

/// Page des tâches de la liste `list` retenues par `filter` (aujourd'hui
/// et en retard jugés dans le fuseau IANA `zone`), rangées par `order`,
/// après le curseur `after` rendu par la page précédente ; au plus `limit`
/// (borné par le domaine).
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn view_tasks(
    state: State<'_, AppState>,
    list: u32,
    filter: TaskFilterDto,
    order: TaskOrderDto,
    after: Option<String>,
    limit: u32,
    zone: String,
) -> Result<TaskViewPageDto, IpcError> {
    let id = list_id(list)?;
    let after = after.as_deref().map(cursor_of).transpose()?;
    let zone = user_zone(&state, &zone)?;
    let zones = &state.calendar.zones;
    let view = TaskView {
        filter: filter_of(filter),
        order: order_of(order),
        now: task_now(&zone, zones)?,
    };
    let size = TaskPageSize::new(usize::try_from(limit).unwrap_or(usize::MAX));
    let page = ReadTasks {
        query: &state.tasks.store,
    }
    .outline(id, view, after, size)
    .await
    .map_err(IpcError::storage)?;
    let (tasks, subtasks) = outline_dtos(&page, &zone, zones)?;
    Ok(TaskViewPageDto {
        tasks,
        next: page.next.map(cursor_text),
        subtasks,
    })
}

/// Règle le niveau de priorité de la tâche `task` (`None` : aucune).
#[tauri::command]
#[specta::specta]
pub async fn set_task_priority(
    state: State<'_, AppState>,
    task: u32,
    priority: Option<TaskPriorityDto>,
    zone: String,
) -> Result<TaskDto, IpcError> {
    let id = task_id(task)?;
    let zone = user_zone(&state, &zone)?;
    let zones = &state.calendar.zones;
    let stored = EditTasks {
        store: &state.tasks.store,
        zones,
    }
    .set_priority(id, priority.map(priority_level))
    .await
    .map_err(failure)?;
    state.task_list_changed(&[stored.list]);
    task_dto(&stored, &zone, zones)
}

/// Marque la tâche `task` en cours (`on`) ou la remet à faire.
#[tauri::command]
#[specta::specta]
pub async fn set_task_in_process(
    state: State<'_, AppState>,
    task: u32,
    on: bool,
    zone: String,
) -> Result<TaskDto, IpcError> {
    let id = task_id(task)?;
    let zone = user_zone(&state, &zone)?;
    let zones = &state.calendar.zones;
    let stored = EditTasks {
        store: &state.tasks.store,
        zones,
    }
    .set_in_process(id, on)
    .await
    .map_err(failure)?;
    state.task_list_changed(&[stored.list]);
    task_dto(&stored, &zone, zones)
}

/// Tâche `task` avec ses notes complètes, échéance rendue dans le
/// fuseau IANA `zone`.
#[tauri::command]
#[specta::specta]
pub async fn get_task(
    state: State<'_, AppState>,
    task: u32,
    zone: String,
) -> Result<TaskDto, IpcError> {
    let id = task_id(task)?;
    let zone = user_zone(&state, &zone)?;
    let stored = ReadTasks {
        query: &state.tasks.store,
    }
    .task(id)
    .await
    .map_err(failure)?;
    task_dto(&stored, &zone, &state.calendar.zones)
}

/// Ajoute une tâche à faire en fin de la liste `list` ; une échéance avec
/// heure est une heure murale du fuseau IANA `zone`.
#[tauri::command]
#[specta::specta]
pub async fn create_task(
    state: State<'_, AppState>,
    list: u32,
    draft: TaskDraftDto,
    zone: String,
) -> Result<TaskDto, IpcError> {
    let id = list_id(list)?;
    let zone = user_zone(&state, &zone)?;
    let draft = draft_of(draft, &zone)?;
    let uid = new_uid()?;
    let zones = &state.calendar.zones;
    let stored = EditTasks {
        store: &state.tasks.store,
        zones,
    }
    .create(id, &uid, draft)
    .await
    .map_err(failure)?;
    state.task_list_changed(&[stored.list]);
    task_dto(&stored, &zone, zones)
}

/// Modifie le titre, les notes et l'échéance de la tâche `task`.
#[tauri::command]
#[specta::specta]
pub async fn update_task(
    state: State<'_, AppState>,
    task: u32,
    draft: TaskDraftDto,
    zone: String,
) -> Result<TaskDto, IpcError> {
    let id = task_id(task)?;
    let zone = user_zone(&state, &zone)?;
    let draft = draft_of(draft, &zone)?;
    let zones = &state.calendar.zones;
    let stored = EditTasks {
        store: &state.tasks.store,
        zones,
    }
    .update(id, draft)
    .await
    .map_err(failure)?;
    state.task_list_changed(&[stored.list]);
    task_dto(&stored, &zone, zones)
}

/// Coche (`done`) ou décoche la tâche `task`. Une tâche répétée cochée
/// avance à son échéance suivante (calculée dans le fuseau IANA `zone`)
/// et rendue telle, à faire ; l'occurrence faite est ajoutée à la liste.
#[tauri::command]
#[specta::specta]
pub async fn set_task_done(
    state: State<'_, AppState>,
    task: u32,
    done: bool,
    zone: String,
) -> Result<TaskDto, IpcError> {
    let id = task_id(task)?;
    let zone = user_zone(&state, &zone)?;
    let zones = &state.calendar.zones;
    let now = Instant::saturating_from_unix_seconds(unix_now());
    let stored = if done {
        CompleteTask {
            store: &state.tasks.store,
            zones,
            expander: &state.calendar.expander,
        }
        .execute(id, now, &new_uid()?, &zone)
        .await
        .map_err(failure)?
        .task
    } else {
        EditTasks {
            store: &state.tasks.store,
            zones,
        }
        .set_done(id, false, now)
        .await
        .map_err(failure)?
    };
    state.task_list_changed(&[stored.list]);
    task_dto(&stored, &zone, zones)
}

/// Ajoute une sous-tâche à faire à la tâche `parent`, dans sa liste ;
/// ajoutée à une sous-tâche, elle rejoint la tâche du premier niveau (un
/// seul niveau affiché). Échéance avec heure : heure murale du fuseau
/// IANA `zone`.
#[tauri::command]
#[specta::specta]
pub async fn create_subtask(
    state: State<'_, AppState>,
    parent: u32,
    draft: TaskDraftDto,
    zone: String,
) -> Result<TaskDto, IpcError> {
    let id = task_id(parent)?;
    let zone = user_zone(&state, &zone)?;
    let draft = draft_of(draft, &zone)?;
    let uid = new_uid()?;
    let zones = &state.calendar.zones;
    let stored = EditTasks {
        store: &state.tasks.store,
        zones,
    }
    .create_subtask(id, &uid, draft)
    .await
    .map_err(failure)?;
    state.task_list_changed(&[stored.list]);
    task_dto(&stored, &zone, zones)
}

/// Coche la tâche `task` et ses sous-tâches encore à faire, à tous les
/// niveaux ; rend le nombre de sous-tâches cochées. Une tâche répétée
/// avance à son échéance suivante (calculée dans le fuseau IANA `zone`)
/// comme par [`set_task_done`] : ses sous-tâches sont remises à faire, et
/// le nombre rendu est celui des sous-tâches remises à faire.
#[tauri::command]
#[specta::specta]
pub async fn complete_task_with_subtasks(
    state: State<'_, AppState>,
    task: u32,
    zone: String,
) -> Result<u32, IpcError> {
    let id = task_id(task)?;
    let zone = user_zone(&state, &zone)?;
    let checked = CompleteTask {
        store: &state.tasks.store,
        zones: &state.calendar.zones,
        expander: &state.calendar.expander,
    }
    .with_subtasks(
        id,
        Instant::saturating_from_unix_seconds(unix_now()),
        &new_uid()?,
        &zone,
    )
    .await
    .map_err(failure)?;
    state.task_list_changed(&[checked.task.list]);
    Ok(u32::try_from(checked.subtasks).unwrap_or(u32::MAX))
}

/// Supprime la tâche `task` et ses sous-tâches ; `false` si elle
/// n'existait plus.
#[tauri::command]
#[specta::specta]
pub async fn delete_task(state: State<'_, AppState>, task: u32) -> Result<bool, IpcError> {
    let id = task_id(task)?;
    let list = match (ReadTasks {
        query: &state.tasks.store,
    })
    .task(id)
    .await
    {
        Ok(stored) => stored.list,
        Err(TaskFailure::Store(TaskStoreError::UnknownTask)) => return Ok(false),
        Err(e) => return Err(failure(e)),
    };
    let deleted = EditTasks {
        store: &state.tasks.store,
        zones: &state.calendar.zones,
    }
    .delete(id)
    .await
    .map_err(failure)?;
    if deleted {
        state.task_list_changed(&[list]);
    }
    Ok(deleted)
}

pub mod export;

#[cfg(test)]
mod tests;
