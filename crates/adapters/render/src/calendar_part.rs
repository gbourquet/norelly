//! Partie iCalendar d'une invitation reçue par mail (port
//! [`norelly_domain::ports::CalendarPartExtractor`], RFC 6047) : la
//! première partie `text/calendar` ou `application/ics`, alternative du
//! corps ou pièce jointe ; bornée.

use norelly_domain::calendar::itip::MAX_INVITATION_BYTES;
use norelly_domain::fetch_policy::MimePart;
use norelly_domain::ports::{CalendarPartExtractor, FetchedBody};

use crate::mime::{MAX_PARSE_LEN, Source, calendar_content};

/// Implémentation du port avec `mail-parser`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MimeCalendarExtractor;

impl CalendarPartExtractor for MimeCalendarExtractor {
    fn calendar_part(&self, body: &FetchedBody, _structure: Option<&MimePart>) -> Option<Vec<u8>> {
        let content = match body {
            FetchedBody::Full(raw) if raw.len() <= MAX_PARSE_LEN => {
                calendar_content(&Source::Full(raw))
            }
            FetchedBody::Full(_) => None,
            FetchedBody::Partial { header, parts } => calendar_content(&Source::Partial {
                header,
                parts: parts
                    .iter()
                    .map(|(p, b)| (p.clone(), b.as_slice()))
                    .collect(),
                deferred: Vec::new(),
            }),
        }?;
        (content.len() <= MAX_INVITATION_BYTES).then_some(content)
    }
}

#[cfg(test)]
mod tests;
