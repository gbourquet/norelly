//! Invitations reçues par mail (iTIP, iMIP) : carte d'une invitation en
//! tête du message qui la porte ([`message_invitation`]) et application
//! des invitations reçues à l'agenda après chaque synchronisation
//! ([`apply_received`]).
//!
//! Le message et le fuseau reçus de l'interface sont revalidés
//! (`MessageId::new`, `TimeZoneId::new` et le port des fuseaux) ; la
//! vérification de l'organisateur est décidée par le domaine
//! (`check_organizer`) ; les textes de l'invitation sont nettoyés par le
//! traducteur et affichés échappés par l'interface.

use std::sync::Arc;

use norelly_application::account_actor::unix_now;
use norelly_application::calendar::counter::{AnswerCounter, CounterFailure};
use norelly_application::calendar::imip::{ItipSendFailure, SendItip};
use norelly_application::calendar::invitations::{
    ApplyReceivedInvitations, InvitationCard, ReadMessageInvitation,
};
use norelly_domain::account::Account;
use norelly_domain::calendar::counter::{CounterError, CounterState};
use norelly_domain::calendar::event::{EventEnd, EventTime};
use norelly_domain::calendar::imip::ItipMailError;
use norelly_domain::calendar::itip::updates::{EventChange, InvitationReview, Proposal, Standing};
use norelly_domain::calendar::itip::{
    Attendee, AttendeeRole, EventStatus, Method, Organizer, OrganizerCheck, PartStat, same_address,
};
use norelly_domain::calendar::time::{Instant, SECONDS_PER_DAY, TimeZoneId};
use norelly_domain::ports::{AccountRepository, InvitationStore, MessageId, TimeZones};
use norelly_render::compose::MimeComposer;
use norelly_sqlite::calendar::SqliteCalendarStore;
use norelly_sqlite::mail::SqliteMailStore;
use tauri::State;

use super::events::user_zone;
use crate::ipc::{
    AttendeeRoleDto, CalendarEventRefDto, CounterDto, CounterStateDto, ErrorCodeDto,
    EventStatusDto, FieldDto, InvitationChangeDto, InvitationConflictDto, InvitationDto,
    InvitationProposalDto, InvitationReviewDto, InvitationStandingDto, IpcError, ItipMethodDto,
    OrganizerCheckDto, PartStatDto, ParticipantDto, id32,
};
use crate::state::AppState;

/// Applique à l'agenda du compte les invitations reçues pas encore
/// appliquées ; renvoie le nombre d'événements ajoutés (0 en cas
/// d'échec, journalisé).
pub async fn apply_received(
    mail: &SqliteMailStore,
    calendars: &SqliteCalendarStore,
    account: &Account,
) -> usize {
    let applied = ApplyReceivedInvitations {
        invitations: mail,
        calendars,
        codec: Arc::new(crate::state::calendar_codec()),
    }
    .execute(account.id(), std::slice::from_ref(account.address()))
    .await;
    match applied {
        Ok(added) => added,
        Err(e) => {
            tracing::warn!(account = %account.id(), error = %e, "invitations non appliquées");
            0
        }
    }
}

/// Carte de l'invitation portée par le message `message`, heures dans le
/// fuseau `zone` de l'utilisateur ; `None` s'il n'en porte pas.
#[tauri::command]
#[specta::specta]
pub async fn message_invitation(
    state: State<'_, AppState>,
    message: u32,
    zone: String,
) -> Result<Option<InvitationDto>, IpcError> {
    let message =
        MessageId::new(i64::from(message)).ok_or_else(|| IpcError::invalid(FieldDto::Message))?;
    let zone = user_zone(&state, &zone)?;
    let card = ReadMessageInvitation {
        invitations: &*state.mail.store,
        accounts: &state.accounts,
        query: &state.calendar.store,
        expander: &state.calendar.expander,
        codec: Arc::new(crate::state::calendar_codec()),
    }
    .execute(message, &zone)
    .await
    .map_err(IpcError::storage)?;
    let own = match &card {
        Some(card) => state
            .accounts
            .get(card.account)
            .await
            .map_err(IpcError::storage)?
            .map(|account| account.address().clone()),
        None => None,
    };
    card.map(|card| invitation_dto(&card, own.as_ref(), &zone, &state.calendar.zones))
        .transpose()
}

/// Accepte la proposition d'horaire portée par le message `message` : la
/// réunion prend l'horaire proposé et tous les participants reçoivent la
/// mise à jour, de sujet `subject` et de texte lisible `text` (écrits par
/// l'interface, ADR-011).
#[tauri::command]
#[specta::specta]
pub async fn accept_counter(
    state: State<'_, AppState>,
    message: u32,
    subject: String,
    text: String,
) -> Result<(), IpcError> {
    answer_counter(&state, message, true, &subject, &text).await
}

/// Refuse la proposition d'horaire portée par le message `message` : le
/// participant reçoit le refus (sujet `subject`, texte `text`).
#[tauri::command]
#[specta::specta]
pub async fn decline_counter(
    state: State<'_, AppState>,
    message: u32,
    subject: String,
    text: String,
) -> Result<(), IpcError> {
    answer_counter(&state, message, false, &subject, &text).await
}

/// Accepte (`accept`) ou refuse la proposition du message `message`, puis
/// réveille l'envoi du compte.
async fn answer_counter(
    state: &AppState,
    message: u32,
    accept: bool,
    subject: &str,
    text: &str,
) -> Result<(), IpcError> {
    let message =
        MessageId::new(i64::from(message)).ok_or_else(|| IpcError::invalid(FieldDto::Message))?;
    let codec = crate::state::calendar_codec();
    let answer = AnswerCounter {
        invitations: &*state.mail.store,
        accounts: &state.accounts,
        calendars: &state.calendar.store,
        zones: &state.calendar.zones,
        codec: Arc::new(crate::state::calendar_codec()),
        sender: SendItip {
            codec: &codec,
            composer: &MimeComposer,
            outbox: &*state.mail.compose,
        },
    };
    let now = unix_now();
    let answered = if accept {
        answer.accept(message, subject, text, now).await
    } else {
        answer.decline(message, subject, text, now).await
    };
    answered.map_err(counter_failure)?;
    if let Some(item) = state
        .mail
        .store
        .message_invitation(message)
        .await
        .map_err(IpcError::storage)?
    {
        state.mail.compose_now(item.account).await;
    }
    Ok(())
}

/// Échec du traitement d'une proposition en code.
fn counter_failure(e: CounterFailure) -> IpcError {
    match e {
        // Une proposition écartée (participant inconnu, réunion absente ou
        // organisée par quelqu'un d'autre) n'a pas de carte.
        CounterFailure::NotFound | CounterFailure::Refused(_) => {
            IpcError::not_found(FieldDto::Message)
        }
        CounterFailure::Counter(CounterError::NotPending) => {
            IpcError::new(ErrorCodeDto::CounterNotPending)
        }
        CounterFailure::Counter(CounterError::Event(_)) => IpcError::invalid(FieldDto::EventTimes),
        CounterFailure::Send(ItipSendFailure::Mail(ItipMailError::InvalidSubject)) => {
            IpcError::new(ErrorCodeDto::InvalidSubject)
        }
        CounterFailure::Send(ItipSendFailure::Mail(ItipMailError::BodyTooLarge)) => {
            IpcError::new(ErrorCodeDto::BodyTooLarge)
        }
        CounterFailure::Send(ItipSendFailure::Store(e)) => IpcError::storage(e),
        CounterFailure::Send(e) => IpcError::internal(e),
        CounterFailure::Store(e) => IpcError::storage(e),
    }
}

const fn counter_state_dto(state: CounterState) -> CounterStateDto {
    match state {
        CounterState::Pending => CounterStateDto::Pending,
        CounterState::Accepted => CounterStateDto::Accepted,
        CounterState::Declined => CounterStateDto::Declined,
        CounterState::Outdated => CounterStateDto::Outdated,
        CounterState::Unsupported => CounterStateDto::Unsupported,
    }
}

pub(crate) const fn method_dto(method: Method) -> ItipMethodDto {
    match method {
        Method::Publish => ItipMethodDto::Publish,
        Method::Request => ItipMethodDto::Request,
        Method::Reply => ItipMethodDto::Reply,
        Method::Add => ItipMethodDto::Add,
        Method::Cancel => ItipMethodDto::Cancel,
        Method::Refresh => ItipMethodDto::Refresh,
        Method::Counter => ItipMethodDto::Counter,
        Method::DeclineCounter => ItipMethodDto::DeclineCounter,
    }
}

pub(crate) const fn partstat_dto(partstat: PartStat) -> PartStatDto {
    match partstat {
        PartStat::NeedsAction => PartStatDto::NeedsAction,
        PartStat::Accepted => PartStatDto::Accepted,
        PartStat::Declined => PartStatDto::Declined,
        PartStat::Tentative => PartStatDto::Tentative,
        PartStat::Delegated => PartStatDto::Delegated,
    }
}

const fn role_dto(role: AttendeeRole) -> AttendeeRoleDto {
    match role {
        AttendeeRole::Chair => AttendeeRoleDto::Chair,
        AttendeeRole::Required => AttendeeRoleDto::Required,
        AttendeeRole::Optional => AttendeeRoleDto::Optional,
        AttendeeRole::NonParticipant => AttendeeRoleDto::NonParticipant,
    }
}

const fn status_dto(status: EventStatus) -> EventStatusDto {
    match status {
        EventStatus::Tentative => EventStatusDto::Tentative,
        EventStatus::Confirmed => EventStatusDto::Confirmed,
        EventStatus::Cancelled => EventStatusDto::Cancelled,
    }
}

const fn check_dto(check: OrganizerCheck) -> OrganizerCheckDto {
    match check {
        OrganizerCheck::Authenticated => OrganizerCheckDto::Authenticated,
        OrganizerCheck::Unverified => OrganizerCheckDto::Unverified,
        OrganizerCheck::Mismatch => OrganizerCheckDto::Mismatch,
        OrganizerCheck::Forged => OrganizerCheckDto::Forged,
    }
}

fn is_self(
    address: &norelly_domain::address::EmailAddress,
    own: Option<&norelly_domain::address::EmailAddress>,
) -> bool {
    own.is_some_and(|own| same_address(address, own))
}

fn organizer_dto(
    organizer: &Organizer,
    own: Option<&norelly_domain::address::EmailAddress>,
) -> ParticipantDto {
    ParticipantDto {
        name: organizer.name.clone(),
        address: organizer.address.to_string(),
        role: AttendeeRoleDto::Chair,
        partstat: PartStatDto::Accepted,
        is_self: is_self(&organizer.address, own),
    }
}

fn attendee_dto(
    attendee: &Attendee,
    own: Option<&norelly_domain::address::EmailAddress>,
) -> ParticipantDto {
    ParticipantDto {
        name: attendee.name.clone(),
        address: attendee.address.to_string(),
        role: role_dto(attendee.role),
        partstat: partstat_dto(attendee.partstat),
        is_self: is_self(&attendee.address, own),
    }
}

/// Carte pour l'interface, heures murales dans le fuseau `zone`.
pub(crate) fn invitation_dto(
    card: &InvitationCard,
    own: Option<&norelly_domain::address::EmailAddress>,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<InvitationDto, IpcError> {
    let local = |instant: Instant| {
        zones
            .to_local(zone, instant)
            .ok()
            .map(|time| time.local.to_string())
    };
    let main = card
        .message
        .main_event()
        .ok_or_else(|| IpcError::internal("invitation sans événement"))?;
    let input = main.input();
    let pending = card.in_calendar.as_ref().is_some_and(|entry| {
        entry
            .object
            .master()
            .or_else(|| entry.object.overrides().first())
            .is_some_and(norelly_domain::calendar::event::Event::is_pending_invitation)
    });
    Ok(InvitationDto {
        method: method_dto(card.message.method()),
        uid: card.message.uid().to_owned(),
        title: input.title.clone(),
        location: input.location.clone(),
        start: card.slot.and_then(|slot| local(slot.start)),
        end: card.slot.and_then(|slot| local(slot.end)),
        all_day: main.is_all_day(),
        recurring: main.is_recurring(),
        status: input.status.map(status_dto),
        organizer: input.organizer.as_ref().map(|o| organizer_dto(o, own)),
        attendees: input
            .attendees
            .iter()
            .map(|a| {
                let mut dto = attendee_dto(a, own);
                // L'utilisateur, avec la réponse enregistrée dans l'agenda.
                if let Some(recorded) = card
                    .own
                    .as_ref()
                    .filter(|o| same_address(&o.address, &a.address))
                {
                    dto.partstat = partstat_dto(recorded.partstat);
                }
                dto
            })
            .collect(),
        respondable: norelly_domain::calendar::reply::can_respond(
            card.message.method(),
            card.message.object(),
            own.map(std::slice::from_ref).unwrap_or_default(),
        ),
        organizer_check: check_dto(card.organizer),
        own: card.own.as_ref().map(|a| partstat_dto(a.partstat)),
        in_calendar: card
            .in_calendar
            .as_ref()
            .map(|entry| {
                Ok::<_, IpcError>(CalendarEventRefDto {
                    calendar: id32(entry.calendar.get())?,
                    uid: entry.object.uid().to_owned(),
                })
            })
            .transpose()?,
        pending,
        counter: card.counter.as_ref().map(|view| CounterDto {
            proposer: attendee_dto(&view.counter.proposer, own),
            authenticated: view.counter.authenticated,
            current_start: view.current.and_then(|slot| local(slot.start)),
            current_end: view.current.and_then(|slot| local(slot.end)),
            comment: view.counter.comment.clone(),
            state: counter_state_dto(view.counter.state),
        }),
        conflicts: card
            .conflicts
            .iter()
            .filter_map(|conflict| {
                let (Some(start), Some(end)) =
                    (local(conflict.slot.start), local(conflict.slot.end))
                else {
                    return None;
                };
                Some(
                    id32(conflict.entry.calendar.get()).map(|calendar| InvitationConflictDto {
                        calendar,
                        uid: conflict.entry.object.uid().to_owned(),
                        title: conflict.title.clone(),
                        start,
                        end,
                    }),
                )
            })
            .collect::<Result<_, _>>()?,
        review: review_dto(&card.review, zone, zones),
    })
}

/// Lecture de l'invitation pour l'interface, heures murales dans le
/// fuseau `zone`.
fn review_dto(
    review: &InvitationReview,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> InvitationReviewDto {
    let local = |instant: Option<Instant>| {
        instant
            .and_then(|instant| zones.to_local(zone, instant).ok())
            .map(|time| time.local.to_string())
    };
    let change = |change: &EventChange| match change {
        EventChange::Title { previous } => InvitationChangeDto::Title {
            previous: previous.clone(),
        },
        EventChange::Time {
            previous_start,
            previous_end,
        } => {
            let start = previous_start.instant(zone, zones).ok();
            let end = match previous_end {
                Some(EventEnd::At(end)) => end.instant(zone, zones).ok(),
                Some(EventEnd::Duration(duration)) => start.and_then(|s| {
                    s.checked_add(
                        i64::from(duration.days()) * SECONDS_PER_DAY
                            + i64::from(duration.seconds()),
                    )
                }),
                None => None,
            };
            InvitationChangeDto::Time {
                previous_start: local(start),
                previous_end: local(end),
                all_day: matches!(previous_start, EventTime::Date(_)),
            }
        }
        EventChange::Repeat => InvitationChangeDto::Repeat,
        EventChange::Location { previous } => InvitationChangeDto::Location {
            previous: previous.clone(),
        },
        EventChange::Description => InvitationChangeDto::Description,
        EventChange::Conference { previous } => InvitationChangeDto::Conference {
            previous: previous.clone(),
        },
    };
    InvitationReviewDto {
        standing: match review.standing {
            Standing::Absent => InvitationStandingDto::Absent,
            Standing::Current => InvitationStandingDto::Current,
            Standing::NotApplied => InvitationStandingDto::NotApplied,
            Standing::Outdated => InvitationStandingDto::Outdated,
        },
        proposal: match review.proposal {
            Proposal::Nothing => InvitationProposalDto::Nothing,
            Proposal::AddToCalendar => InvitationProposalDto::AddToCalendar,
            Proposal::RemoveFromCalendar => InvitationProposalDto::RemoveFromCalendar,
        },
        is_update: review.is_update,
        changes: review.changes.iter().map(change).collect(),
    }
}

#[cfg(test)]
mod tests;
