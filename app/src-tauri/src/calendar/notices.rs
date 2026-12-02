//! Prévenir les participants d'une réunion que l'utilisateur organise,
//! quand il la modifie ou la supprime : le compte qui l'organise (celui
//! dont l'adresse est l'organisateur et qui a des participants à
//! prévenir, `notices::notifiable`) et les messages, mis dans sa file
//! d'envoi.
//!
//! Une demande de l'interface sur un événement que l'utilisateur
//! n'organise pas (ou sans participant) est ignorée : l'événement est
//! enregistré sans message.

use norelly_application::calendar::imip::SendItip;
use norelly_application::calendar::notices::{AttendeeNotices, NoticeTexts};
use norelly_calendar::ICalendarCodec;
use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::notices::notifiable;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::compose::draft::Recipient;
use norelly_domain::ports::{AccountRepository, CalendarQuery};
use norelly_render::compose::MimeComposer;
use norelly_sqlite::compose::SqliteComposeStore;

use crate::ipc::{AttendeeNoticeDto, IpcError};
use crate::state::AppState;

/// Traducteur iCalendar des messages envoyés, celui de l'assemblage
/// (`state::calendar_codec`).
static CODEC: ICalendarCodec = ICalendarCodec;

/// Messages aux participants tels que l'application les envoie.
pub(super) type AppNotices<'a> =
    AttendeeNotices<'a, ICalendarCodec, MimeComposer, SqliteComposeStore>;

/// Le compte qui organise une réunion, et son identité d'expéditeur.
#[derive(Debug, Clone)]
pub(super) struct Organizing {
    pub account: AccountId,
    pub from: Recipient,
}

/// Le compte de l'utilisateur qui organise `object`, s'il y a des
/// participants à prévenir ; `None` sinon.
pub(super) async fn organizing(
    state: &AppState,
    object: &CalendarObject,
) -> Result<Option<Organizing>, IpcError> {
    let accounts = state.accounts.list().await.map_err(IpcError::storage)?;
    Ok(accounts
        .iter()
        .find(|a| notifiable(object, std::slice::from_ref(a.address())))
        .map(|a| Organizing {
            account: a.id(),
            from: Recipient::new(a.display_name().as_str(), a.address().clone()),
        }))
}

/// Comme [`organizing`], pour l'événement `uid` de l'agenda `calendar`
/// quand l'interface demande de prévenir (`notice`) ; `None` sans
/// demande, sans événement, ou sans participant à prévenir.
pub(super) async fn organizing_event<'a>(
    state: &AppState,
    (calendar, uid): (CalendarId, &str),
    notice: Option<&'a AttendeeNoticeDto>,
) -> Result<Option<(Organizing, &'a AttendeeNoticeDto)>, IpcError> {
    let Some(texts) = notice else {
        return Ok(None);
    };
    let Some(object) = state
        .calendar
        .store
        .object(calendar, uid)
        .await
        .map_err(IpcError::storage)?
    else {
        return Ok(None);
    };
    Ok(organizing(state, &object).await?.map(|o| (o, texts)))
}

/// Messages envoyés par le compte `organizing`, de textes `texts`.
pub(super) fn notices<'a>(
    state: &'a AppState,
    organizing: Organizing,
    texts: &'a AttendeeNoticeDto,
) -> AppNotices<'a> {
    AttendeeNotices {
        sender: SendItip {
            codec: &CODEC,
            composer: &MimeComposer,
            outbox: &state.mail.compose,
        },
        account: organizing.account,
        from: organizing.from,
        update: NoticeTexts {
            subject: &texts.update_subject,
            text: &texts.update_text,
        },
        cancel: NoticeTexts {
            subject: &texts.cancel_subject,
            text: &texts.cancel_text,
        },
        now: unix_now(),
    }
}

/// Secondes Unix.
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
