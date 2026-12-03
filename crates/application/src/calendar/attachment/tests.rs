use std::sync::atomic::{AtomicUsize, Ordering};

use norelly_domain::calendar::agenda::CalendarName;
use norelly_domain::calendar::attachment::MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE;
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

fn reader(method: Option<Method>, objects: Vec<CalendarObject>) -> CalendarAttachmentReader {
    CalendarAttachmentReader::new(
        Arc::new(FakeCalendarCodec::new(
            BYTES.to_vec(),
            decoded(method, objects),
        )),
        CALENDAR_ATTACHMENT_READ_TIMEOUT,
    )
}

#[tokio::test]
async fn a_published_file_is_read_with_what_it_offers() {
    let objects = vec![event_at("a", 9), event_at("b", 10)];
    let read = reader(Some(Method::Publish), objects.clone())
        .decode(BYTES.to_vec())
        .await;
    assert_eq!(
        read,
        Some(CalendarAttachment {
            name: None,
            decoded: decoded(Some(Method::Publish), objects),
            offer: AttachedCalendar::Several(2),
        })
    );
}

#[tokio::test]
async fn a_file_without_method_offers_its_event() {
    let event = event_at("billet", 9);
    let read = reader(None, vec![event.clone()])
        .decode(BYTES.to_vec())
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
        .decode(BYTES.to_vec())
        .await;
    assert_eq!(read, None);
}

#[tokio::test]
async fn unreadable_content_offers_nothing() {
    let read = reader(None, vec![event_at("a", 9)])
        .decode(b"pas un agenda".to_vec())
        .await;
    assert_eq!(read, None);
}

/// Traducteur qui met `delay` à lire, et compte ses lectures.
#[derive(Debug)]
struct SlowCodec {
    inner: FakeCalendarCodec,
    delay: Duration,
    decodes: Arc<AtomicUsize>,
}

impl SlowCodec {
    fn new(delay: Duration) -> (Self, Arc<AtomicUsize>) {
        let decodes = Arc::new(AtomicUsize::new(0));
        let codec = Self {
            inner: FakeCalendarCodec::new(BYTES.to_vec(), decoded(None, vec![event_at("a", 9)])),
            delay,
            decodes: Arc::clone(&decodes),
        };
        (codec, decodes)
    }
}

impl CalendarCodec for SlowCodec {
    fn decode(&self, bytes: &[u8]) -> Result<DecodedCalendar, CalendarCodecError> {
        self.decodes.fetch_add(1, Ordering::SeqCst);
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
    let (codec, _) = SlowCodec::new(Duration::from_millis(300));
    let slow = CalendarAttachmentReader::new(Arc::new(codec), Duration::from_millis(20));
    assert_eq!(slow.decode(BYTES.to_vec()).await, None);
    let (codec, _) = SlowCodec::new(Duration::from_millis(300));
    let patient = CalendarAttachmentReader::new(Arc::new(codec), Duration::from_secs(5));
    assert!(patient.decode(BYTES.to_vec()).await.is_some());
}

#[tokio::test]
async fn a_reading_stuck_past_the_timeout_lets_no_other_start() {
    let (codec, decodes) = SlowCodec::new(Duration::from_millis(600));
    let reader = CalendarAttachmentReader::new(Arc::new(codec), Duration::from_millis(30));
    assert_eq!(reader.decode(BYTES.to_vec()).await, None);
    for _ in 0..3 {
        assert_eq!(reader.decode(BYTES.to_vec()).await, None);
    }
    assert_eq!(
        decodes.load(Ordering::SeqCst),
        1,
        "aucune lecture empilée derrière celle qui dépasse le délai"
    );
}

fn message(raw: i64) -> MessageId {
    MessageId::new(raw).unwrap_or_else(|| panic!("message"))
}

fn part(raw: &str) -> PartPath {
    PartPath::parse(raw).unwrap_or_else(|| panic!("partie"))
}

/// Lecture d'une partie qui compte ses appels.
async fn fetched(count: &AtomicUsize) -> Result<Option<AttachmentContent>, ()> {
    count.fetch_add(1, Ordering::SeqCst);
    Ok(Some(AttachmentContent {
        name: Some("billet.ics".to_owned()),
        bytes: BYTES.to_vec(),
    }))
}

#[tokio::test]
async fn a_part_is_read_once_then_served_from_the_cache() {
    let (codec, decodes) = SlowCodec::new(Duration::ZERO);
    let reader = CalendarAttachmentReader::new(Arc::new(codec), CALENDAR_ATTACHMENT_READ_TIMEOUT);
    let fetches = AtomicUsize::new(0);
    let first = reader.read(message(1), &part("2"), fetched(&fetches)).await;
    let again = reader.read(message(1), &part("2"), fetched(&fetches)).await;
    assert!(matches!(first, Ok(Some(_))), "{first:?}");
    assert_eq!(first, again);
    assert_eq!(fetches.load(Ordering::SeqCst), 1, "partie lue une fois");
    assert_eq!(decodes.load(Ordering::SeqCst), 1, "décodée une fois");
}

#[tokio::test]
async fn only_a_few_calendar_parts_of_a_message_are_read() {
    let (codec, decodes) = SlowCodec::new(Duration::ZERO);
    let reader = CalendarAttachmentReader::new(Arc::new(codec), CALENDAR_ATTACHMENT_READ_TIMEOUT);
    let fetches = AtomicUsize::new(0);
    for n in 0..MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE {
        let read = reader
            .read(message(1), &part(&(n + 2).to_string()), fetched(&fetches))
            .await;
        assert!(matches!(read, Ok(Some(_))), "{read:?}");
    }
    let beyond = reader
        .read(message(1), &part("99"), fetched(&fetches))
        .await;
    assert_eq!(beyond, Ok(None));
    assert_eq!(
        fetches.load(Ordering::SeqCst),
        MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE
    );
    assert_eq!(
        decodes.load(Ordering::SeqCst),
        MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE
    );
    // Un autre message reste lu.
    let other = reader.read(message(2), &part("2"), fetched(&fetches)).await;
    assert!(matches!(other, Ok(Some(_))), "{other:?}");
}
