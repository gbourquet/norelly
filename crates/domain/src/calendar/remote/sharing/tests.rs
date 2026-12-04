use super::*;
use crate::calendar::agenda::CalendarId;
use crate::calendar::remote::CollectionState;

fn url(raw: &str) -> DavUrl {
    DavUrl::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn id(raw: &str) -> ShareeId {
    ShareeId::parse(raw).unwrap_or_else(|| panic!("{raw}"))
}

fn sharee(raw: &str, access: ShareAccess) -> Sharee {
    Sharee {
        id: id(raw),
        name: String::new(),
        access,
        status: ShareStatus::Accepted,
    }
}

fn shares(sharees: Vec<Sharee>) -> CalendarShares {
    CalendarShares {
        dialect: Some(ShareDialect::CalendarServer),
        shared_with_me: false,
        sharees,
        omitted: 0,
    }
}

fn link(path: &str, writable: bool) -> RemoteCalendarLink {
    RemoteCalendarLink {
        calendar: CalendarId::new(1).unwrap_or_else(|| panic!("id")),
        url: url(&format!("https://dav.example.com{path}")),
        writable,
        supports_sync: true,
        state: CollectionState::default(),
        linked_at: 0,
    }
}

fn remote(path: &str, events: bool) -> RemoteCalendar {
    RemoteCalendar {
        url: url(&format!("https://dav.example.com{path}")),
        name: "Agenda".into(),
        color: None,
        events,
        tasks: false,
        writable: true,
        supports_sync: true,
    }
}

fn service(calendars: Vec<RemoteCalendar>) -> CalDavService {
    CalDavService {
        principal: url("https://dav.example.com/dav/principals/moi/"),
        calendars,
        default_calendar: None,
    }
}

#[test]
fn access_codes_round_trip() {
    for access in [ShareAccess::Read, ShareAccess::ReadWrite] {
        assert_eq!(ShareAccess::parse(access.as_str()), Some(access));
    }
    assert_eq!(ShareAccess::parse("admin"), None);
}

#[test]
fn sharee_ids_are_validated_and_canonical() {
    assert_eq!(
        id("MAILTO:Anne@Example.COM").as_str(),
        "mailto:Anne@example.com"
    );
    assert_eq!(
        id("mailto:anne@example.com").address(),
        Some(address("anne@example.com"))
    );
    assert_eq!(
        id("principal:principals/users/bob").as_str(),
        "principal:principals/users/bob"
    );
    assert_eq!(id("principal:principals/users/bob").address(), None);
    assert_eq!(id("/principals/%7Ebob/").as_str(), "/principals/~bob/");
    for refused in [
        "",
        "mailto:",
        "mailto:pas une adresse",
        "principal:",
        "principal:a/../b",
        "principal:a b",
        "https://evil.example/x",
        "/a/../b",
        "bob",
    ] {
        assert_eq!(ShareeId::parse(refused), None, "{refused:?}");
    }
    assert_eq!(
        ShareeId::parse(&format!("principal:{}", "a".repeat(MAX_DAV_URL_CHARS + 1))),
        None
    );
}

#[test]
fn sharee_names_are_cleaned() {
    let s = Sharee::read(
        "mailto:anne@example.com",
        "  Anne\u{202e}\n Martin ",
        ShareAccess::Read,
        ShareStatus::Pending,
    )
    .unwrap_or_else(|| panic!("personne"));
    assert_eq!(s.name, "Anne Martin");
    assert_eq!(
        Sharee::read("ftp:x", "", ShareAccess::Read, ShareStatus::Pending),
        None
    );
}

#[test]
fn sharee_names_imitating_an_address_or_naming_a_domain_are_not_shown() {
    let read = |id: &str, name: &str| {
        Sharee::read(id, name, ShareAccess::Read, ShareStatus::Accepted)
            .unwrap_or_else(|| panic!("personne"))
            .name
    };
    // Nom qui ferait passer la personne pour une autre : jamais montré.
    assert_eq!(
        read("mailto:pirate@x.example", "Alice <alice@entreprise.fr>"),
        ""
    );
    assert_eq!(read("principal:/u/p", "alice(at)entreprise.fr"), "");
    // Nom de domaine : gardé quand l'adresse s'affiche à côté, écarté
    // sinon.
    assert_eq!(
        read("mailto:anne@banque.fr", "Anne (banque.fr)"),
        "Anne (banque.fr)"
    );
    assert_eq!(read("principal:/u/p", "Service securite.banque.fr"), "");
    assert_eq!(read("principal:/u/p", "Anne Martin"), "Anne Martin");
}

#[test]
fn sharees_are_deduplicated_and_bounded() {
    let mut read = vec![
        Some(sharee("mailto:a@example.com", ShareAccess::Read)),
        None,
        Some(sharee("MAILTO:a@EXAMPLE.com", ShareAccess::ReadWrite)),
    ];
    for n in 0..MAX_SHAREES + 5 {
        read.push(Some(sharee(
            &format!("mailto:p{n}@example.com"),
            ShareAccess::Read,
        )));
    }
    let total = read.len();
    let (kept, omitted) = bounded_sharees(read);
    assert_eq!(kept.len(), MAX_SHAREES);
    assert_eq!(kept[0].access, ShareAccess::Read, "premier gardé");
    assert_eq!(omitted, total - MAX_SHAREES);
}

#[test]
fn only_linked_writable_calendars_can_be_shared() {
    assert_eq!(
        sharing_available(None),
        Err(SharingUnavailable::NotSynchronized)
    );
    assert_eq!(
        sharing_available(Some(&link("/c/", false))),
        Err(SharingUnavailable::NotOwner)
    );
    assert_eq!(sharing_available(Some(&link("/c/", true))), Ok(()));
}

#[test]
fn server_must_announce_sharing_for_own_calendar() {
    let mut s = shares(Vec::new());
    assert_eq!(server_sharing(&s), Ok(ShareDialect::CalendarServer));
    s.dialect = None;
    assert_eq!(server_sharing(&s), Err(SharingUnavailable::NotSupported));
    s.dialect = Some(ShareDialect::OwnCloud);
    s.shared_with_me = true;
    assert_eq!(server_sharing(&s), Err(SharingUnavailable::NotOwner));
}

#[test]
fn a_calendar_of_another_principal_is_shared_with_me() {
    // Agenda partagé en lecture-écriture sur Nextcloud : sans marque
    // `shared`, mais son propriétaire n'est pas l'utilisateur.
    let calendar =
        url("https://cloud.example.com/remote.php/dav/calendars/alice/famille_shared_by_anne/");
    let alice = Some("/remote.php/dav/principals/users/alice/");
    assert!(owned_by_someone_else(
        &calendar,
        Some("/remote.php/dav/principals/users/anne"),
        alice
    ));
    // Même principal, écrit autrement : chemin complet, `/` final, `@`
    // encodé ou non, adresse complète.
    for owner in [
        "/remote.php/dav/principals/users/alice",
        "https://cloud.example.com/remote.php/dav/principals/users/alice/",
        "/remote.php/dav/principals/users/%61lice/",
    ] {
        assert!(
            !owned_by_someone_else(&calendar, Some(owner), alice),
            "{owner}"
        );
    }
    let fastmail = url("https://caldav.fastmail.com/dav/calendars/user/moi@fastmail.com/perso/");
    assert!(!owned_by_someone_else(
        &fastmail,
        Some("/dav/principals/user/moi%40fastmail.com/"),
        Some("/dav/principals/user/moi@fastmail.com/"),
    ));
    // Rien ne le montre : l'un des deux absent ou illisible.
    assert!(!owned_by_someone_else(&calendar, None, alice));
    assert!(!owned_by_someone_else(&calendar, Some("/p/anne/"), None));
    assert!(!owned_by_someone_else(&calendar, Some(""), alice));
    assert!(!owned_by_someone_else(
        &calendar,
        Some("https://evil.example/p/anne/"),
        alice
    ));
}

#[test]
fn inviting_new_person_sets_access_by_address() {
    let s = shares(Vec::new());
    assert_eq!(
        invite(&s, &[], &address("bob@example.com"), ShareAccess::ReadWrite),
        Ok(ShareChange::Set {
            sharee: id("mailto:bob@example.com"),
            access: ShareAccess::ReadWrite,
        })
    );
}

#[test]
fn inviting_known_person_changes_access_with_server_id() {
    let s = shares(vec![sharee("mailto:Bob@example.com", ShareAccess::Read)]);
    assert_eq!(
        invite(&s, &[], &address("bob@EXAMPLE.com"), ShareAccess::ReadWrite),
        Ok(ShareChange::Set {
            sharee: id("mailto:Bob@example.com"),
            access: ShareAccess::ReadWrite,
        })
    );
}

#[test]
fn inviting_own_address_is_refused() {
    let s = shares(Vec::new());
    assert_eq!(
        invite(
            &s,
            &[address("Moi@example.com")],
            &address("moi@example.com"),
            ShareAccess::Read
        ),
        Err(ShareError::OwnAddress)
    );
}

#[test]
fn inviting_beyond_bound_is_refused_but_changes_are_not() {
    let full: Vec<Sharee> = (0..MAX_SHAREES)
        .map(|n| sharee(&format!("mailto:p{n}@example.com"), ShareAccess::Read))
        .collect();
    let s = shares(full);
    assert_eq!(
        invite(&s, &[], &address("new@example.com"), ShareAccess::Read),
        Err(ShareError::TooManySharees)
    );
    assert!(invite(&s, &[], &address("p3@example.com"), ShareAccess::ReadWrite).is_ok());
}

#[test]
fn only_listed_sharees_can_be_removed() {
    let s = shares(vec![
        sharee("mailto:bob@example.com", ShareAccess::Read),
        sharee("principal:principals/users/eve", ShareAccess::Read),
    ]);
    assert_eq!(
        removal(&s, "principal:principals/users/eve"),
        Ok(ShareChange::Remove(id("principal:principals/users/eve")))
    );
    assert_eq!(
        removal(&s, "mailto:mallory@example.com"),
        Err(ShareError::UnknownSharee)
    );
}

fn raw_invitation(uid: &str, calendar: &str) -> RawInvitation {
    RawInvitation {
        uid: uid.into(),
        calendar: calendar.into(),
        sharee: "mailto:moi@example.com".into(),
        owner: Some("mailto:anne@example.com".into()),
        owner_name: "Anne\u{0}".into(),
        name: " Famille ".into(),
        access: Some(ShareAccess::ReadWrite),
        status: None,
    }
}

#[test]
fn invitations_are_revalidated() {
    let base = url("https://dav.example.com/dav/notifications/moi/");
    let origin = SecretOrigin::of(&url("https://dav.example.com/"));
    let read = read_invitation(
        &raw_invitation("u1", "/dav/calendars/anne/famille"),
        ShareDialect::CalendarServer,
        &origin,
        &base,
    )
    .unwrap_or_else(|| panic!("invitation"));
    assert_eq!(
        read.calendar,
        url("https://dav.example.com/dav/calendars/anne/famille/")
    );
    assert_eq!(read.owner, Some(address("anne@example.com")));
    assert_eq!(read.owner_name, "Anne");
    assert_eq!(read.name, "Famille");
    assert_eq!(read.status, ShareStatus::Pending);
    assert_eq!(read.access, ShareAccess::ReadWrite);

    // Adresse hors de l'origine, identifiant ou personne invalides.
    for refused in [
        raw_invitation("u1", "https://evil.example/cal/"),
        raw_invitation("u 1", "/cal/"),
        raw_invitation("", "/cal/"),
        RawInvitation {
            sharee: "moi".into(),
            ..raw_invitation("u1", "/cal/")
        },
    ] {
        assert_eq!(
            read_invitation(&refused, ShareDialect::CalendarServer, &origin, &base),
            None,
            "{refused:?}"
        );
    }

    // Droit absent : lecture seule.
    let read_only = read_invitation(
        &RawInvitation {
            access: None,
            ..raw_invitation("u2", "/cal/")
        },
        ShareDialect::OwnCloud,
        &origin,
        &base,
    )
    .unwrap_or_else(|| panic!("invitation"));
    assert_eq!(read_only.access, ShareAccess::Read);
}

#[test]
fn inviter_name_imitating_an_address_is_dropped() {
    let base = url("https://dav.example.com/dav/notifications/moi/");
    let origin = SecretOrigin::of(&url("https://dav.example.com/"));
    let read = |owner: Option<&str>, owner_name: &str| {
        read_invitation(
            &RawInvitation {
                owner: owner.map(Into::into),
                owner_name: owner_name.into(),
                ..raw_invitation("u1", "/cal/")
            },
            ShareDialect::CalendarServer,
            &origin,
            &base,
        )
        .unwrap_or_else(|| panic!("invitation"))
        .owner_name
    };
    let anne = Some("mailto:anne@example.com");
    // Un nom ordinaire est gardé, avec ou sans adresse.
    assert_eq!(read(anne, "Anne Martin"), "Anne Martin");
    assert_eq!(read(None, "Anne Martin"), "Anne Martin");
    // Un nom qui imite une adresse est écarté : l'adresse seule s'affiche.
    assert_eq!(read(anne, "patron@banque.fr"), "");
    assert_eq!(read(anne, "patron (at) banque point fr"), "");
    assert_eq!(read(None, "<patron@banque.fr>"), "");
    // Un nom de domaine passe à côté de l'adresse, qui le dément ; sans
    // adresse, il pourrait passer pour l'invitant réel.
    assert_eq!(read(anne, "Service banque.fr"), "Service banque.fr");
    assert_eq!(read(None, "Service banque.fr"), "");
}

#[test]
fn only_pending_invitations_are_shown_once() {
    let base = url("https://dav.example.com/n/");
    let origin = SecretOrigin::of(&base);
    let read = |uid: &str, cal: &str, status| {
        read_invitation(
            &RawInvitation {
                status,
                ..raw_invitation(uid, cal)
            },
            ShareDialect::CalendarServer,
            &origin,
            &base,
        )
        .unwrap_or_else(|| panic!("invitation"))
    };
    let all = vec![
        read("a", "/c/1/", None),
        read("a", "/c/2/", None),
        read("b", "/c/1/", None),
        read("c", "/c/3/", Some(ShareStatus::Accepted)),
        read("d", "/c/4/", Some(ShareStatus::Pending)),
    ];
    let pending = pending_invitations(all);
    let uids: Vec<&str> = pending.iter().map(|i| i.uid.as_str()).collect();
    assert_eq!(uids, ["a", "d"]);

    let many: Vec<ShareInvitation> = (0..MAX_SHARE_INVITATIONS + 3)
        .map(|n| read(&format!("u{n}"), &format!("/c/{n}/"), None))
        .collect();
    assert_eq!(pending_invitations(many).len(), MAX_SHARE_INVITATIONS);
}

#[test]
fn accepted_calendar_is_the_one_designated_by_server() {
    let s = service(vec![
        remote("/c/mine/", true),
        remote("/c/shared/", true),
        remote("/c/other/", true),
    ]);
    let linked = [link("/c/mine/", true)];
    assert_eq!(
        accepted_calendar(&s, Some(&url("https://dav.example.com/c/shared")), &linked),
        Some(remote("/c/shared/", true))
    );
    // Déjà relié : rien à relier.
    assert_eq!(
        accepted_calendar(&s, Some(&url("https://dav.example.com/c/mine/")), &linked),
        None
    );
}

#[test]
fn without_designation_only_a_single_new_calendar_is_linked() {
    let linked = [link("/c/mine/", true)];
    let one = service(vec![
        remote("/c/mine/", true),
        remote("/c/shared/", true),
        remote("/c/tasks/", false),
    ]);
    assert_eq!(
        accepted_calendar(&one, None, &linked),
        Some(remote("/c/shared/", true))
    );
    let two = service(vec![remote("/c/a/", true), remote("/c/b/", true)]);
    assert_eq!(accepted_calendar(&two, None, &linked), None, "ambigu");
}

#[test]
fn accepted_calendar_respects_calendar_bound() {
    let linked: Vec<RemoteCalendarLink> = (0..MAX_REMOTE_CALENDARS)
        .map(|n| link(&format!("/c/{n}/"), true))
        .collect();
    let s = service(vec![remote("/c/shared/", true)]);
    assert_eq!(
        accepted_calendar(&s, Some(&url("https://dav.example.com/c/shared/")), &linked),
        None
    );
}

fn unnamed_invitation(owner: Option<&str>, owner_name: &str) -> ShareInvitation {
    ShareInvitation {
        uid: InviteUid::parse("uid-1").unwrap_or_else(|| panic!("uid")),
        dialect: ShareDialect::CalendarServer,
        calendar: url("https://dav.example.com:8443/dav/calendars/bob/team/"),
        sharee: id("mailto:alice@example.com"),
        owner: owner.map(address),
        owner_name: owner_name.to_owned(),
        name: String::new(),
        access: ShareAccess::Read,
        status: ShareStatus::Pending,
    }
}

fn shared_name(invitation: &ShareInvitation) -> String {
    shared_calendar_name(invitation)
        .unwrap_or_else(|| panic!("nom attendu"))
        .as_str()
        .to_owned()
}

#[test]
fn an_unnamed_shared_calendar_is_named_after_its_inviter() {
    assert_eq!(
        shared_name(&unnamed_invitation(Some("bob@example.org"), "Bob Martin")),
        "Bob Martin (bob@example.org)"
    );
    assert_eq!(
        shared_name(&unnamed_invitation(None, "Bob Martin")),
        "Bob Martin"
    );
    assert_eq!(
        shared_name(&unnamed_invitation(Some("bob@example.org"), "")),
        "bob@example.org"
    );
    // Personne de connu : l'hôte de l'agenda.
    assert_eq!(
        shared_name(&unnamed_invitation(None, "")),
        "dav.example.com:8443"
    );
}

#[test]
fn a_long_inviter_name_is_shortened_but_the_address_kept_whole() {
    let long_address = format!("{}@{}.example.org", "b".repeat(40), "d".repeat(20));
    let name = "N".repeat(MAX_CALENDAR_NAME_CHARS);
    let got = shared_name(&unnamed_invitation(Some(&long_address), &name));
    assert_eq!(got.chars().count(), MAX_CALENDAR_NAME_CHARS);
    assert!(got.ends_with(&format!("… ({long_address})")), "{got}");
    assert!(got.starts_with("NNN"), "{got}");
    // Un nom seul trop long (lu tel quel) : raccourci.
    let alone = shared_name(&unnamed_invitation(None, &"N".repeat(150)));
    assert_eq!(alone.chars().count(), MAX_CALENDAR_NAME_CHARS);
    assert!(alone.ends_with('…'), "{alone}");
}

#[test]
fn a_too_long_address_keeps_only_its_domain() {
    // Partie locale qui, raccourcie, se lirait comme une autre adresse.
    let local = format!("{}john.doe", "b".repeat(56));
    let domain = format!("{}.example.org", "d".repeat(40));
    let long_address = format!("{local}@{domain}");
    for owner_name in ["", "Bob Martin"] {
        let got = shared_name(&unnamed_invitation(Some(&long_address), owner_name));
        // Aucune partie locale tronquée : seul le domaine, entier.
        assert_eq!(got, format!("…@{domain}"));
    }
}

#[test]
fn a_too_long_domain_is_cut_between_its_labels() {
    let local = "b".repeat(64);
    let domain = format!("{}.{}.example.org", "d".repeat(60), "e".repeat(60));
    let long_address = format!("{local}@{domain}");
    for owner_name in ["", "Bob Martin"] {
        let got = shared_name(&unnamed_invitation(Some(&long_address), owner_name));
        assert!(got.chars().count() <= MAX_CALENDAR_NAME_CHARS, "{got}");
        // Les derniers labels du domaine, entiers ; ni partie locale ni
        // label coupé.
        assert_eq!(got, format!("…{}.example.org", "e".repeat(60)));
    }
}

#[test]
fn a_too_long_host_is_cut_between_its_labels() {
    let mut invitation = unnamed_invitation(None, "");
    let host = format!("{}.{}.example.org", "d".repeat(60), "e".repeat(60));
    invitation.calendar = url(&format!("https://{host}/dav/calendars/bob/team/"));
    assert_eq!(
        shared_name(&invitation),
        format!("…{}.example.org", "e".repeat(60))
    );
}

/// Nom de l'invitant lu dans une invitation de `owner` (adresse connue ou
/// non).
fn owner_name(owner: Option<&str>, name: &str) -> String {
    read_invitation(
        &RawInvitation {
            owner: owner.map(Into::into),
            owner_name: name.into(),
            ..raw_invitation("u1", "/cal/")
        },
        ShareDialect::CalendarServer,
        &SecretOrigin::of(&url("https://dav.example.com/")),
        &url("https://dav.example.com/n/"),
    )
    .unwrap_or_else(|| panic!("invitation"))
    .owner_name
}

#[test]
fn names_without_anything_visible_are_empty() {
    let sharee = |name: &str| {
        Sharee::read(
            "principal:/u/p",
            name,
            ShareAccess::Read,
            ShareStatus::Accepted,
        )
        .unwrap_or_else(|| panic!("personne"))
        .name
    };
    // Remplissages hangûl, braille vide, liant de graphème, étiquettes,
    // marques combinantes seules : rien à lire, l'identifiant ou
    // l'adresse s'affiche à la place.
    for blank in [
        "\u{3164}",
        "\u{115F}\u{1160}",
        "\u{2800}",
        "\u{FFA0}",
        "\u{034F}",
        "\u{E0041}\u{E0042}",
        "\u{0301}",
        " \u{3164} \u{0301}\u{0308} ",
    ] {
        assert_eq!(sharee(blank), "", "{blank:?}");
        assert_eq!(owner_name(None, blank), "", "{blank:?}");
        assert_eq!(
            owner_name(Some("mailto:anne@example.com"), blank),
            "",
            "{blank:?}"
        );
    }
    // Une marque attachée à une lettre fait partie du nom.
    assert_eq!(sharee("Zoe\u{0308}"), "Zoe\u{0308}");
    assert_eq!(owner_name(None, "Hồ Chí Minh"), "Hồ Chí Minh");
}

#[test]
fn a_blank_inviter_name_falls_back_to_the_address_or_the_host() {
    let invitation = |owner: Option<&str>| {
        read_invitation(
            &RawInvitation {
                owner: owner.map(Into::into),
                owner_name: "\u{3164}".into(),
                name: String::new(),
                ..raw_invitation("u1", "/cal/")
            },
            ShareDialect::CalendarServer,
            &SecretOrigin::of(&url("https://dav.example.com/")),
            &url("https://dav.example.com/n/"),
        )
        .unwrap_or_else(|| panic!("invitation"))
    };
    let name = |i: &ShareInvitation| shared_calendar_name(i).map(|n| n.as_str().to_owned());
    assert_eq!(
        name(&invitation(Some("mailto:anne@example.com"))).as_deref(),
        Some("anne@example.com")
    );
    assert_eq!(name(&invitation(None)).as_deref(), Some("dav.example.com"));
}

#[test]
fn joiners_and_selectors_do_not_hide_an_address_or_a_domain() {
    let sharee = |id: &str, name: &str| {
        Sharee::read(id, name, ShareAccess::Read, ShareStatus::Accepted)
            .unwrap_or_else(|| panic!("personne"))
            .name
    };
    let anne = Some("mailto:anne@example.com");
    for imitation in [
        "alice\u{200D}@entreprise.fr",
        "support a\u{200D}t banque.fr",
    ] {
        assert_eq!(
            sharee("mailto:anne@example.com", imitation),
            "",
            "{imitation:?}"
        );
        assert_eq!(owner_name(anne, imitation), "", "{imitation:?}");
    }
    for domain in ["banque\u{200D}.fr", "Banque.f\u{FE0F}r"] {
        assert_eq!(sharee("principal:/u/p", domain), "", "{domain:?}");
        assert_eq!(owner_name(None, domain), "", "{domain:?}");
    }
}

#[test]
fn an_invited_calendar_name_imitating_an_address_is_dropped() {
    let calendar_name = |name: &str| {
        read_invitation(
            &RawInvitation {
                name: name.into(),
                ..raw_invitation("u1", "/cal/")
            },
            ShareDialect::CalendarServer,
            &SecretOrigin::of(&url("https://dav.example.com/")),
            &url("https://dav.example.com/n/"),
        )
        .unwrap_or_else(|| panic!("invitation"))
        .name
    };
    assert_eq!(calendar_name("patron@banque.fr"), "");
    assert_eq!(calendar_name("Agenda <patron@banque.fr>"), "");
    assert_eq!(calendar_name("patron (at) banque point fr"), "");
    // Un nom de domaine reste admis pour un agenda.
    assert_eq!(
        calendar_name("Jours fériés fr.wikipedia.org"),
        "Jours fériés fr.wikipedia.org"
    );
}
