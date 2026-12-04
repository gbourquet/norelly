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
        tasks: Default::default(),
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

    fn encode_resource(
        &self,
        object: &CalendarObject,
        stamp: Instant,
        agent: norelly_domain::calendar::remote::ScheduleAgent,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.inner.encode_resource(object, stamp, agent)
    }

    fn encode_task(
        &self,
        task: &norelly_domain::tasks::task::Task,
        stamp: Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode_task(task, stamp)
    }

    fn encode_task_list(
        &self,
        name: &norelly_domain::tasks::list::TaskListName,
        tasks: &[norelly_domain::tasks::task::Task],
        stamp: Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode_task_list(name, tasks, stamp)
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

/// Lit les `MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE` premières parties de
/// `message_raw`, puis une partie de `CALENDAR_ATTACHMENT_CACHE` autres
/// messages : celles de `message_raw` ne sont plus dans le cache.
async fn fill_then_evict(
    reader: &CalendarAttachmentReader,
    message_raw: i64,
    fetches: &AtomicUsize,
) {
    for n in 0..MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE {
        let read = reader
            .read(
                message(message_raw),
                &part(&(n + 2).to_string()),
                fetched(fetches),
            )
            .await;
        assert!(matches!(read, Ok(Some(_))), "{read:?}");
    }
    for other in 0..CALENDAR_ATTACHMENT_CACHE {
        let raw = message_raw + 1000 + i64::try_from(other).unwrap_or_else(|e| panic!("{e}"));
        let read = reader
            .read(message(raw), &part("2"), fetched(fetches))
            .await;
        assert!(matches!(read, Ok(Some(_))), "{read:?}");
    }
}

#[tokio::test]
async fn the_quota_of_a_message_outlives_its_cache_entries() {
    // Lire d'autres messages évince celui-ci du cache sans rouvrir son
    // quota : la partie suivante du message reste refusée, sans lecture.
    let (codec, _) = SlowCodec::new(Duration::ZERO);
    let reader = CalendarAttachmentReader::new(Arc::new(codec), CALENDAR_ATTACHMENT_READ_TIMEOUT);
    let fetches = AtomicUsize::new(0);
    fill_then_evict(&reader, 1, &fetches).await;
    let before = fetches.load(Ordering::SeqCst);
    let beyond = reader
        .read(message(1), &part("99"), fetched(&fetches))
        .await;
    assert_eq!(beyond, Ok(None));
    assert_eq!(
        fetches.load(Ordering::SeqCst),
        before,
        "partie au-delà non lue"
    );
}

#[tokio::test]
async fn a_counted_part_evicted_from_the_cache_is_read_again() {
    // Une partie déjà comptée, sortie du cache, se relit (rouvrir le
    // message garde ses propositions) sans compter deux fois.
    let (codec, _) = SlowCodec::new(Duration::ZERO);
    let reader = CalendarAttachmentReader::new(Arc::new(codec), CALENDAR_ATTACHMENT_READ_TIMEOUT);
    let fetches = AtomicUsize::new(0);
    fill_then_evict(&reader, 1, &fetches).await;
    for n in 0..MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE {
        let again = reader
            .read(message(1), &part(&(n + 2).to_string()), fetched(&fetches))
            .await;
        assert!(matches!(again, Ok(Some(_))), "{again:?}");
    }
    let beyond = reader
        .read(message(1), &part("99"), fetched(&fetches))
        .await;
    assert_eq!(beyond, Ok(None));
}

#[tokio::test]
async fn concurrent_reads_of_one_message_respect_the_quota() {
    // Ouvertures simultanées : chaque partie est comptée avant sa lecture.
    let (codec, decodes) = SlowCodec::new(Duration::from_millis(5));
    let reader = Arc::new(CalendarAttachmentReader::new(
        Arc::new(codec),
        CALENDAR_ATTACHMENT_READ_TIMEOUT,
    ));
    let fetches = Arc::new(AtomicUsize::new(0));
    let mut reads = tokio::task::JoinSet::new();
    for n in 0..MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE + 3 {
        let reader = Arc::clone(&reader);
        let fetches = Arc::clone(&fetches);
        reads.spawn(async move {
            let fetch = async move { fetched(&fetches).await };
            reader
                .read(message(1), &part(&(n + 2).to_string()), fetch)
                .await
        });
    }
    let mut offered = 0;
    while let Some(read) = reads.join_next().await {
        if matches!(read, Ok(Ok(Some(_)))) {
            offered += 1;
        }
    }
    assert_eq!(offered, MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE);
    assert_eq!(
        fetches.load(Ordering::SeqCst),
        MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE
    );
    assert_eq!(
        decodes.load(Ordering::SeqCst),
        MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE
    );
}

#[tokio::test]
async fn a_failed_fetch_keeps_its_part_readable() {
    // Un échec de lecture de la partie n'est pas gardé : la même partie
    // se relit ensuite.
    let (codec, _) = SlowCodec::new(Duration::ZERO);
    let reader = CalendarAttachmentReader::new(Arc::new(codec), CALENDAR_ATTACHMENT_READ_TIMEOUT);
    let failed = reader
        .read(message(1), &part("2"), async {
            Err::<Option<AttachmentContent>, ()>(())
        })
        .await;
    assert_eq!(failed, Err(()));
    let fetches = AtomicUsize::new(0);
    let again = reader.read(message(1), &part("2"), fetched(&fetches)).await;
    assert!(matches!(again, Ok(Some(_))), "{again:?}");
}

#[tokio::test]
async fn the_quotas_kept_in_memory_are_bounded() {
    // Chaque message lu ne laisse qu'une entrée bornée, et au plus
    // CALENDAR_ATTACHMENT_QUOTA_MESSAGES messages sont comptés ; le
    // message relu le plus récemment garde son compte.
    let (codec, _) = SlowCodec::new(Duration::ZERO);
    let reader = CalendarAttachmentReader::new(Arc::new(codec), CALENDAR_ATTACHMENT_READ_TIMEOUT);
    let fetches = AtomicUsize::new(0);
    fill_then_evict(&reader, 1, &fetches).await;
    for raw in 0..CALENDAR_ATTACHMENT_QUOTA_MESSAGES {
        let raw = 5000 + i64::try_from(raw).unwrap_or_else(|e| panic!("{e}"));
        let _ = reader
            .read(message(raw), &part("2"), fetched(&fetches))
            .await;
        if raw == 5000 + 10 {
            // Message 1 rouvert : son compte repasse en fin de file.
            let _ = reader.read(message(1), &part("2"), fetched(&fetches)).await;
        }
    }
    {
        let memory = reader.memory();
        assert_eq!(memory.quota.len(), CALENDAR_ATTACHMENT_QUOTA_MESSAGES);
        assert!(
            memory
                .quota
                .iter()
                .all(|c| c.parts.len() <= MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE)
        );
        assert!(memory.cache.len() <= CALENDAR_ATTACHMENT_CACHE);
    }
    let beyond = reader
        .read(message(1), &part("99"), fetched(&fetches))
        .await;
    assert_eq!(beyond, Ok(None), "quota du message rouvert gardé");
}
