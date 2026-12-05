use super::*;
use crate::calendar::event::tests::{day, paris, wall};
use crate::calendar::event::{Event, EventInput};
use crate::calendar::mail_link::MailLink;

fn url(raw: &str) -> DavUrl {
    DavUrl::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn href(raw: &str) -> Href {
    Href::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn etag(raw: &str) -> ETag {
    ETag::parse(raw).unwrap_or_else(|| panic!("ETag {raw}"))
}

fn host(raw: &str) -> Host {
    Host::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn account() -> AccountId {
    AccountId::new(3).unwrap_or_else(|e| panic!("{e}"))
}

fn event(uid: &str, title: &str) -> Event {
    let mut input = EventInput::new(uid, paris(wall(day(2026, 3, 2), 9, 0)));
    input.title = title.into();
    Event::from_stored(input).unwrap_or_else(|e| panic!("{e}"))
}

fn object(uid: &str, title: &str) -> CalendarObject {
    CalendarObject::single(event(uid, title)).unwrap_or_else(|e| panic!("{e}"))
}

fn local(uid: &str, title: &str, revision: i64, modified_at: i64) -> LocalObject {
    LocalObject {
        object: object(uid, title),
        revision,
        modified_at,
    }
}

fn resource(path: &str, tag: &str) -> RemoteResource {
    RemoteResource {
        href: href(path),
        etag: etag(tag),
    }
}

fn fetched(
    path: &str,
    tag: &str,
    uid: &str,
    title: &str,
    modified: Option<i64>,
) -> FetchedResource {
    FetchedResource {
        entry: resource(path, tag),
        object: Some(object(uid, title)),
        last_modified: modified,
        foreign_part: false,
    }
}

fn link(path: &str, tag: &str, uid: &str, state: ResourceState, revision: i64) -> ResourceLink {
    ResourceLink {
        href: href(path),
        etag: etag(tag),
        uid: Some(uid.into()),
        state,
        synced_revision: revision,
    }
}

fn kinds(actions: &[CalendarSyncAction]) -> Vec<&'static str> {
    actions.iter().map(CalendarSyncAction::kind).collect()
}

const NOW: i64 = 1_800_000_000;
const CAL: &str = "https://dav.example.com/cal/home/";

// ---------------------------------------------------------------------------
// Service, fournisseurs, origine du secret
// ---------------------------------------------------------------------------

#[test]
fn service_codes_round_trip() {
    assert_eq!(RemoteService::CalDav.as_str(), "caldav");
    assert_eq!(RemoteService::parse("caldav"), Some(RemoteService::CalDav));
    assert_eq!(RemoteService::parse("google"), None);
}

#[test]
fn provider_found_by_mail_domain() {
    let icloud = Provider::for_domain(&host("me.com")).and_then(Provider::server);
    assert_eq!(icloud, Some(url("https://caldav.icloud.com/")));
    let fastmail = Provider::for_domain(&host("fastmail.com")).and_then(Provider::server);
    assert_eq!(fastmail, Some(url("https://caldav.fastmail.com/")));
    assert!(Provider::for_domain(&host("example.com")).is_none());
}

#[test]
fn icloud_numbered_hosts_may_receive_the_secret() {
    let origin = SecretOrigin::of(&url("https://caldav.icloud.com/123/principal/"));
    assert!(origin.allows(&url("https://p12-caldav.icloud.com/123/calendars/")));
    assert!(origin.allows(&url("https://caldav.icloud.com/x/")));
    for refused in [
        "https://p-caldav.icloud.com/",
        "https://p12x-caldav.icloud.com/",
        "https://p12-caldav.icloud.com:8443/",
        "https://evil.icloud.com/",
        "https://p12-caldav.icloud.com.evil.example/",
    ] {
        assert!(!origin.allows(&url(refused)), "{refused}");
    }
}

#[test]
fn other_servers_have_no_exception() {
    let origin = SecretOrigin::of(&url("https://dav.example.com/dav/"));
    assert!(origin.allows(&url("https://dav.example.com/other/")));
    assert!(!origin.allows(&url("https://www.example.com/dav/")));
    assert!(!origin.allows(&url("https://dav.example.com:8443/dav/")));
    // Pas d'exception d'iCloud pour un serveur quelconque.
    assert!(!origin.allows(&url("https://p12-caldav.icloud.com/")));
}

#[test]
fn cited_addresses_are_revalidated() {
    let origin = SecretOrigin::of(&url("https://caldav.icloud.com/"));
    let base = url("https://caldav.icloud.com/123/principal/");
    assert_eq!(
        origin.cite(&base, "https://p05-caldav.icloud.com/123/calendars/"),
        Some(url("https://p05-caldav.icloud.com/123/calendars/"))
    );
    assert_eq!(
        origin.cite(&base, "../calendars/"),
        None,
        "chemin avec .. refusé"
    );
    assert_eq!(
        origin.cite(&base, "/123/calendars/"),
        Some(url("https://caldav.icloud.com/123/calendars/"))
    );
    assert_eq!(origin.cite(&base, "https://attacker.example/x/"), None);
    assert_eq!(origin.cite(&base, "http://caldav.icloud.com/x/"), None);
    // Une adresse de base hors des hôtes autorisés ne cite rien.
    assert_eq!(origin.cite(&url("https://other.example/"), "/x/"), None);
}

// ---------------------------------------------------------------------------
// Découverte
// ---------------------------------------------------------------------------

#[test]
fn proposal_uses_provider_server_or_domain() {
    let me = EmailAddress::parse("jean@me.com").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        link_proposal(&me),
        LinkProposal {
            server: "https://caldav.icloud.com/".into(),
            username: "jean@me.com".into(),
        }
    );
    let other = EmailAddress::parse("ana@example.org").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(link_proposal(&other).server, "example.org");
}

#[test]
fn srv_server_picks_best_record() {
    let rec = |priority, weight, port, target: Option<&str>| SrvRecord {
        priority,
        weight,
        port,
        target: target.map(host),
    };
    let records = [
        rec(20, 0, 443, Some("backup.example.com")),
        rec(10, 5, 8443, Some("dav.example.com")),
        rec(0, 0, 0, Some("zero.example.com")),
        rec(0, 0, 443, None),
    ];
    assert_eq!(
        srv_server(&records),
        Some(url("https://dav.example.com:8443/"))
    );
    assert_eq!(srv_server(&[]), None);
}

fn candidate(raw: &str, source: CandidateSource) -> DiscoveryCandidate {
    DiscoveryCandidate {
        url: url(raw),
        source,
    }
}

#[test]
fn candidates_try_the_known_provider_then_srv_then_the_server() {
    let srv = url("https://dav.provider.net/");
    let got = discovery_candidates(&url("https://fastmail.com/"), Some(&srv));
    let got: Vec<(String, CandidateSource)> =
        got.iter().map(|c| (c.url.to_string(), c.source)).collect();
    let expected = [
        (
            "https://caldav.fastmail.com/.well-known/caldav",
            CandidateSource::Provider,
        ),
        ("https://caldav.fastmail.com/", CandidateSource::Provider),
        (
            "https://dav.provider.net/.well-known/caldav",
            CandidateSource::Srv,
        ),
        ("https://dav.provider.net/", CandidateSource::Srv),
        (
            "https://fastmail.com/.well-known/caldav",
            CandidateSource::Server,
        ),
        ("https://fastmail.com/", CandidateSource::Server),
    ]
    .map(|(u, s)| (u.to_owned(), s));
    assert_eq!(got, expected);
    // Sans fournisseur connu : la cible SRV avant l'adresse web du domaine.
    let got = discovery_candidates(
        &url("https://asso.fr/"),
        Some(&url("https://caldav.asso.fr/")),
    );
    let got: Vec<String> = got.iter().map(|c| c.url.to_string()).collect();
    assert_eq!(
        got,
        [
            "https://caldav.asso.fr/.well-known/caldav",
            "https://caldav.asso.fr/",
            "https://asso.fr/.well-known/caldav",
            "https://asso.fr/",
        ]
    );
    // Une adresse avec un chemin est essayée seule.
    assert_eq!(
        discovery_candidates(&url("https://dav.example.com/remote.php/dav/"), Some(&srv)),
        vec![candidate(
            "https://dav.example.com/remote.php/dav/",
            CandidateSource::Server
        )]
    );
}

#[test]
fn no_srv_lookup_for_a_known_provider_server_or_a_path() {
    // Serveur d'un fournisseur connu (proposé par le formulaire) : son
    // enregistrement SRV n'est pas cherché.
    for known in [
        "https://caldav.fastmail.com/",
        "https://caldav.icloud.com/",
        "https://p12-caldav.icloud.com/",
    ] {
        assert!(!srv_lookup_wanted(&url(known)), "{known}");
    }
    assert!(!srv_lookup_wanted(&url(
        "https://dav.example.com/remote.php/dav/"
    )));
    assert!(srv_lookup_wanted(&url("https://example.com/")));
    // Pas sur le port du fournisseur : ce n'est pas lui.
    assert!(srv_lookup_wanted(&url("https://caldav.fastmail.com:8443/")));
}

#[test]
fn an_srv_target_needs_a_confirmation_unless_it_is_the_typed_host_or_the_provider() {
    let domain = host("example.com");
    let typed = url("https://example.com/");
    let srv = |raw| candidate(raw, CandidateSource::Srv);
    // Mot de passe saisi : seule la cible de même origine (hôte et port)
    // que le serveur saisi est retenue sans question.
    assert!(!requires_host_confirmation(
        &srv("https://example.com/"),
        &typed,
        &domain,
        false
    ));
    assert!(requires_host_confirmation(
        &srv("https://example.com:8443/"),
        &typed,
        &domain,
        false
    ));
    let typed_8443 = url("https://example.com:8443/");
    assert!(!requires_host_confirmation(
        &srv("https://example.com:8443/"),
        &typed_8443,
        &domain,
        false
    ));
    assert!(requires_host_confirmation(
        &srv("https://example.com/"),
        &typed_8443,
        &domain,
        false
    ));
    // Toute autre cible, même dans le domaine (sous-domaine d'un
    // utilisateur d'un hébergeur), est à confirmer.
    for target in [
        "https://dav.example.com/",
        "https://user.example.com/",
        "https://dav.evil.net/",
        "https://example.com.evil.net/",
        "https://badexample.com/",
        "https://caldav.fastmail.com/",
    ] {
        assert!(
            requires_host_confirmation(&srv(target), &typed, &domain, false),
            "{target}"
        );
    }
    // Cible SRV sur un hôte du fournisseur connu du domaine : sans
    // question.
    let me = host("me.com");
    assert!(!requires_host_confirmation(
        &srv("https://p12-caldav.icloud.com/"),
        &url("https://me.com/"),
        &me,
        false
    ));
}

#[test]
fn the_mail_password_goes_unasked_only_to_the_provider_hosts() {
    let me = host("me.com");
    for known in [
        candidate("https://caldav.icloud.com/", CandidateSource::Provider),
        candidate("https://p12-caldav.icloud.com/", CandidateSource::Server),
    ] {
        assert!(
            !requires_host_confirmation(&known, &url("https://me.com/"), &me, true),
            "{known:?}"
        );
    }
    let example = host("example.com");
    let example_server = url("https://example.com/");
    for elsewhere in [
        // Hébergeur web du domaine.
        candidate(
            "https://example.com/.well-known/caldav",
            CandidateSource::Server,
        ),
        candidate("https://example.com/", CandidateSource::Server),
        // Cible SRV égale à l'hôte saisi.
        candidate("https://example.com/", CandidateSource::Srv),
        // Fournisseur connu, mais pas celui du compte.
        candidate("https://caldav.fastmail.com/", CandidateSource::Server),
    ] {
        assert!(
            requires_host_confirmation(&elsewhere, &example_server, &example, true),
            "{elsewhere:?}"
        );
        // Un mot de passe d'application saisi y va sans question.
        assert!(
            !requires_host_confirmation(&elsewhere, &example_server, &example, false),
            "{elsewhere:?}"
        );
    }
    // Un port qui n'est pas celui du fournisseur n'est pas le sien.
    assert!(requires_host_confirmation(
        &candidate("https://caldav.icloud.com:8443/", CandidateSource::Server),
        &url("https://me.com/"),
        &me,
        true
    ));
}

#[test]
fn the_host_to_confirm_shows_its_port_unless_https() {
    assert_eq!(
        confirmation_host(&url("https://dav.evil.net/.well-known/caldav")),
        "dav.evil.net"
    );
    assert_eq!(
        confirmation_host(&url("https://dav.evil.net:8443/")),
        "dav.evil.net:8443"
    );
}

#[test]
fn a_pending_discovery_expires_after_a_few_minutes() {
    assert!(!discovery_expired(1_000, 1_000));
    assert!(!discovery_expired(1_000, 1_000 + DISCOVERY_TTL_SECONDS - 1));
    assert!(discovery_expired(1_000, 1_000 + DISCOVERY_TTL_SECONDS));
    // Horloge revenue en arrière : oubliée aussi.
    assert!(discovery_expired(1_000, 999));
    assert!((60..=15 * 60).contains(&DISCOVERY_TTL_SECONDS));
}

#[test]
fn calendar_properties_are_cleaned() {
    assert!(accepts_events(None));
    assert!(accepts_events(Some(&["VTODO".into(), "vevent".into()])));
    assert!(!accepts_events(Some(&["VTODO".into()])));
    assert_eq!(
        parse_calendar_color("#FF8800CC"),
        Some(LabelColor::new(0xff, 0x88, 0x00))
    );
    assert_eq!(
        parse_calendar_color("#ff8800"),
        Some(LabelColor::new(0xff, 0x88, 0x00))
    );
    assert_eq!(parse_calendar_color("#ff8800zz"), None);
    assert_eq!(parse_calendar_color("red"), None);
    assert_eq!(
        clean_calendar_name(" Travail\u{202e}\n  perso "),
        "Travail perso"
    );
    assert_eq!(
        clean_calendar_name(&"a".repeat(500)).chars().count(),
        MAX_CALENDAR_NAME_CHARS
    );
}

fn remote_calendar(path: &str, name: &str, events: bool) -> RemoteCalendar {
    RemoteCalendar {
        url: url(&format!("https://dav.example.com{path}")),
        name: name.into(),
        color: None,
        events,
        tasks: false,
        writable: true,
        supports_sync: true,
    }
}

#[test]
fn proposal_excludes_task_lists_and_marks_default() {
    let service = CalDavService {
        principal: url("https://dav.example.com/p/"),
        calendars: vec![
            remote_calendar("/cal/tasks/", "Tâches", false),
            remote_calendar("/cal/home/", "Maison", true),
            remote_calendar("/cal/work/", "Travail", true),
            remote_calendar("/cal/work", "Doublon", true),
        ],
        default_calendar: Some(url("https://dav.example.com/cal/work")),
    };
    let proposed = proposed_calendars(&service);
    let names: Vec<(&str, bool)> = proposed
        .iter()
        .map(|p| (p.remote.name.as_str(), p.default))
        .collect();
    assert_eq!(names, [("Maison", false), ("Travail", true)]);

    let without_default = CalDavService {
        default_calendar: Some(url("https://dav.example.com/elsewhere/")),
        ..service
    };
    let proposed = proposed_calendars(&without_default);
    assert!(proposed.first().is_some_and(|p| p.default));
}

#[test]
fn proposal_is_bounded() {
    let service = CalDavService {
        principal: url("https://dav.example.com/p/"),
        calendars: (0..150)
            .map(|i| remote_calendar(&format!("/cal/{i}/"), "A", true))
            .collect(),
        default_calendar: None,
    };
    assert_eq!(proposed_calendars(&service).len(), MAX_REMOTE_CALENDARS);
}

#[test]
fn only_proposed_calendars_may_be_chosen() {
    let proposed = vec![
        ProposedCalendar {
            remote: remote_calendar("/cal/home/", "Maison", true),
            default: true,
        },
        ProposedCalendar {
            remote: remote_calendar("/cal/work/", "Travail", true),
            default: false,
        },
    ];
    assert_eq!(
        chosen_calendars(&proposed, &["https://attacker.example/cal/".into()]),
        Err(LinkChoiceError::NotProposed)
    );
    assert_eq!(
        chosen_calendars(&proposed, &[]),
        Err(LinkChoiceError::NothingChosen)
    );
    let both = chosen_calendars(
        &proposed,
        &[
            "https://dav.example.com/cal/work/".into(),
            "https://dav.example.com/cal/home/".into(),
        ],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(both, proposed);
    // Sans l'agenda par défaut, le premier choisi devient le principal.
    let work = chosen_calendars(&proposed, &["https://dav.example.com/cal/work/".into()])
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(work.iter().all(|p| p.default));
}

#[test]
fn links_go_to_primary_then_new_calendars() {
    let existing = vec![StoredCalendar {
        id: CalendarId::new(1).unwrap_or_else(|| panic!("id")),
        calendar: Calendar {
            name: CalendarName::new("Travail").unwrap_or_else(|e| panic!("{e}")),
            color: LabelColor::new(0, 0, 0),
            visible: true,
            owner: CalendarOwner::Account(account()),
        },
        primary: false,
    }];
    let mut work = remote_calendar("/cal/work/", "Travail", true);
    work.color = Some(LabelColor::new(1, 2, 3));
    let chosen = vec![
        ProposedCalendar {
            remote: remote_calendar("/cal/home/", "Maison", true),
            default: true,
        },
        ProposedCalendar {
            remote: work,
            default: false,
        },
        ProposedCalendar {
            remote: remote_calendar("/cal/x/", "", true),
            default: false,
        },
    ];
    let fallback = CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}"));
    let links = plan_links(account(), &chosen, &existing, &fallback);
    let targets: Vec<String> = links
        .iter()
        .map(|l| match &l.target {
            LinkTarget::Primary => "principal".to_owned(),
            LinkTarget::New(c) => format!("{} {}", c.name.as_str(), c.color.to_hex()),
        })
        .collect();
    assert_eq!(targets[0], "principal");
    assert_eq!(targets[1], "Travail 2 #010203");
    assert!(targets[2].starts_with("Agenda #"));
}

// ---------------------------------------------------------------------------
// Suivi des changements
// ---------------------------------------------------------------------------

#[test]
fn tokens_are_bounded_visible_ascii() {
    assert!(SyncToken::parse("http://example.com/sync/12").is_some());
    assert!(SyncToken::parse("").is_none());
    assert!(SyncToken::parse("a b").is_none());
    assert!(SyncToken::parse(&"a".repeat(MAX_SYNC_TOKEN_CHARS + 1)).is_none());
    assert!(CTag::parse("\"3145\"").is_some());
    assert!(CTag::parse("é").is_none());
}

#[test]
fn last_modified_takes_newest_event_and_ignores_timezones() {
    let raw = "BEGIN:VCALENDAR\r\n\
        BEGIN:VTIMEZONE\r\nLAST-MODIFIED:20300101T000000Z\r\nEND:VTIMEZONE\r\n\
        BEGIN:VEVENT\r\nUID:a\r\nLAST-MODIFIED:20260101T100000Z\r\n\
        BEGIN:VALARM\r\nLAST-MODIFIED:20290101T000000Z\r\nEND:VALARM\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20260105\r\nLAST-MODI\r\n FIED:20260102T100000Z\r\nEND:VEVENT\r\n\
        END:VCALENDAR\r\n";
    assert_eq!(last_modified(raw), parse_rev("20260102T100000Z"));
    assert_eq!(
        last_modified("BEGIN:VEVENT\r\nUID:a\r\nEND:VEVENT\r\n"),
        None
    );
}

#[test]
fn resource_is_taken_only_if_it_holds_one_plain_object() {
    let data = RemoteObjectData {
        href: href("/cal/home/a.ics"),
        etag: etag("\"1\""),
        data: "BEGIN:VEVENT\nLAST-MODIFIED:20260101T000000Z\nEND:VEVENT".into(),
    };
    let one = DecodedCalendar {
        tasks: Default::default(),
        method: None,
        objects: vec![object("a", "A")],
        skipped: 0,
    };
    let read = read_resource(&data, Some(one.clone()));
    assert_eq!(read.object, Some(object("a", "A")));
    assert_eq!(read.last_modified, parse_rev("20260101T000000Z"));
    let two = DecodedCalendar {
        tasks: Default::default(),
        objects: vec![object("a", "A"), object("b", "B")],
        ..one.clone()
    };
    assert_eq!(read_resource(&data, Some(two)).object, None);
    let skipped = DecodedCalendar {
        tasks: Default::default(),
        skipped: 1,
        ..one.clone()
    };
    assert_eq!(read_resource(&data, Some(skipped)).object, None);
    let itip = DecodedCalendar {
        tasks: Default::default(),
        method: Some(crate::calendar::itip::Method::Request),
        ..one.clone()
    };
    assert_eq!(read_resource(&data, Some(itip)).object, None);
    assert_eq!(read_resource(&data, None).object, None);
    let huge = RemoteObjectData {
        data: "x".repeat(MAX_OBJECT_BYTES + 1),
        ..data
    };
    assert_eq!(read_resource(&huge, Some(one)).object, None);
}

#[test]
fn resource_that_also_holds_tasks_is_left_aside() {
    // Ressource non conforme (un événement et une tâche) : la reprendre
    // comme événement la ferait réécrire sans sa tâche.
    let data = RemoteObjectData {
        href: href("/cal/home/a.ics"),
        etag: etag("\"1\""),
        data: "BEGIN:VEVENT\nEND:VEVENT\nBEGIN:VTODO\nEND:VTODO".into(),
    };
    let mut input = crate::tasks::task::TaskInput::new("t");
    input.title = "Pain".into();
    let task = crate::tasks::task::Task::from_stored(input).unwrap_or_else(|e| panic!("{e}"));
    let with_task = DecodedCalendar {
        tasks: crate::calendar::codec::DecodedTasks {
            tasks: vec![task],
            skipped: 0,
        },
        method: None,
        objects: vec![object("a", "A")],
        skipped: 0,
    };
    let read = read_resource(&data, Some(with_task));
    assert_eq!(read.object, None);
    assert!(read.foreign_part);
    let with_skipped_task = DecodedCalendar {
        tasks: crate::calendar::codec::DecodedTasks {
            tasks: Vec::new(),
            skipped: 1,
        },
        method: None,
        objects: vec![object("a", "A")],
        skipped: 0,
    };
    let read = read_resource(&data, Some(with_skipped_task));
    assert_eq!(read.object, None);
    assert!(read.foreign_part);
    // Illisible, ou plusieurs événements : rien d'autre que des événements.
    assert!(!read_resource(&data, None).foreign_part);
}

#[test]
fn changes_update_the_known_view() {
    let links = vec![
        link("/cal/home/a.ics", "\"1\"", "a", ResourceState::Linked, 1),
        link("/cal/home/b.ics", "\"1\"", "b", ResourceState::Linked, 1),
        link("/cal/home/c.ics", "\"1\"", "c", ResourceState::Linked, 1),
    ];
    let changes = ResourceChanges {
        changed: vec![
            resource("/cal/home/b.ics", "\"2\""),
            resource("/cal/home/d.ics", "\"1\""),
        ],
        removed: vec![href("/cal/home/c.ics")],
        token: None,
        omitted: 0,
    };
    let mut view: Vec<(String, String)> = view_after_changes(&links, &changes)
        .into_iter()
        .map(|r| (r.href.as_str().to_owned(), r.etag.as_str().to_owned()))
        .collect();
    view.sort();
    assert_eq!(
        view,
        [
            ("/cal/home/a.ics".to_owned(), "\"1\"".to_owned()),
            ("/cal/home/b.ics".to_owned(), "\"2\"".to_owned()),
            ("/cal/home/d.ics".to_owned(), "\"1\"".to_owned()),
        ]
    );
    assert_eq!(unchanged_view(&links).len(), 3);
}

#[test]
fn fetch_only_new_or_changed() {
    let links = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        1,
    )];
    let remote = vec![
        resource("/cal/home/a.ics", "\"1\""),
        resource("/cal/home/b.ics", "\"1\""),
        resource("/cal/home/b.ics", "\"1\""),
    ];
    let locals = vec![local("a", "A", 1, 100)];
    assert_eq!(
        hrefs_to_fetch(
            &links,
            &LocalObjects::readable(locals.clone()),
            &remote,
            true
        ),
        vec![href("/cal/home/b.ics")]
    );
}

#[test]
fn resources_about_to_be_written_over_are_read_first() {
    let links = vec![
        link(
            "/cal/home/clean.ics",
            "\"1\"",
            "clean",
            ResourceState::Linked,
            1,
        ),
        link(
            "/cal/home/edited.ics",
            "\"1\"",
            "edited",
            ResourceState::Linked,
            1,
        ),
        link(
            "/cal/home/gone.ics",
            "\"1\"",
            "gone",
            ResourceState::Linked,
            1,
        ),
        link(
            "/cal/home/deleted.ics",
            "\"1\"",
            "deleted",
            ResourceState::Deleted { at: 100 },
            1,
        ),
        link(
            "/cal/home/aside.ics",
            "\"1\"",
            "aside",
            ResourceState::Ignored,
            0,
        ),
    ];
    let locals = vec![local("clean", "A", 1, 100), local("edited", "B", 2, 100)];
    let remote = vec![
        resource("/cal/home/clean.ics", "\"1\""),
        resource("/cal/home/edited.ics", "\"1\""),
        resource("/cal/home/gone.ics", "\"1\""),
        resource("/cal/home/deleted.ics", "\"1\""),
        resource("/cal/home/aside.ics", "\"1\""),
    ];
    // Réécrite ou supprimée sur le serveur au passage : relue d'abord (une
    // ressource reliée avant qu'une tâche y soit vue peut en porter une).
    assert_eq!(
        hrefs_to_fetch(
            &links,
            &LocalObjects::readable(locals.clone()),
            &remote,
            true
        ),
        vec![
            href("/cal/home/edited.ics"),
            href("/cal/home/gone.ics"),
            href("/cal/home/deleted.ics"),
        ]
    );
    // Agenda en lecture seule : rien n'y est écrit, rien à relire.
    assert!(
        hrefs_to_fetch(
            &links,
            &LocalObjects::readable(locals.clone()),
            &remote,
            false
        )
        .is_empty()
    );
    // Objet relié illisible ici : pas absent d'ici, rien ne sera écrit sur
    // sa ressource, rien à relire.
    let unreadable = LocalObjects {
        objects: locals.clone(),
        unreadable: vec!["gone".into()],
        unnamed: false,
    };
    assert_eq!(
        hrefs_to_fetch(&links, &unreadable, &remote, true),
        vec![href("/cal/home/edited.ics"), href("/cal/home/deleted.ics")]
    );
}

#[test]
fn an_unchanged_resource_read_again_with_a_task_is_never_written() {
    let remote = vec![resource("/cal/home/a.ics", "\"1\"")];
    let mixed = vec![FetchedResource {
        entry: resource("/cal/home/a.ics", "\"1\""),
        object: None,
        last_modified: Some(50),
        foreign_part: true,
    }];
    let linked = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        5,
    )];
    // Modifié ici : ni réécrite, ni retenue ; l'objet local reste relié.
    assert_eq!(
        kinds(&plan_sync(
            &linked,
            &[local("a", "A", 6, 700)],
            &remote,
            &mixed,
            &[],
            NOW
        )),
        ["defer"]
    );
    // Supprimé ici : la ressource du serveur n'est pas supprimée.
    assert_eq!(
        kinds(&plan_sync(&linked, &[], &remote, &mixed, &[], NOW)),
        ["ignore"]
    );
    let deleted = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Deleted { at: 700 },
        5,
    )];
    assert_eq!(
        kinds(&plan_sync(&deleted, &[], &remote, &mixed, &[], NOW)),
        ["ignore"]
    );
}

#[test]
fn an_unchanged_resource_read_again_without_a_task_is_written() {
    let remote = vec![resource("/cal/home/a.ics", "\"1\"")];
    let plain = vec![fetched("/cal/home/a.ics", "\"1\"", "a", "A", Some(50))];
    let linked = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        5,
    )];
    let plan = plan_sync(
        &linked,
        &[local("a", "B", 6, 700)],
        &remote,
        &plain,
        &[],
        NOW,
    );
    assert!(matches!(
        plan.as_slice(),
        [CalendarSyncAction::PushUpdate { href: h, etag: e, .. }]
            if *h == href("/cal/home/a.ics") && *e == etag("\"1\"")
    ));
    assert_eq!(
        kinds(&plan_sync(&linked, &[], &remote, &plain, &[], NOW)),
        ["delete-remote"]
    );
}

#[test]
fn an_unchanged_resource_not_read_again_waits() {
    let remote = vec![resource("/cal/home/a.ics", "\"1\"")];
    let linked = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        5,
    )];
    let postponed = [href("/cal/home/a.ics")];
    assert_eq!(
        kinds(&plan_sync(
            &linked,
            &[local("a", "A", 6, 700)],
            &remote,
            &[],
            &postponed,
            NOW
        )),
        ["defer"]
    );
    assert_eq!(
        kinds(&plan_sync(&linked, &[], &remote, &[], &postponed, NOW)),
        ["defer"]
    );
}

// ---------------------------------------------------------------------------
// Écritures sur le serveur
// ---------------------------------------------------------------------------

#[test]
fn local_marks_never_leave_and_are_kept_on_pull() {
    let link = MailLink::new(account(), "<m@example.com>").unwrap_or_else(|e| panic!("{e:?}"));
    let mut input = event("a", "Réunion").into_input();
    input.mail_link = Some(link.clone());
    let marked =
        CalendarObject::single(Event::from_stored(input).unwrap_or_else(|e| panic!("{e}")))
            .unwrap_or_else(|e| panic!("{e}"));
    let copy = server_copy(&marked);
    assert!(copy.master().is_some_and(|m| m.input().mail_link.is_none()));

    let from_server = object("a", "Réunion déplacée");
    let pulled = pulled_object(&from_server, Some(&marked));
    let master = pulled.master().unwrap_or_else(|| panic!("principal"));
    assert_eq!(master.input().title, "Réunion déplacée");
    assert_eq!(master.input().mail_link, Some(link));
    assert!(
        pulled_object(&from_server, None)
            .master()
            .is_some_and(|m| m.input().mail_link.is_none())
    );
}

/// Événement `uid` marqué d'un lien vers le mail `message`, occurrence
/// modifiée du 9 mars si `moved`.
fn marked_event(uid: &str, message: &str, moved: bool) -> Event {
    let mut input = event(uid, "Série").into_input();
    input.mail_link = Some(MailLink::new(account(), message).unwrap_or_else(|e| panic!("{e:?}")));
    if moved {
        input.recurrence_id = Some(paris(wall(day(2026, 3, 9), 9, 0)));
        input.start = paris(wall(day(2026, 3, 9), 10, 0));
    }
    Event::from_stored(input).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn marks_sent_by_the_server_never_survive_a_pull() {
    // Le serveur renvoie une série et une occurrence modifiée portant
    // chacune une marque propre au poste ; l'objet local ne marque que
    // la série.
    let from_server = CalendarObject::new(
        Some(marked_event("s", "<serveur@example.com>", false)),
        vec![marked_event("s", "<serveur@example.com>", true)],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let here = CalendarObject::single(marked_event("s", "<ici@example.com>", false))
        .unwrap_or_else(|e| panic!("{e}"));
    let ours = MailLink::new(account(), "<ici@example.com>").unwrap_or_else(|e| panic!("{e:?}"));

    let pulled = pulled_object(&from_server, Some(&here));
    assert_eq!(
        pulled.master().and_then(|m| m.input().mail_link.clone()),
        Some(ours)
    );
    assert!(
        pulled
            .overrides()
            .iter()
            .all(|o| o.input().mail_link.is_none())
    );
    assert_eq!(pulled.overrides().len(), 1);

    let fresh = pulled_object(&from_server, None);
    assert!(
        fresh
            .master()
            .into_iter()
            .chain(fresh.overrides())
            .all(|e| e.input().mail_link.is_none() && e.input().invitation.is_none())
    );
    let copy = server_copy(&from_server);
    assert!(
        copy.master()
            .into_iter()
            .chain(copy.overrides())
            .all(|e| e.input().mail_link.is_none())
    );
}

#[test]
fn same_object_ignores_stamps_and_marks() {
    let mut input = event("a", "A").into_input();
    input.extra = crate::calendar::event::OpaqueProperties::new(
        "DTSTAMP:20260101T000000Z\r\nLAST-MODIFIED:20260101T000000Z\r\n".into(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let stamped =
        CalendarObject::single(Event::from_stored(input).unwrap_or_else(|e| panic!("{e}")))
            .unwrap_or_else(|e| panic!("{e}"));
    assert!(same_object(&stamped, &object("a", "A")));
    assert!(!same_object(&stamped, &object("a", "B")));
}

#[test]
fn new_resources_are_named_by_safe_uid() {
    let random = ResourceName::parse("r4nd0m").unwrap_or_else(|| panic!("nom"));
    assert_eq!(
        new_resource_href(
            &url("https://dav.example.com/cal/home"),
            "abc-123_x",
            &random
        ),
        Some(href("/cal/home/abc-123_x.ics"))
    );
    for unsafe_uid in ["a/b", "../x", "a b", "x@example.com", ""] {
        assert_eq!(
            new_resource_href(&url(CAL), unsafe_uid, &random),
            Some(href("/cal/home/r4nd0m.ics")),
            "{unsafe_uid}"
        );
    }
    assert!(ResourceName::parse(&"a".repeat(MAX_RESOURCE_NAME_CHARS + 1)).is_none());
}

// ---------------------------------------------------------------------------
// Plan
// ---------------------------------------------------------------------------

#[test]
fn first_sync_pulls_new_and_pushes_local_and_reconciles_by_uid() {
    let locals = vec![
        local("only-here", "Ici", 1, 100),
        local("both", "Même", 1, 100),
        local("conflict", "Ancien", 1, 100),
    ];
    let remote = vec![
        resource("/cal/home/only-there.ics", "\"1\""),
        resource("/cal/home/both.ics", "\"1\""),
        resource("/cal/home/conflict.ics", "\"1\""),
    ];
    let fetched = vec![
        fetched(
            "/cal/home/only-there.ics",
            "\"1\"",
            "only-there",
            "Là",
            None,
        ),
        fetched("/cal/home/both.ics", "\"1\"", "both", "Même", Some(50)),
        fetched(
            "/cal/home/conflict.ics",
            "\"1\"",
            "conflict",
            "Nouveau",
            Some(200),
        ),
    ];
    let plan = plan_sync(&[], &locals, &remote, &fetched, &[], NOW);
    assert_eq!(
        kinds(&plan),
        ["pull-create", "link", "pull-update", "push-create"]
    );
    assert!(matches!(
        &plan[3],
        CalendarSyncAction::PushCreate { local } if local.object.uid() == "only-here"
    ));
}

#[test]
fn local_newer_wins_on_reconciliation() {
    let locals = vec![local("conflict", "Mien", 1, 300)];
    let remote = vec![resource("/cal/home/c.ics", "\"1\"")];
    let fetched = vec![fetched(
        "/cal/home/c.ics",
        "\"1\"",
        "conflict",
        "Sien",
        Some(200),
    )];
    let plan = plan_sync(&[], &locals, &remote, &fetched, &[], NOW);
    assert_eq!(kinds(&plan), ["push-update"]);
}

#[test]
fn one_side_changes_are_followed() {
    let links = vec![
        link("/cal/home/a.ics", "\"1\"", "a", ResourceState::Linked, 5),
        link("/cal/home/b.ics", "\"1\"", "b", ResourceState::Linked, 5),
        link("/cal/home/c.ics", "\"1\"", "c", ResourceState::Linked, 5),
        link(
            "/cal/home/d.ics",
            "\"1\"",
            "d",
            ResourceState::Deleted { at: 10 },
            5,
        ),
    ];
    let locals = vec![
        local("a", "A changé ici", 6, 100),
        local("b", "B", 5, 100),
        local("c", "C", 5, 100),
    ];
    // a : inchangé sur le serveur ; b : changé sur le serveur ; c : supprimé
    // sur le serveur ; d : supprimé ici, inchangé sur le serveur.
    let remote = vec![
        resource("/cal/home/a.ics", "\"1\""),
        resource("/cal/home/b.ics", "\"2\""),
        resource("/cal/home/d.ics", "\"1\""),
    ];
    let fetched = vec![fetched(
        "/cal/home/b.ics",
        "\"2\"",
        "b",
        "B changé là",
        Some(90),
    )];
    let plan = plan_sync(&links, &locals, &remote, &fetched, &[], NOW);
    assert_eq!(
        kinds(&plan),
        [
            "push-update",
            "pull-update",
            "delete-remote",
            "delete-local"
        ]
    );
}

#[test]
fn conflict_newest_modification_wins() {
    let links = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        5,
    )];
    let remote = vec![resource("/cal/home/a.ics", "\"2\"")];
    let fetch = |modified| {
        vec![fetched(
            "/cal/home/a.ics",
            "\"2\"",
            "a",
            "Là",
            Some(modified),
        )]
    };
    let mine = vec![local("a", "Ici", 6, 500)];
    let plan = plan_sync(&links, &mine, &remote, &fetch(400), &[], NOW);
    assert_eq!(kinds(&plan), ["push-update"]);
    let plan = plan_sync(&links, &mine, &remote, &fetch(600), &[], NOW);
    assert_eq!(kinds(&plan), ["pull-update"]);
    // Égalité : le serveur gagne.
    let plan = plan_sync(&links, &mine, &remote, &fetch(500), &[], NOW);
    assert_eq!(kinds(&plan), ["pull-update"]);
}

#[test]
fn deletion_here_against_change_there() {
    let links = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Deleted { at: 500 },
        5,
    )];
    let remote = vec![resource("/cal/home/a.ics", "\"2\"")];
    let older = vec![fetched("/cal/home/a.ics", "\"2\"", "a", "Là", Some(400))];
    assert_eq!(
        kinds(&plan_sync(&links, &[], &remote, &older, &[], NOW)),
        ["delete-remote"]
    );
    let newer = vec![fetched("/cal/home/a.ics", "\"2\"", "a", "Là", Some(600))];
    assert_eq!(
        kinds(&plan_sync(&links, &[], &remote, &newer, &[], NOW)),
        ["pull-create"]
    );
}

#[test]
fn deletion_there_of_an_object_changed_here_recreates_it() {
    let links = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        5,
    )];
    let locals = vec![local("a", "Changé", 6, 100)];
    let plan = plan_sync(&links, &locals, &[], &[], &[], NOW);
    assert_eq!(kinds(&plan), ["forget", "push-create"]);
}

/// Un objet relié que la base n'a pas pu relire n'est pas supprimé ici :
/// sa ressource n'est ni supprimée ni réécrite sur le serveur, ni reprise
/// ni oubliée ; un objet lisible suit son cours.
#[test]
fn linked_object_unreadable_here_is_never_deleted_there() {
    let links = vec![
        link("/cal/home/a.ics", "\"1\"", "a", ResourceState::Linked, 5),
        link("/cal/home/b.ics", "\"1\"", "b", ResourceState::Linked, 5),
        link("/cal/home/c.ics", "\"1\"", "c", ResourceState::Linked, 5),
        link("/cal/home/ok.ics", "\"1\"", "ok", ResourceState::Linked, 5),
        link(
            "/cal/home/gone.ics",
            "\"1\"",
            "gone",
            ResourceState::Deleted { at: 10 },
            5,
        ),
    ];
    // a : inchangé sur le serveur ; b : changé sur le serveur ; c : disparu
    // du serveur ; e : nouveau sur le serveur, même `UID` qu'un objet
    // illisible ; ok : lisible, modifié ici ; gone : supprimé ici.
    let remote = vec![
        resource("/cal/home/a.ics", "\"1\""),
        resource("/cal/home/b.ics", "\"2\""),
        resource("/cal/home/e.ics", "\"1\""),
        resource("/cal/home/ok.ics", "\"1\""),
        resource("/cal/home/gone.ics", "\"1\""),
    ];
    let fetched = vec![
        fetched("/cal/home/b.ics", "\"2\"", "b", "B", Some(90)),
        fetched("/cal/home/e.ics", "\"1\"", "e", "E", Some(90)),
    ];
    let local = LocalObjects {
        objects: vec![local("ok", "Changé", 6, 100)],
        unreadable: vec!["a".into(), "b".into(), "c".into(), "e".into()],
        unnamed: false,
    };
    let plan = plan_sync(&links, &local.objects, &remote, &fetched, &[], NOW);
    let held = hold_unreadable(plan, &links, &local);
    let mut got: Vec<(&str, &str)> = held
        .iter()
        .map(|a| (a.kind(), a.href().map_or("", Href::as_str)))
        .collect();
    got.sort_unstable();
    assert_eq!(
        got,
        [
            ("defer", "/cal/home/a.ics"),
            ("defer", "/cal/home/b.ics"),
            ("defer", "/cal/home/c.ics"),
            ("defer", "/cal/home/e.ics"),
            ("delete-remote", "/cal/home/gone.ics"),
            ("push-update", "/cal/home/ok.ics"),
        ]
    );
}

/// Un objet illisible dont l'`UID` ne se lit pas : toute ressource reliée
/// à un objet absent ici est retenue, faute de savoir si c'est lui.
#[test]
fn unnamed_unreadable_object_holds_every_linked_resource_missing_here() {
    let links = vec![
        link("/cal/home/a.ics", "\"1\"", "a", ResourceState::Linked, 5),
        link("/cal/home/ok.ics", "\"1\"", "ok", ResourceState::Linked, 5),
    ];
    let remote = vec![
        resource("/cal/home/a.ics", "\"1\""),
        resource("/cal/home/ok.ics", "\"1\""),
    ];
    let local = LocalObjects {
        objects: vec![local("ok", "Changé", 6, 100)],
        unreadable: Vec::new(),
        unnamed: true,
    };
    let plan = plan_sync(&links, &local.objects, &remote, &[], &[], NOW);
    assert_eq!(kinds(&plan), ["delete-remote", "push-update"]);
    let held = hold_unreadable(plan, &links, &local);
    assert_eq!(kinds(&held), ["defer", "push-update"]);
    // Tous lisibles : rien n'est retenu.
    let plan = plan_sync(&links, &local.objects, &remote, &[], &[], NOW);
    let readable = LocalObjects::readable(local.objects.clone());
    assert_eq!(
        kinds(&hold_unreadable(plan, &links, &readable)),
        ["delete-remote", "push-update"]
    );
}

#[test]
fn unreadable_objects_are_left_aside() {
    let remote = vec![resource("/cal/home/todo.ics", "\"1\"")];
    let unreadable = vec![FetchedResource {
        entry: resource("/cal/home/todo.ics", "\"1\""),
        object: None,
        last_modified: None,
        foreign_part: false,
    }];
    assert_eq!(
        kinds(&plan_sync(&[], &[], &remote, &unreadable, &[], NOW)),
        ["ignore"]
    );
    // Ignoré, inchangé : rien ; disparu : oublié, jamais supprimé ici.
    let links = vec![ResourceLink {
        href: href("/cal/home/todo.ics"),
        etag: etag("\"1\""),
        uid: None,
        state: ResourceState::Ignored,
        synced_revision: 0,
    }];
    assert!(plan_sync::<CalendarObject>(&links, &[], &remote, &[], &[], NOW).is_empty());
    assert_eq!(
        kinds(&plan_sync::<CalendarObject>(
            &links,
            &[],
            &[],
            &[],
            &[],
            NOW
        )),
        ["forget"]
    );
}

#[test]
fn unreadable_version_of_a_linked_object() {
    let links = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        5,
    )];
    let remote = vec![resource("/cal/home/a.ics", "\"2\"")];
    let unreadable = vec![FetchedResource {
        entry: resource("/cal/home/a.ics", "\"2\""),
        object: None,
        last_modified: Some(600),
        foreign_part: false,
    }];
    let unchanged = vec![local("a", "A", 5, 100)];
    assert_eq!(
        kinds(&plan_sync(
            &links,
            &unchanged,
            &remote,
            &unreadable,
            &[],
            NOW
        )),
        ["refresh"]
    );
    let changed_older = vec![local("a", "A", 6, 100)];
    assert_eq!(
        kinds(&plan_sync(
            &links,
            &changed_older,
            &remote,
            &unreadable,
            &[],
            NOW
        )),
        ["defer"]
    );
    let changed_newer = vec![local("a", "A", 6, 700)];
    assert_eq!(
        kinds(&plan_sync(
            &links,
            &changed_newer,
            &remote,
            &unreadable,
            &[],
            NOW
        )),
        ["push-update"]
    );
}

#[test]
fn linked_object_whose_server_version_also_holds_a_task_is_never_written() {
    let links = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        5,
    )];
    let remote = vec![resource("/cal/home/a.ics", "\"2\"")];
    let mixed = vec![FetchedResource {
        entry: resource("/cal/home/a.ics", "\"2\""),
        object: None,
        last_modified: Some(600),
        foreign_part: true,
    }];
    let plan =
        |locals: &[LocalObject]| kinds(&plan_sync(&links, locals, &remote, &mixed, &[], NOW));
    // Ni réécrite (même modifiée ici plus récemment), ni retenue comme
    // version connue (une modification locale ensuite la réécrirait) :
    // revue à chaque passage, l'objet local reste relié.
    assert_eq!(plan(&[local("a", "A", 5, 100)]), ["defer"]);
    assert_eq!(plan(&[local("a", "A", 6, 100)]), ["defer"]);
    assert_eq!(plan(&[local("a", "A", 6, 700)]), ["defer"]);
    // Supprimé ici : la ressource du serveur n'est pas supprimée.
    assert_eq!(plan(&[]), ["ignore"]);
    let deleted = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Deleted { at: 700 },
        5,
    )];
    assert_eq!(
        kinds(&plan_sync(&deleted, &[], &remote, &mixed, &[], NOW)),
        ["ignore"]
    );
}

#[test]
fn postponed_and_not_returned_resources_wait() {
    let links = vec![link(
        "/cal/home/a.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        5,
    )];
    let locals = vec![local("a", "A", 5, 100)];
    let remote = vec![
        resource("/cal/home/a.ics", "\"2\""),
        resource("/cal/home/new.ics", "\"1\""),
    ];
    let plan = plan_sync(
        &links,
        &locals,
        &remote,
        &[],
        &[href("/cal/home/new.ics")],
        NOW,
    );
    assert_eq!(kinds(&plan), ["defer", "defer"]);
    let plan = plan_sync(&links, &locals, &remote, &[], &[], NOW);
    assert_eq!(kinds(&plan), ["defer", "ignore"]);
}

#[test]
fn moved_resource_stays_linked() {
    let links = vec![link(
        "/cal/home/old.ics",
        "\"1\"",
        "a",
        ResourceState::Linked,
        5,
    )];
    let locals = vec![local("a", "A", 5, 100)];
    let remote = vec![resource("/cal/home/new.ics", "\"1\"")];
    let fetched = vec![fetched("/cal/home/new.ics", "\"1\"", "a", "A", Some(50))];
    let plan = plan_sync(&links, &locals, &remote, &fetched, &[], NOW);
    assert_eq!(kinds(&plan), ["link", "forget"]);
}

#[test]
fn duplicate_uid_on_server_is_left_aside() {
    let remote = vec![
        resource("/cal/home/one.ics", "\"1\""),
        resource("/cal/home/two.ics", "\"1\""),
    ];
    let fetched = vec![
        fetched("/cal/home/one.ics", "\"1\"", "a", "A", None),
        fetched("/cal/home/two.ics", "\"1\"", "a", "A bis", None),
    ];
    let plan = plan_sync(&[], &[], &remote, &fetched, &[], NOW);
    assert_eq!(kinds(&plan), ["pull-create", "ignore"]);
}

#[test]
fn guard_holds_unsafe_deletions_and_writes() {
    let links: Vec<ResourceLink> = (0..30)
        .map(|i| {
            link(
                &format!("/cal/home/{i}.ics"),
                "\"1\"",
                &i.to_string(),
                ResourceState::Linked,
                1,
            )
        })
        .collect();
    let delete = |i: usize| CalendarSyncAction::DeleteLocal {
        href: href(&format!("/cal/home/{i}.ics")),
        local: local(&i.to_string(), "x", 1, 0),
    };
    // Liste incomplète : aucune suppression locale.
    let held = guard_actions(vec![delete(1)], &links, &url(CAL), false, true);
    assert_eq!(kinds(&held), ["defer"]);
    // Plus de la moitié au-delà de 10 : retenues.
    let many: Vec<_> = (0..16).map(delete).collect();
    let held = guard_actions(many, &links, &url(CAL), true, true);
    assert!(held.iter().all(|a| a.kind() == "defer"));
    // Moins : appliquées.
    let few: Vec<_> = (0..11).map(delete).collect();
    let kept = guard_actions(few, &links, &url(CAL), true, true);
    assert!(kept.iter().all(|a| a.kind() == "delete-local"));
    // Hors de l'agenda.
    let outside = CalendarSyncAction::DeleteRemote {
        href: href("/cal/other/x.ics"),
        etag: etag("\"1\""),
    };
    assert_eq!(
        kinds(&guard_actions(vec![outside], &links, &url(CAL), true, true)),
        ["defer"]
    );
    // Lecture seule : rien n'est écrit sur le serveur, et rien n'attend de
    // l'être (l'agenda reste à jour, l'état du serveur est retenu).
    let push = CalendarSyncAction::PushCreate {
        local: local("z", "Z", 1, 0),
    };
    let pull = CalendarSyncAction::PullCreate {
        resource: fetched("/cal/home/p.ics", "\"1\"", "p", "P", None),
    };
    assert_eq!(
        kinds(&guard_actions(
            vec![push, pull],
            &links,
            &url(CAL),
            true,
            false
        )),
        ["pull-create"]
    );
}

#[test]
fn only_meetings_changed_after_the_link_are_sent_by_the_server() {
    const LINKED: i64 = NOW - 600;
    let before = local("a", "Réunion d'avant", 1, LINKED - 3600);
    let same_second = local("b", "Réunion", 1, LINKED);
    let after = local("c", "Réunion d'après", 2, LINKED + 1);
    let unknown_date = local("d", "Réunion d'avant 0037", 1, 0);
    let changed = local("e", "Réunion modifiée", 2, NOW);
    // Le serveur envoie les invitations : seulement pour une réunion
    // modifiée ici après la liaison, jamais pour une réunion déjà là.
    for (object, expected) in [
        (&before, ScheduleAgent::Client),
        (&same_second, ScheduleAgent::Client),
        (&after, ScheduleAgent::Server),
        (&unknown_date, ScheduleAgent::Client),
    ] {
        assert_eq!(
            push_agent(ScheduleAgent::Server, LINKED, object),
            expected,
            "{}",
            object.object.uid()
        );
    }
    // Date de liaison inconnue (0) : une réunion modifiée depuis n'est pas
    // confiée au serveur.
    for linked_at in [0, -5] {
        assert_eq!(
            push_agent(ScheduleAgent::Server, linked_at, &changed),
            ScheduleAgent::Client
        );
    }
    // Il ne les envoie pas : toujours Norelly.
    assert_eq!(
        push_agent(ScheduleAgent::Client, LINKED, &after),
        ScheduleAgent::Client
    );
}

#[test]
fn report_counts_each_side() {
    let mut report = CalendarSyncReport::default();
    report.count(&CalendarSyncAction::PushCreate {
        local: local("a", "A", 1, 0),
    });
    report.count(&CalendarSyncAction::<CalendarObject>::Defer {
        href: href("/cal/home/a.ics"),
    });
    report.count(&CalendarSyncAction::<CalendarObject>::Forget {
        href: href("/cal/home/a.ics"),
    });
    report.add(CalendarSyncReport {
        pulled: 2,
        pushed: 0,
        skipped: 0,
    });
    assert_eq!(
        report,
        CalendarSyncReport {
            pulled: 2,
            pushed: 1,
            skipped: 1,
        }
    );
}

#[test]
fn next_sync_combines_interval_and_local_changes() {
    assert_eq!(next_sync_at(None, None), i64::MIN);
    assert_eq!(next_sync_at(Some(1000), None), 1000 + SYNC_INTERVAL_SECONDS);
    assert_eq!(
        next_sync_at(Some(1000), Some(1100)),
        1100 + LOCAL_CHANGE_DELAY_SECONDS
    );
    // Une modification d'avant la dernière synchronisation est déjà partie.
    assert_eq!(
        next_sync_at(Some(1000), Some(900)),
        1000 + SYNC_INTERVAL_SECONDS
    );
}

#[test]
fn linked_calendar_without_write_right_is_read_only() {
    let id = |n| CalendarId::new(n).unwrap_or_else(|| panic!("id"));
    let linked = |n: i64, writable| RemoteCalendarLink {
        calendar: id(n),
        url: url(&format!("https://dav.example.com/cal/{n}/")),
        writable,
        supports_sync: false,
        state: CollectionState::default(),
        linked_at: 0,
    };
    let links = [linked(1, true), linked(2, false)];
    assert!(!is_read_only(id(1), &links));
    assert!(is_read_only(id(2), &links));
    // Un agenda qui n'est pas relié reste local, donc modifiable.
    assert!(!is_read_only(id(3), &links));
}
