use norelly_domain::calendar::agenda::CalendarName;
use norelly_domain::calendar::codec::CalendarCodecError;
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::time::{Date, Instant};
use norelly_test_support::calendar_contracts::FakeCalendarCodec;
use norelly_test_support::calendar_store_contracts::{paris, single_event};

use super::*;

const BYTES: &[u8] = b"BEGIN:VCALENDAR";

fn event_at(uid: &str, hour: u8) -> CalendarObject {
    let day = Date::new(2025, 6, 11).unwrap_or_else(|e| panic!("{e}"));
    single_event(uid, paris(day, hour, 0))
}

fn decoded(method: Option<Method>, objects: Vec<CalendarObject>) -> DecodedCalendar {
    DecodedCalendar {
        method,
        objects,
        skipped: 0,
    }
}

fn reader(method: Option<Method>, objects: Vec<CalendarObject>) -> ReadCalendarAttachment {
    ReadCalendarAttachment {
        codec: Arc::new(FakeCalendarCodec::new(
            BYTES.to_vec(),
            decoded(method, objects),
        )),
        timeout: CALENDAR_ATTACHMENT_READ_TIMEOUT,
    }
}

#[tokio::test]
async fn a_published_file_is_read_with_what_it_offers() {
    let objects = vec![event_at("a", 9), event_at("b", 10)];
    let read = reader(Some(Method::Publish), objects.clone())
        .execute(BYTES.to_vec())
        .await;
    assert_eq!(
        read,
        Some(CalendarAttachment {
            decoded: decoded(Some(Method::Publish), objects),
            offer: AttachedCalendar::Several(2),
        })
    );
}

#[tokio::test]
async fn a_file_without_method_offers_its_event() {
    let event = event_at("billet", 9);
    let read = reader(None, vec![event.clone()])
        .execute(BYTES.to_vec())
        .await
        .map(|read| read.offer);
    let main = event
        .master()
        .cloned()
        .unwrap_or_else(|| panic!("principal"));
    assert_eq!(read, Some(AttachedCalendar::One(Box::new(main))));
}

#[tokio::test]
async fn an_invitation_offers_nothing() {
    let read = reader(Some(Method::Request), vec![event_at("a", 9)])
        .execute(BYTES.to_vec())
        .await;
    assert_eq!(read, None);
}

#[tokio::test]
async fn unreadable_content_offers_nothing() {
    let read = reader(None, vec![event_at("a", 9)])
        .execute(b"pas un agenda".to_vec())
        .await;
    assert_eq!(read, None);
}

/// Traducteur qui met `delay` à lire.
#[derive(Debug)]
struct SlowCodec {
    inner: FakeCalendarCodec,
    delay: Duration,
}

impl CalendarCodec for SlowCodec {
    fn decode(&self, bytes: &[u8]) -> Result<DecodedCalendar, CalendarCodecError> {
        std::thread::sleep(self.delay);
        self.inner.decode(bytes)
    }

    fn encode(&self, objects: &[CalendarObject]) -> Result<Vec<u8>, CalendarCodecError> {
        self.inner.encode(objects)
    }

    fn encode_calendar(
        &self,
        name: &CalendarName,
        objects: &[CalendarObject],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.inner.encode_calendar(name, objects, stamp)
    }

    fn encode_itip(
        &self,
        method: Method,
        object: &CalendarObject,
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.inner.encode_itip(method, object, stamp)
    }
}

#[tokio::test]
async fn a_reading_that_takes_too_long_offers_nothing() {
    let codec = SlowCodec {
        inner: FakeCalendarCodec::new(BYTES.to_vec(), decoded(None, vec![event_at("a", 9)])),
        delay: Duration::from_millis(300),
    };
    let slow = ReadCalendarAttachment {
        codec: Arc::new(codec),
        timeout: Duration::from_millis(20),
    };
    assert_eq!(slow.execute(BYTES.to_vec()).await, None);
    let patient = ReadCalendarAttachment {
        timeout: Duration::from_secs(5),
        ..slow
    };
    assert!(patient.execute(BYTES.to_vec()).await.is_some());
}
