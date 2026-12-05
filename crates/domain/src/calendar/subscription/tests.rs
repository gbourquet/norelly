#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::event::tests::{ZoneTable, day};
use crate::calendar::event::{Event, EventInput, EventTime};

fn url(raw: &str) -> FeedUrl {
    FeedUrl::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

/// Adresse complète, jeton compris.
fn full(url: &FeedUrl) -> String {
    url.expose().expose().to_owned()
}

fn at(seconds: i64) -> Instant {
    Instant::from_unix_seconds(1_748_851_200 + seconds).unwrap()
}

fn calendar() -> CalendarId {
    CalendarId::new(4).unwrap()
}

fn link() -> FeedLinkId {
    FeedLinkId::new(9).unwrap()
}

#[test]
fn webcal_devient_https() {
    assert_eq!(
        full(&url("webcal://example.org/feed.ics")),
        "https://example.org/feed.ics"
    );
    assert_eq!(
        full(&url("WEBCALS://example.org/feed.ics")),
        "https://example.org/feed.ics"
    );
    assert_eq!(
        full(&url("https://example.org:8443/a/b.ics")),
        "https://example.org:8443/a/b.ics"
    );
    // Sans schéma : HTTPS ; sans chemin : la racine.
    assert_eq!(full(&url("  example.org ")), "https://example.org/");
    // Port 443 implicite.
    assert_eq!(
        full(&url("https://example.org:443/x")),
        "https://example.org/x"
    );
}

#[test]
fn la_requete_est_gardee_le_fragment_retire() {
    let feed = url(
        "webcal://calendar.example.com/ical/abc%40group/private-123/basic.ics?token=s3cr3t&lang=fr#top",
    );
    assert_eq!(
        full(&feed),
        "https://calendar.example.com/ical/abc%40group/private-123/basic.ics?token=s3cr3t&lang=fr"
    );
    // Espace et caractères hors ASCII encodés ; requête vide : absente.
    assert_eq!(
        full(&url("https://example.org/f.ics?q=été 1")),
        "https://example.org/f.ics?q=%C3%A9t%C3%A9%201"
    );
    assert_eq!(
        full(&url("https://example.org/f.ics?")),
        "https://example.org/f.ics"
    );
}

#[test]
fn adresses_refusees() {
    assert_eq!(FeedUrl::parse("   "), Err(FeedUrlError::Empty));
    assert_eq!(
        FeedUrl::parse("http://example.org/f.ics"),
        Err(FeedUrlError::NotHttps)
    );
    assert_eq!(
        FeedUrl::parse("ftp://example.org/f.ics"),
        Err(FeedUrlError::NotHttps)
    );
    assert_eq!(
        FeedUrl::parse("https://moi:secret@example.org/f.ics"),
        Err(FeedUrlError::UserInfo)
    );
    assert_eq!(
        FeedUrl::parse("https:///f.ics"),
        Err(FeedUrlError::InvalidHost)
    );
    assert_eq!(
        FeedUrl::parse("https://exa mple.org/f.ics"),
        Err(FeedUrlError::InvalidHost)
    );
    assert_eq!(
        FeedUrl::parse("https://example.org:0/f.ics"),
        Err(FeedUrlError::InvalidPort)
    );
    assert_eq!(
        FeedUrl::parse("https://example.org/../etc"),
        Err(FeedUrlError::InvalidPath)
    );
    assert_eq!(
        FeedUrl::parse("https://example.org/f.ics?a=\u{7}"),
        Err(FeedUrlError::InvalidQuery)
    );
    assert_eq!(
        FeedUrl::parse("https://example.org/f.ics?a=%zz"),
        Err(FeedUrlError::InvalidQuery)
    );
    assert_eq!(
        FeedUrl::parse(&format!(
            "https://example.org/{}",
            "a".repeat(MAX_FEED_URL_CHARS)
        )),
        Err(FeedUrlError::TooLong)
    );
}

#[test]
fn le_jeton_ne_sort_jamais_du_debug() {
    let feed = url("https://example.org:8443/private-s3cr3t/basic.ics?token=s3cr3t");
    let shown = format!("{feed:?}");
    assert!(!shown.contains("s3cr3t"), "{shown}");
    assert!(shown.contains("example.org:8443"), "{shown}");
    assert_eq!(feed.origin().to_string(), "https://example.org:8443");
    assert_eq!(feed.host().as_str(), "example.org");
    assert_eq!(feed.port(), 8443);
    assert_eq!(full(&feed.clone()), full(&feed));
}

#[test]
fn l_origine_se_stocke_sans_le_jeton_et_se_relit() {
    for (raw, shown) in [
        ("webcal://example.org/f.ics?token=s3cr3t", "example.org"),
        ("https://Example.org:8443/f.ics", "example.org:8443"),
        ("https://[2001:db8::1]:8443/f.ics", "[2001:db8::1]:8443"),
        ("https://[::1]/f.ics", "[::1]"),
    ] {
        let origin = url(raw).origin().clone();
        let stored = origin.to_string();
        assert!(!stored.contains("s3cr3t"), "{stored}");
        assert_eq!(FeedOrigin::parse(&stored), Some(origin.clone()), "{raw}");
        assert_eq!(origin.authority(), shown);
    }
    // Toute autre forme est refusée à la relecture.
    for stored in [
        "",
        "https://example.org/",
        "https://example.org/f.ics",
        "https://example.org?t=1",
        "webcal://example.org",
        "example.org",
        "https://example.org:443",
        "http://example.org",
    ] {
        assert_eq!(FeedOrigin::parse(stored), None, "{stored}");
    }
}

#[test]
fn le_lien_d_un_abonnement_est_range_au_trousseau_sous_son_identifiant() {
    assert_eq!(
        crate::ports::SecretKey::for_calendar_feed(link()).as_str(),
        "calendar-feed-link:9"
    );
    assert_eq!(FeedLinkId::new(0), None);
    assert_eq!(FeedLinkId::new(-1), None);
    assert_eq!(FeedFailure::LinkUnavailable.code(), "link_unavailable");
}

#[test]
fn redirections_en_https_seulement_et_limitees() {
    let feed = url("https://example.org/cal/feed.ics?t=1");
    assert_eq!(
        feed.redirect("https://cdn.example.net/x.ics?t=2", 0)
            .map(|u| full(&u)),
        Some("https://cdn.example.net/x.ics?t=2".to_owned())
    );
    assert_eq!(
        feed.redirect("/autre.ics", 0).map(|u| full(&u)),
        Some("https://example.org/autre.ics".to_owned())
    );
    assert_eq!(
        feed.redirect("voisin.ics?x=1", 0).map(|u| full(&u)),
        Some("https://example.org/cal/voisin.ics?x=1".to_owned())
    );
    assert_eq!(
        feed.redirect("//cdn.example.net/y.ics", 0)
            .map(|u| full(&u)),
        Some("https://cdn.example.net/y.ics".to_owned())
    );
    // Jamais en clair, ni vers un autre schéma, ni au-delà de la limite.
    assert_eq!(feed.redirect("http://example.org/x.ics", 0), None);
    assert_eq!(feed.redirect("webcal://example.org/x.ics", 0), None);
    assert_eq!(feed.redirect("", 0), None);
    assert_eq!(feed.redirect("/x.ics", MAX_FEED_REDIRECTS), None);
    assert!(feed.redirect("/x.ics", MAX_FEED_REDIRECTS - 1).is_some());
}

#[test]
fn validateurs_bornes_et_visibles() {
    let v = FeedValidators::new(Some(" \"abc\" "), Some("Wed, 21 Oct 2015 07:28:00 GMT"));
    assert_eq!(v.etag(), Some("\"abc\""));
    assert_eq!(v.last_modified(), Some("Wed, 21 Oct 2015 07:28:00 GMT"));
    // Vide, trop long, ou avec un caractère de contrôle : écarté.
    let v = FeedValidators::new(Some("a\r\nX-Injecte: 1"), Some(""));
    assert_eq!(v, FeedValidators::default());
    let long = "a".repeat(MAX_FEED_VALIDATOR_CHARS + 1);
    assert_eq!(FeedValidators::new(Some(&long), None).etag(), None);
    // Une ETag ne contient pas d'espace.
    assert_eq!(FeedValidators::new(Some("a b"), None).etag(), None);
}

#[test]
fn codes_des_echecs_stables() {
    for failure in FeedFailure::ALL {
        assert_eq!(FeedFailure::from_code(failure.code()), Some(failure));
    }
    assert_eq!(FeedFailure::from_code("inconnu"), None);
    assert_eq!(FeedFailure::NotICalendar.code(), "not_icalendar");
}

#[test]
fn echeance_du_rafraichissement() {
    let mut s = Subscription::new(
        calendar(),
        link(),
        url("https://example.org/f.ics").origin().clone(),
    );
    // Jamais essayé : tout de suite.
    assert_eq!(s.next_refresh(), None);
    assert!(s.refresh_due(at(0)));
    // Réussi : quatre heures après.
    s.last_attempt = Some(at(0));
    s.last_success = Some(at(0));
    assert_eq!(s.next_refresh(), Some(at(REFRESH_INTERVAL_SECONDS)));
    assert!(!s.refresh_due(at(REFRESH_INTERVAL_SECONDS - 1)));
    assert!(s.refresh_due(at(REFRESH_INTERVAL_SECONDS)));
    // Échoué : réessayé plus tôt.
    s.failure = Some(FeedFailure::Unreachable);
    assert_eq!(s.next_refresh(), Some(at(RETRY_INTERVAL_SECONDS)));
    assert!(!s.refresh_due(at(RETRY_INTERVAL_SECONDS - 1)));
    assert!(s.refresh_due(at(RETRY_INTERVAL_SECONDS)));
    // Horloge reculée avant le dernier essai : dû.
    assert!(s.refresh_due(at(-60)));
}

#[test]
fn prochain_reveil_du_rafraichissement() {
    assert_eq!(next_refresh_at(&[], at(0)), None);
    let mut done = Subscription::new(
        calendar(),
        link(),
        url("https://example.org/a.ics").origin().clone(),
    );
    done.last_attempt = Some(at(0));
    assert_eq!(
        next_refresh_at(std::slice::from_ref(&done), at(10)),
        Some(at(REFRESH_INTERVAL_SECONDS))
    );
    let mut failed = done.clone();
    failed.failure = Some(FeedFailure::Timeout);
    assert_eq!(
        next_refresh_at(&[done.clone(), failed], at(10)),
        Some(at(RETRY_INTERVAL_SECONDS))
    );
    // Un abonnement dû : maintenant.
    let fresh = Subscription::new(
        calendar(),
        link(),
        url("https://example.org/b.ics").origin().clone(),
    );
    assert_eq!(next_refresh_at(&[done, fresh], at(10)), Some(at(10)));
}

#[test]
fn une_meme_adresse_s_ecrit_d_une_seule_facon() {
    // Le stockage reconnaît un abonnement en double à l'empreinte de
    // l'adresse mise en forme : ses variantes d'écriture doivent donner la
    // même adresse.
    let canonical = url("https://example.org/f.ics?t=1");
    for variant in [
        "webcal://example.org/f.ics?t=1",
        "WEBCALS://EXAMPLE.org:443/f.ics?t=1#haut",
        "  example.org/f.ics?t=1 ",
    ] {
        assert_eq!(url(variant), canonical, "{variant}");
        assert_eq!(full(&url(variant)), full(&canonical), "{variant}");
    }
    assert_ne!(url("https://example.org/f.ics?t=2"), canonical);
}

#[test]
fn nom_saisi_ou_nom_d_hote() {
    let feed = url("webcal://calendrier.example.org/f.ics");
    assert_eq!(
        subscription_name("  Fériés ", &feed).unwrap().as_str(),
        "Fériés"
    );
    assert_eq!(
        subscription_name("", &feed).unwrap().as_str(),
        "calendrier.example.org"
    );
    assert_eq!(
        subscription_name("a\nb", &feed),
        Err(CalendarError::InvalidCharacter)
    );
}

fn object(uid: &str, title: &str) -> CalendarObject {
    let mut input = EventInput::new(uid, EventTime::Date(day(2025, 6, 2)));
    input.title = title.to_owned();
    CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()
}

#[test]
fn un_objet_par_uid_dans_un_flux() {
    let decoded = DecodedCalendar {
        tasks: Default::default(),
        method: None,
        objects: vec![
            object("a", "premier"),
            object("b", "b"),
            object("a", "doublon"),
        ],
        skipped: 0,
    };
    let kept = feed_objects(decoded);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].uid(), "a");
    assert_eq!(
        kept[0].master().map(|e| e.input().title.as_str()),
        Some("premier")
    );
}

#[test]
fn un_flux_illisible_garde_sa_cause() {
    assert_eq!(
        FeedFailure::from(CalendarCodecError::NotICalendar),
        FeedFailure::NotICalendar
    );
    assert_eq!(
        FeedFailure::from(CalendarCodecError::TooManyEvents),
        FeedFailure::TooManyEvents
    );
    assert_eq!(
        FeedFailure::from(CalendarCodecError::TooLarge),
        FeedFailure::TooLarge
    );
}

#[test]
fn un_agenda_abonne_est_en_lecture_seule() {
    let other = CalendarId::new(9).unwrap();
    let subscriptions = [Subscription::new(
        calendar(),
        link(),
        url("https://example.org/f.ics").origin().clone(),
    )];
    assert!(is_read_only(calendar(), &subscriptions));
    assert!(!is_read_only(other, &subscriptions));
    assert!(!is_read_only(calendar(), &[]));
}

#[test]
fn un_lien_dans_la_requete_n_est_pas_un_schema() {
    assert_eq!(
        full(&url("example.org/f.ics?retour=https://autre.example/")),
        "https://example.org/f.ics?retour=https://autre.example/"
    );
    let feed = url("https://example.org/cal/f.ics");
    assert_eq!(
        feed.redirect("/g.ics?retour=http://autre.example/", 0)
            .map(|u| full(&u)),
        Some("https://example.org/g.ics?retour=http://autre.example/".to_owned())
    );
}

#[test]
fn les_rappels_d_un_flux_ne_sont_jamais_repris() {
    let reminded = |uid: &str, recurrence: Option<EventTime>| {
        let mut input = EventInput::new(uid, EventTime::Date(day(2025, 6, 2)));
        input.recurrence_id = recurrence;
        input.reminders = vec![crate::calendar::reminder::Reminder::before_start(15).unwrap()];
        Event::new(input, &ZoneTable).unwrap()
    };
    let series = CalendarObject::new(
        Some(reminded("a", None)),
        vec![reminded("a", Some(EventTime::Date(day(2025, 6, 9))))],
    )
    .unwrap();
    let decoded = DecodedCalendar {
        tasks: Default::default(),
        method: None,
        objects: vec![series],
        skipped: 0,
    };
    let kept = feed_objects(decoded);
    let events: Vec<&Event> = kept[0]
        .master()
        .into_iter()
        .chain(kept[0].overrides())
        .collect();
    assert_eq!(events.len(), 2);
    for event in events {
        assert!(
            event.input().reminders.is_empty(),
            "{:?}",
            event.input().reminders
        );
    }
}

#[test]
fn une_adresse_ipv6_litterale_se_relit() {
    let feed = url("https://[2001:db8::1]:8443/f.ics?t=1");
    assert_eq!(feed.origin().to_string(), "https://[2001:db8::1]:8443");
    assert_eq!(url(&full(&feed)), feed);
    let default_port = url("webcal://[::1]/f.ics");
    assert_eq!(default_port.origin().to_string(), "https://[::1]");
    assert_eq!(url(&full(&default_port)), default_port);
}

#[test]
fn une_redirection_publique_ne_mene_pas_au_reseau_local() {
    let public = url("https://example.org/f.ics");
    for local in [
        "https://127.0.0.1/f.ics",
        "https://10.0.0.2/f.ics",
        "https://192.168.1.1:8443/f.ics",
        "https://169.254.169.254/latest",
        "https://[::1]/f.ics",
        "https://[fe80::1]/f.ics",
        "https://[fd00::1]/f.ics",
        "https://[::ffff:127.0.0.1]/f.ics",
    ] {
        assert_eq!(public.redirect(local, 0), None, "{local}");
    }
    // Une autre adresse publique reste permise.
    assert!(public.redirect("https://93.184.216.34/f.ics", 0).is_some());
    // Un flux déjà local (choisi par l'utilisateur) peut rester local.
    let lan = url("https://192.168.1.10/f.ics");
    assert!(lan.redirect("https://192.168.1.11/g.ics", 0).is_some());
    assert!(lan.redirect("/g.ics", 0).is_some());
}

/// Un navigateur (WHATWG) lit comme une adresse IPv4 tout hôte dont le
/// dernier label est un nombre : `2130706433`, `127.1` ou `0x7f000001`
/// mènent à 127.0.0.1. Seule l'écriture pointée complète, qui se
/// vérifie, est permise.
#[test]
fn un_hote_qui_se_termine_par_un_nombre_doit_etre_une_ipv4_complete() {
    for raw in [
        "https://2130706433/f.ics",
        "https://127.1/f.ics",
        "https://127.0.1/f.ics",
        "https://0x7f000001/f.ics",
        "https://0x7f.0.0.1/f.ics",
        "https://0X7F.1/f.ics",
        "https://017700000001/f.ics",
        "https://0177.0.0.1/f.ics",
        "https://127.0.0.01/f.ics",
        "https://example.0x1/f.ics",
        "https://example.42/f.ics",
        "https://256.0.0.1/f.ics",
        "https://1.2.3.4.5/f.ics",
        "https://0x/f.ics",
    ] {
        assert_eq!(FeedUrl::parse(raw), Err(FeedUrlError::InvalidHost), "{raw}");
    }
    for raw in [
        "https://93.184.216.34/f.ics",
        "https://127.0.0.1/f.ics",
        "https://example.org/f.ics",
        "https://x0.example/f.ics",
        "https://0x.example/f.ics",
        "https://42.example/f.ics",
        "https://cal.example.org./f.ics",
    ] {
        assert!(FeedUrl::parse(raw).is_ok(), "{raw}");
    }
    // Ni en redirection.
    let public = url("https://example.org/f.ics");
    for local in [
        "https://2130706433/f.ics",
        "https://127.1/f.ics",
        "https://0x7f000001/f.ics",
    ] {
        assert_eq!(public.redirect(local, 0), None, "{local}");
    }
}

/// Après la première réponse, les redirections d'un flux public ne
/// mènent qu'à des adresses publiques (vérifiées à la résolution des
/// noms) ; un flux local, ou servi depuis le réseau local (nom
/// d'intranet, mandataire local), garde ses redirections libres.
#[test]
fn les_redirections_d_un_flux_public_restent_publiques() {
    let ip = |raw: &str| raw.parse::<IpAddr>().unwrap();
    let public = url("https://example.org/f.ics");
    assert!(public.redirects_stay_public(Some(ip("93.184.216.34")), false));
    assert!(public.redirects_stay_public(None, false), "pair inconnu");
    assert!(!public.redirects_stay_public(Some(ip("10.0.0.2")), false));
    assert!(!public.redirects_stay_public(Some(ip("::1")), false));
    for local in [
        "https://192.168.1.10/f.ics",
        "https://localhost:8443/f.ics",
        "https://cal.localhost/f.ics",
    ] {
        assert!(
            !url(local).redirects_stay_public(Some(ip("93.184.216.34")), false),
            "{local}"
        );
    }
}

/// Derrière un mandataire, l'adresse de la première réponse est celle du
/// mandataire, même publique : les redirections passent par lui, jamais
/// en direct (l'adresse réelle de l'utilisateur ne fuit pas).
#[test]
fn derriere_un_mandataire_les_redirections_ne_passent_pas_en_direct() {
    let ip = |raw: &str| raw.parse::<IpAddr>().unwrap();
    let public = url("https://example.org/f.ics");
    assert!(!public.redirects_stay_public(Some(ip("93.184.216.34")), true));
    assert!(!public.redirects_stay_public(None, true), "pair inconnu");
    assert!(!public.redirects_stay_public(Some(ip("10.0.0.2")), true));
}

/// `localhost` et ses sous-domaines désignent la machine elle-même : un
/// flux public n'y redirige pas.
#[test]
fn une_redirection_publique_ne_mene_pas_a_localhost() {
    let public = url("https://example.org/f.ics");
    for local in [
        "https://localhost/f.ics",
        "https://LOCALHOST:8443/f.ics",
        "https://localhost./f.ics",
        "https://cal.localhost/f.ics",
    ] {
        assert_eq!(public.redirect(local, 0), None, "{local}");
    }
    // Un flux sur la machine (choisi par l'utilisateur) peut y rester.
    let here = url("https://localhost:8443/f.ics");
    assert!(here.redirect("https://localhost:9443/g.ics", 0).is_some());
    assert!(here.redirect("/g.ics", 0).is_some());
    let lan = url("https://192.168.1.10/f.ics");
    assert!(lan.redirect("https://localhost/g.ics", 0).is_some());
}

#[test]
fn les_validateurs_ne_suivent_pas_un_changement_d_origine() {
    let validators = FeedValidators::new(Some("\"1\""), Some("Wed, 21 Oct 2015 07:28:00 GMT"));
    let from = url("https://example.org/f.ics");
    assert_eq!(
        validators.toward(&from, &url("https://example.org/g.ics")),
        validators
    );
    assert_eq!(
        validators.toward(&from, &url("https://example.org:8443/f.ics")),
        FeedValidators::default()
    );
    assert_eq!(
        validators.toward(&from, &url("https://autre.example/f.ics")),
        FeedValidators::default()
    );
}
