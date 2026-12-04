//! Rappels de l'agenda (ADR-018) : démarrage du planificateur, rappels
//! présentés (manqués compris), report, acquittement ; traduction des
//! rappels d'un événement entre le domaine et l'IPC.
//!
//! Le planificateur tourne dans l'application seulement : aucun
//! processus résident. Il émet [`ReminderEventDto`], dont les
//! notifications sont décidées par le domaine (séparées ou regroupées) ;
//! l'interface en compose le texte (titre et heure) et appelle
//! `show_notification`, qui le revalide (ADR-015). Un rappel de tâche
//! (échéance d'une tâche) est désigné par la tâche au lieu de l'agenda. Les clés reçues (agenda, `UID`, début de
//! l'occurrence), la durée d'un report et le fuseau sont revalidés par le
//! domaine ; aucun texte destiné à l'utilisateur (ADR-011).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use norelly_application::calendar::reminders::{
    ReminderControl, ReminderList, ReminderView, Reminders, run_scheduler,
};
use norelly_calendar::{CalcardExpander, JiffTimeZones};
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::event::check_uid;
use norelly_domain::calendar::reminder::{
    Reminder, ReminderAnchor, ReminderKey, ReminderNotification, ReminderSource, ReminderTrigger,
    SnoozeDelay, reminder_notifications,
};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId};
use norelly_domain::ports::{StoreError, TimeZones};
use norelly_sqlite::calendar::SqliteCalendarStore;
use norelly_sqlite::reminders::SqliteReminderStore;
use norelly_domain::tasks::page::TaskId;
use norelly_sqlite::tasks::SqliteTaskStore;
use tauri::State;

use crate::ipc::{
    FieldDto, IpcError, ReminderAlertDto, ReminderDto, ReminderEventDto, ReminderListDto,
    ReminderNotificationDto, id32,
};
use crate::state::AppState;

/// Rappels de l'application : stockage SQLite, développement réel des
/// séries, tâches à échéance, base des fuseaux.
pub type AppReminders = Reminders<
    SqliteCalendarStore,
    CalcardExpander,
    SqliteReminderStore,
    SqliteTaskStore<JiffTimeZones>,
    JiffTimeZones,
>;

/// Rappels et pilotage du planificateur.
#[derive(Debug)]
pub struct ReminderServices {
    pub reminders: Arc<AppReminders>,
    pub control: Arc<ReminderControl>,
    started: AtomicBool,
}

impl ReminderServices {
    #[must_use]
    pub fn new(
        calendar: SqliteCalendarStore,
        store: SqliteReminderStore,
        tasks: SqliteTaskStore<JiffTimeZones>,
    ) -> Self {
        Self {
            reminders: Arc::new(Reminders {
                query: calendar,
                expander: CalcardExpander,
                store,
                tasks,
                zones: JiffTimeZones,
            }),
            control: Arc::new(ReminderControl::new(TimeZoneId::utc())),
            started: AtomicBool::new(false),
        }
    }

    /// Les événements ou les tâches ont changé : le planificateur
    /// recalcule son réveil.
    pub fn changed(&self) {
        self.control.changed();
    }

    /// Fixe le fuseau de l'utilisateur ; au premier appel, fait le passage
    /// de rattrapage (rappels manqués enregistrés, sans notification) puis
    /// lance le planificateur, dont les rappels à signaler passent par
    /// `emit`.
    pub async fn start(
        &self,
        zone: TimeZoneId,
        emit: impl FnMut(Vec<ReminderView>) + Send + 'static,
    ) -> Result<(), StoreError> {
        self.control.set_zone(zone.clone());
        if self.started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        if let Err(e) = self.reminders.tick(system_now(), &zone).await {
            self.started.store(false, Ordering::SeqCst);
            return Err(e);
        }
        tauri::async_runtime::spawn(run_scheduler(
            Arc::clone(&self.reminders),
            Arc::clone(&self.control),
            system_now,
            emit,
        ));
        Ok(())
    }
}

/// Instant courant de l'horloge du système.
#[must_use]
pub fn system_now() -> Instant {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    Instant::saturating_from_unix_seconds(seconds)
}

/// Heure UTC `AAAA-MM-JJTHH:MM:SS` reçue de l'interface.
fn parse_utc(raw: &str) -> Option<Instant> {
    let bytes = raw.as_bytes();
    if raw.len() != 19 || bytes.get(10) != Some(&b'T') {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = raw.get(range)?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let separators = [(4, b'-'), (7, b'-'), (13, b':'), (16, b':')];
    if separators.iter().any(|(i, c)| bytes.get(*i) != Some(c)) {
        return None;
    }
    let date = Date::new(
        i32::try_from(number(0..4)?).ok()?,
        u8::try_from(number(5..7)?).ok()?,
        u8::try_from(number(8..10)?).ok()?,
    )
    .ok()?;
    let time = Time::new(
        u8::try_from(number(11..13)?).ok()?,
        u8::try_from(number(14..16)?).ok()?,
        u8::try_from(number(17..19)?).ok()?,
    )
    .ok()?;
    Some(Instant::from_utc(DateTime::new(date, time)))
}

/// Rappel du domaine d'après la saisie, revalidé.
pub(crate) fn reminder_of(dto: &ReminderDto) -> Result<Reminder, IpcError> {
    let invalid = || IpcError::invalid(FieldDto::EventReminders);
    let trigger = match dto {
        ReminderDto::Relative { seconds, from_end } => ReminderTrigger::Relative {
            anchor: if *from_end {
                ReminderAnchor::End
            } else {
                ReminderAnchor::Start
            },
            offset_seconds: i64::from(*seconds),
        },
        ReminderDto::Absolute { utc } => {
            ReminderTrigger::Absolute(parse_utc(utc).ok_or_else(invalid)?)
        }
    };
    Reminder::new(trigger).map_err(|_| invalid())
}

/// Rappel d'un événement pour l'interface.
pub(crate) fn reminder_dto(reminder: &Reminder) -> ReminderDto {
    match reminder.trigger() {
        ReminderTrigger::Relative {
            anchor,
            offset_seconds,
        } => ReminderDto::Relative {
            // Borné à quatre semaines par le domaine.
            seconds: i32::try_from(offset_seconds).unwrap_or(0),
            from_end: anchor == ReminderAnchor::End,
        },
        ReminderTrigger::Absolute(at) => ReminderDto::Absolute {
            utc: at.to_utc().to_string(),
        },
    }
}

/// Fuseau de l'utilisateur, revalidé et connu de la base des fuseaux.
fn user_zone(raw: &str) -> Result<TimeZoneId, IpcError> {
    let zone = TimeZoneId::new(raw).map_err(|_| IpcError::invalid(FieldDto::TimeZone))?;
    JiffTimeZones
        .to_local(&zone, Instant::saturating_from_unix_seconds(0))
        .map_err(|_| IpcError::invalid(FieldDto::TimeZone))?;
    Ok(zone)
}

/// Clé d'un rappel reçue de l'interface, revalidée : la tâche `task` si
/// elle n'est pas 0, l'agenda `calendar` sinon.
fn key_of(
    calendar: u32,
    task: u32,
    uid: &str,
    occurrence: &str,
) -> Result<ReminderKey, IpcError> {
    let invalid = || IpcError::invalid(FieldDto::Reminder);
    check_uid(uid).map_err(|_| invalid())?;
    let source = if task == 0 {
        ReminderSource::Calendar(CalendarId::new(i64::from(calendar)).ok_or_else(invalid)?)
    } else {
        ReminderSource::Task(TaskId::new(i64::from(task)).ok_or_else(invalid)?)
    };
    Ok(ReminderKey {
        source,
        uid: uid.to_owned(),
        occurrence_start: parse_utc(occurrence).ok_or_else(invalid)?,
    })
}

/// Rappel présenté, heure de l'occurrence dans le fuseau `zone`.
pub(crate) fn alert_dto(
    view: &ReminderView,
    zone: &TimeZoneId,
) -> Result<ReminderAlertDto, IpcError> {
    let start = JiffTimeZones
        .to_local(zone, view.key.occurrence_start)
        .map_err(|_| IpcError::invalid(FieldDto::TimeZone))?
        .local;
    let (calendar, task) = match view.key.source {
        ReminderSource::Calendar(id) => (id32(id.get())?, 0),
        ReminderSource::Task(id) => (0, id32(id.get())?),
    };
    Ok(ReminderAlertDto {
        calendar,
        task,
        uid: view.key.uid.clone(),
        occurrence: view.key.occurrence_start.to_utc().to_string(),
        start: start.to_string(),
        all_day: view.all_day,
        title: view.title.clone(),
    })
}

/// Événement des rappels `views` arrivés ensemble, heures dans le fuseau
/// `zone` : leurs notifications, séparées ou regroupées selon le domaine ;
/// `None` si aucun n'est présentable.
pub(crate) fn event_dto(views: &[ReminderView], zone: &TimeZoneId) -> Option<ReminderEventDto> {
    let alerts: Vec<ReminderAlertDto> = views
        .iter()
        .filter_map(|view| alert_dto(view, zone).ok())
        .collect();
    let notifications: Vec<ReminderNotificationDto> = reminder_notifications(alerts)
        .into_iter()
        .map(|notification| match notification {
            ReminderNotification::Single(reminder) => ReminderNotificationDto::Single { reminder },
            ReminderNotification::Group { first, count } => ReminderNotificationDto::Group {
                first,
                count: u32::try_from(count).unwrap_or(u32::MAX),
            },
        })
        .collect();
    (!notifications.is_empty()).then_some(ReminderEventDto { notifications })
}

fn list_dto(list: &ReminderList, zone: &TimeZoneId) -> Result<ReminderListDto, IpcError> {
    Ok(ReminderListDto {
        reminders: list
            .reminders
            .iter()
            .map(|view| alert_dto(view, zone))
            .collect::<Result<_, _>>()?,
        omitted: u32::try_from(list.omitted).unwrap_or(u32::MAX),
    })
}

/// Démarrage des rappels, sans `AppHandle` (testable) : passage de
/// rattrapage puis planificateur ; rend les rappels présentés (manqués
/// compris).
pub(crate) async fn start_with(
    state: &AppState,
    zone: &str,
    emit: impl FnMut(Vec<ReminderView>) + Send + 'static,
) -> Result<ReminderListDto, IpcError> {
    let zone = user_zone(zone)?;
    let services = &state.reminders;
    services
        .start(zone.clone(), emit)
        .await
        .map_err(IpcError::storage)?;
    let list = services
        .reminders
        .active(system_now())
        .await
        .map_err(IpcError::storage)?;
    list_dto(&list, &zone)
}

/// Démarre les rappels dans le fuseau IANA `zone` de l'utilisateur (une
/// fois ; un nouvel appel change seulement le fuseau) et rend les
/// rappels à présenter, manqués compris. Les rappels qui arrivent
/// ensuite à échéance sont émis ([`ReminderEventDto`]).
#[tauri::command]
#[specta::specta]
pub async fn start_reminders(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    zone: String,
) -> Result<ReminderListDto, IpcError> {
    let control = Arc::clone(&state.reminders.control);
    start_with(&state, &zone, move |views| {
        if let Some(event) = event_dto(&views, &control.zone()) {
            let _ = tauri_specta::Event::emit(&event, &app);
        }
    })
    .await
}

/// Rappels à présenter (actifs, récents, plafonnés), heures dans le
/// fuseau IANA `zone`.
#[tauri::command]
#[specta::specta]
pub async fn list_reminders(
    state: State<'_, AppState>,
    zone: String,
) -> Result<ReminderListDto, IpcError> {
    let zone = user_zone(&zone)?;
    let list = state
        .reminders
        .reminders
        .active(system_now())
        .await
        .map_err(IpcError::storage)?;
    list_dto(&list, &zone)
}

/// Reporte de `minutes` minutes le rappel de l'occurrence désignée (ou de
/// l'échéance de la tâche `task`, 0 pour un événement) ; rappel inconnu (déjà ignoré) :
/// `not_found`.
#[tauri::command]
#[specta::specta]
pub async fn snooze_reminder(
    state: State<'_, AppState>,
    calendar: u32,
    task: u32,
    uid: String,
    occurrence: String,
    minutes: u32,
) -> Result<(), IpcError> {
    let key = key_of(calendar, task, &uid, &occurrence)?;
    let delay = SnoozeDelay::minutes(minutes).map_err(|_| IpcError::invalid(FieldDto::Reminder))?;
    let services = &state.reminders;
    let found = services
        .reminders
        .snooze(&key, delay, system_now())
        .await
        .map_err(IpcError::storage)?;
    if !found {
        return Err(IpcError::not_found(FieldDto::Reminder));
    }
    services.changed();
    Ok(())
}

/// Ignore (acquitte) le rappel de l'occurrence désignée (ou de l'échéance
/// de la tâche `task`, 0 pour un événement) ; sans effet s'il l'est déjà.
#[tauri::command]
#[specta::specta]
pub async fn dismiss_reminder(
    state: State<'_, AppState>,
    calendar: u32,
    task: u32,
    uid: String,
    occurrence: String,
) -> Result<(), IpcError> {
    let key = key_of(calendar, task, &uid, &occurrence)?;
    state
        .reminders
        .reminders
        .dismiss(&key)
        .await
        .map_err(IpcError::storage)?;
    state.reminders.changed();
    Ok(())
}

/// Ignore tous les rappels présentés (pas ceux reportés) ; renvoie leur
/// nombre.
#[tauri::command]
#[specta::specta]
pub async fn dismiss_all_reminders(state: State<'_, AppState>) -> Result<u32, IpcError> {
    let count = state
        .reminders
        .reminders
        .dismiss_all(system_now())
        .await
        .map_err(IpcError::storage)?;
    state.reminders.changed();
    Ok(u32::try_from(count).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests;
