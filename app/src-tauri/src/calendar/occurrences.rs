//! Commandes IPC des occurrences d'une série (ADR-018) : lire une
//! occurrence, la modifier ou la supprimer seule, avec les suivantes, ou
//! toute la série ; et traduction de la répétition saisie ou présentée.
//!
//! La clé d'une occurrence est celle que la lecture d'une période a
//! rendue (`recurrence_id`) ; elle est relue ici (dates et heures
//! revalidées par `Date::new`, `Time::new`, `TimeZoneId::new`), puis le
//! domaine vérifie qu'elle désigne bien une occurrence de la série.
//! L'`UID` d'une nouvelle série (« celui-ci et les suivants ») est tiré
//! ici, comme à la création d'un événement.

use norelly_application::calendar::events::{
    DeleteOccurrence, OccurrenceUpdate, ReadOccurrence, UpdateOccurrence,
};
use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::recurrence::Frequency;
use norelly_domain::calendar::repeat::{
    Repeat, RepeatEnd, RepeatFrequency, RepeatView, SimpleRepeat,
};
use norelly_domain::calendar::series::EditScope;
use norelly_domain::calendar::time::{Date, DateTime, Time, TimeZoneId, Weekday};
use tauri::State;

use super::events::{calendar_id, draft_of, event_dto, failure, new_uid, uid_of, user_zone};
use super::notices::{notices, organizing_event};
use crate::ipc::{
    AttendeeNoticeDto, CalendarEventDto, CalendarEventRefDto, CivilDateDto, EditScopeDto,
    EventDraftDto, EventTimeDto, FieldDto, IpcError, OccurrenceScopeDto, RepeatDto, RepeatEndDto,
    RepeatFrequencyDto, RepeatInputDto, RuleFrequencyDto, SimpleRepeatDto, WeekdayDto,
};
use crate::state::AppState;

/// Répétition saisie, revalidée par le domaine (date de fin ici, le reste
/// par `SimpleRepeat::rule`).
pub(crate) fn repeat_of(dto: RepeatInputDto) -> Result<Repeat, IpcError> {
    Ok(match dto {
        RepeatInputDto::Never => Repeat::Never,
        RepeatInputDto::Keep => Repeat::Keep,
        RepeatInputDto::Simple { repeat } => Repeat::Simple(SimpleRepeat {
            frequency: match repeat.frequency {
                RepeatFrequencyDto::Daily => RepeatFrequency::Daily,
                RepeatFrequencyDto::Weekly => RepeatFrequency::Weekly,
                RepeatFrequencyDto::Monthly => RepeatFrequency::Monthly,
                RepeatFrequencyDto::Yearly => RepeatFrequency::Yearly,
            },
            interval: repeat.interval,
            weekdays: repeat.weekdays.into_iter().map(weekday_of).collect(),
            end: match repeat.end {
                RepeatEndDto::Never => RepeatEnd::Never,
                RepeatEndDto::After { count } => RepeatEnd::After(count),
                RepeatEndDto::OnDate { date } => RepeatEnd::OnDate(
                    Date::new(date.year, date.month, date.day)
                        .map_err(|_| IpcError::invalid(FieldDto::EventRepeat))?,
                ),
            },
        }),
    })
}

const fn weekday_of(dto: WeekdayDto) -> Weekday {
    match dto {
        WeekdayDto::Monday => Weekday::Monday,
        WeekdayDto::Tuesday => Weekday::Tuesday,
        WeekdayDto::Wednesday => Weekday::Wednesday,
        WeekdayDto::Thursday => Weekday::Thursday,
        WeekdayDto::Friday => Weekday::Friday,
        WeekdayDto::Saturday => Weekday::Saturday,
        WeekdayDto::Sunday => Weekday::Sunday,
    }
}

const fn weekday_dto(day: Weekday) -> WeekdayDto {
    match day {
        Weekday::Monday => WeekdayDto::Monday,
        Weekday::Tuesday => WeekdayDto::Tuesday,
        Weekday::Wednesday => WeekdayDto::Wednesday,
        Weekday::Thursday => WeekdayDto::Thursday,
        Weekday::Friday => WeekdayDto::Friday,
        Weekday::Saturday => WeekdayDto::Saturday,
        Weekday::Sunday => WeekdayDto::Sunday,
    }
}

fn end_dto(end: RepeatEnd) -> RepeatEndDto {
    match end {
        RepeatEnd::Never => RepeatEndDto::Never,
        RepeatEnd::After(count) => RepeatEndDto::After { count },
        RepeatEnd::OnDate(date) => RepeatEndDto::OnDate {
            date: CivilDateDto {
                year: date.year(),
                month: date.month(),
                day: date.day(),
            },
        },
    }
}

/// Répétition présentée par le domaine.
pub(crate) fn repeat_dto(view: RepeatView) -> RepeatDto {
    match view {
        RepeatView::Never => RepeatDto::Never,
        RepeatView::Simple(repeat) => RepeatDto::Simple {
            repeat: SimpleRepeatDto {
                frequency: match repeat.frequency {
                    RepeatFrequency::Daily => RepeatFrequencyDto::Daily,
                    RepeatFrequency::Weekly => RepeatFrequencyDto::Weekly,
                    RepeatFrequency::Monthly => RepeatFrequencyDto::Monthly,
                    RepeatFrequency::Yearly => RepeatFrequencyDto::Yearly,
                },
                interval: repeat.interval,
                weekdays: repeat.weekdays.into_iter().map(weekday_dto).collect(),
                end: end_dto(repeat.end),
            },
        },
        RepeatView::Custom {
            frequency,
            interval,
            end,
        } => RepeatDto::Custom {
            frequency: frequency.map(|f| match f {
                Frequency::Secondly => RuleFrequencyDto::Secondly,
                Frequency::Minutely => RuleFrequencyDto::Minutely,
                Frequency::Hourly => RuleFrequencyDto::Hourly,
                Frequency::Daily => RuleFrequencyDto::Daily,
                Frequency::Weekly => RuleFrequencyDto::Weekly,
                Frequency::Monthly => RuleFrequencyDto::Monthly,
                Frequency::Yearly => RuleFrequencyDto::Yearly,
            }),
            interval,
            end: end_dto(end),
        },
    }
}

/// Nombre de `len` chiffres ASCII exactement.
fn digits(raw: &str, len: usize) -> Option<u32> {
    (raw.len() == len && raw.bytes().all(|b| b.is_ascii_digit()))
        .then(|| raw.parse().ok())
        .flatten()
}

/// Date `AAAA-MM-JJ`.
fn parse_date(raw: &str) -> Option<Date> {
    let mut parts = raw.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    Date::new(
        i32::try_from(digits(year, 4)?).ok()?,
        u8::try_from(digits(month, 2)?).ok()?,
        u8::try_from(digits(day, 2)?).ok()?,
    )
    .ok()
}

/// Heure murale `AAAA-MM-JJTHH:MM:SS`.
fn parse_wall(raw: &str) -> Option<DateTime> {
    let (date, time) = raw.split_once('T')?;
    let mut parts = time.split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let time = Time::new(
        u8::try_from(digits(h, 2)?).ok()?,
        u8::try_from(digits(m, 2)?).ok()?,
        u8::try_from(digits(s, 2)?).ok()?,
    )
    .ok()?;
    Some(DateTime::new(parse_date(date)?, time))
}

/// Clé d'une occurrence reçue de l'interface, relue (illisible :
/// `InvalidInput` sur l'événement).
fn key_of(dto: &EventTimeDto) -> Result<EventTime, IpcError> {
    let invalid = || IpcError::invalid(FieldDto::Event);
    Ok(match dto {
        EventTimeDto::Date { date } => EventTime::Date(parse_date(date).ok_or_else(invalid)?),
        EventTimeDto::Floating { local } => {
            EventTime::Floating(parse_wall(local).ok_or_else(invalid)?)
        }
        EventTimeDto::Utc { utc } => EventTime::Utc(parse_wall(utc).ok_or_else(invalid)?),
        EventTimeDto::Zoned { local, zone } => EventTime::Zoned {
            local: parse_wall(local).ok_or_else(invalid)?,
            zone: TimeZoneId::new(zone).map_err(|_| invalid())?,
        },
    })
}

const fn scope_of(dto: EditScopeDto) -> EditScope {
    match dto {
        EditScopeDto::This => EditScope::This,
        EditScopeDto::Following => EditScope::Following,
        EditScopeDto::All => EditScope::All,
    }
}

/// Occurrence `occurrence` de l'événement `uid` de l'agenda `calendar`,
/// pour sa fiche et le dialogue : à sa date, heures rendues dans le fuseau
/// IANA `zone` de l'utilisateur ; répétition de la série.
#[tauri::command]
#[specta::specta]
pub async fn get_calendar_occurrence(
    state: State<'_, AppState>,
    calendar: u32,
    uid: String,
    occurrence: EventTimeDto,
    zone: String,
) -> Result<CalendarEventDto, IpcError> {
    let id = calendar_id(calendar)?;
    let uid = uid_of(&uid)?;
    let key = key_of(&occurrence)?;
    let zone = user_zone(&state, &zone)?;
    let services = &state.calendar;
    let view = ReadOccurrence {
        query: &services.store,
        zones: &services.zones,
        expander: &services.expander,
    }
    .execute(id, uid, &key)
    .await
    .map_err(failure)?;
    event_dto(
        &state,
        id,
        (&view.object, view.editable),
        &view.event,
        Some(&key),
        &zone,
    )
    .await
}

/// Modifie l'occurrence choisie de l'événement `uid` de l'agenda
/// `calendar` d'après le brouillon, seule, avec les suivantes ou toute la
/// série, et la range dans l'agenda `target` (une occurrence seule reste
/// dans le sien). Les heures saisies sont celles de l'occurrence, dans le
/// fuseau `zone` de l'utilisateur. Renvoie l'événement modifié : la
/// nouvelle série pour « celui-ci et les suivants ».
#[tauri::command]
#[specta::specta]
// Arguments nommés d'une commande IPC, chacun revalidé ici.
#[allow(clippy::too_many_arguments)]
pub async fn update_calendar_occurrence(
    state: State<'_, AppState>,
    calendar: u32,
    uid: String,
    choice: OccurrenceScopeDto,
    target: u32,
    zone: String,
    draft: EventDraftDto,
    notice: Option<AttendeeNoticeDto>,
) -> Result<CalendarEventRefDto, IpcError> {
    let id = calendar_id(calendar)?;
    let target_id = calendar_id(target)?;
    let checked = uid_of(&uid)?;
    let key = key_of(&choice.occurrence)?;
    let zone = user_zone(&state, &zone)?;
    let draft = draft_of(draft)?;
    let split_uid = new_uid()?;
    let services = &state.calendar;
    let update = UpdateOccurrence {
        store: &services.store,
        zones: &services.zones,
        expander: &services.expander,
    };
    let request = OccurrenceUpdate {
        key: &key,
        scope: scope_of(choice.scope),
        target: target_id,
        draft,
        split_uid: &split_uid,
        user_zone: &zone,
    };
    let change = match organizing_event(&state, (id, checked), notice.as_ref()).await? {
        Some((organizer, texts)) => {
            let account = organizer.account;
            let (change, queued) = update
                .execute_notifying(id, checked, request, &notices(&state, organizer, texts))
                .await
                .map_err(failure)?;
            if !queued.is_empty() {
                state.mail.compose_now(account).await;
            }
            change
        }
        None => update
            .execute(id, checked, request)
            .await
            .map_err(failure)?,
    };
    state.calendar_changed(&[id, target_id]);
    Ok(match change.split {
        Some(split) => CalendarEventRefDto {
            calendar: target,
            uid: split.uid().to_owned(),
        },
        None if change_stays(choice.scope) => CalendarEventRefDto { calendar, uid },
        None => CalendarEventRefDto {
            calendar: target,
            uid,
        },
    })
}

/// Une occurrence modifiée seule reste dans son agenda.
const fn change_stays(scope: EditScopeDto) -> bool {
    matches!(scope, EditScopeDto::This)
}

/// Supprime l'occurrence choisie de l'événement `uid` de l'agenda
/// `calendar`, seule, avec les suivantes, ou toute la série.
#[tauri::command]
#[specta::specta]
pub async fn delete_calendar_occurrence(
    state: State<'_, AppState>,
    calendar: u32,
    uid: String,
    choice: OccurrenceScopeDto,
    notice: Option<AttendeeNoticeDto>,
) -> Result<(), IpcError> {
    let id = calendar_id(calendar)?;
    let uid = uid_of(&uid)?;
    let key = key_of(&choice.occurrence)?;
    let scope = scope_of(choice.scope);
    let services = &state.calendar;
    let delete = DeleteOccurrence {
        store: &services.store,
        zones: &services.zones,
        expander: &services.expander,
    };
    match organizing_event(&state, (id, uid), notice.as_ref()).await? {
        Some((organizer, texts)) => {
            let account = organizer.account;
            let queued = delete
                .execute_notifying((id, uid), &key, scope, &notices(&state, organizer, texts))
                .await
                .map_err(failure)?;
            if !queued.is_empty() {
                state.mail.compose_now(account).await;
            }
        }
        None => delete
            .execute(id, uid, &key, scope)
            .await
            .map_err(failure)?,
    }
    state.calendar_changed(&[id]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read_strictly() {
        assert!(parse_date("2026-12-09").is_some());
        assert!(parse_wall("2026-12-09T09:30:00").is_some());
        for bad in ["2026-12-9", "2026-12-09-01", "+026-12-09", "2026-02-30", ""] {
            assert!(parse_date(bad).is_none(), "{bad}");
        }
        for bad in [
            "2026-12-09T9:30:00",
            "2026-12-09T09:30",
            "2026-12-09T24:00:00",
            "2026-12-09 09:30:00",
            "2026-12-09T09:30:00:00",
        ] {
            assert!(parse_wall(bad).is_none(), "{bad}");
        }
        assert!(
            key_of(&EventTimeDto::Zoned {
                local: "2026-12-09T09:30:00".into(),
                zone: "../etc".into(),
            })
            .is_err()
        );
    }
}
