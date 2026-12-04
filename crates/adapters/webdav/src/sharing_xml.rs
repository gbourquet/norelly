//! Corps XML du partage d'un agenda (extension de partage de
//! CalendarServer, et sa forme ownCloud de Nextcloud) et lecture des
//! réponses : partage d'un agenda (`invite`, `allowed-sharing-modes`),
//! boîte de notifications d'un principal, invitation reçue
//! (`invite-notification`), réponse à une invitation (`shared-as`).
//!
//! Une réponse est une donnée hostile, lue comme dans [`crate::xml`] :
//! taille bornée par l'appelant, profondeur bornée ([`MAX_XML_DEPTH`]),
//! nombre d'éléments borné ([`MAX_XML_NODES`]), DTD refusée, seules les
//! références de caractère et les cinq entités prédéfinies admises. Les
//! éléments sont reconnus par leur espace de noms et leur nom local. Ce
//! module ne valide rien : les adresses et personnes lues sont revalidées
//! par le domaine (`calendar::remote::sharing`).

use norelly_domain::calendar::remote::MAX_XML_DEPTH;
use norelly_domain::calendar::remote::sharing::{
    RawInvitation, ShareAccess, ShareChange, ShareDialect, ShareInvitation, ShareStatus,
};
use norelly_domain::ports::CalDavError;
use quick_xml::NsReader;
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;

/// Espace de noms WebDAV.
pub const DAV: &str = "DAV:";
/// Espace de noms CalDAV.
pub const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
/// Espace de noms de CalendarServer.
pub const CALENDARSERVER: &str = "http://calendarserver.org/ns/";
/// Espace de noms d'ownCloud (Nextcloud).
pub const OWNCLOUD: &str = "http://owncloud.org/ns";

/// Éléments lus au plus dans une réponse.
pub const MAX_XML_NODES: usize = 50_000;

/// Partage d'un agenda : type, modes permis, personnes invitées (dans les
/// deux formes), propriétaire et utilisateur (agenda partagé avec lui sans
/// marque `shared`, comme sur Nextcloud).
pub const SHARES_PROPFIND: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\" xmlns:cs=\"http://calendarserver.org/ns/\" \
xmlns:oc=\"http://owncloud.org/ns\"><d:prop><d:resourcetype/><cs:allowed-sharing-modes/>\
<cs:invite/><oc:invite/><d:owner/><d:current-user-principal/></d:prop></d:propfind>";

/// Principal : boîte de notifications et dossier des agendas.
pub const INBOX_PROPFIND: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\" \
xmlns:cs=\"http://calendarserver.org/ns/\"><d:prop><cs:notification-URL/>\
<c:calendar-home-set/></d:prop></d:propfind>";

/// Liste d'une boîte de notifications : type de chaque ressource.
pub const NOTIFICATIONS_PROPFIND: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\"><d:prop><d:resourcetype/></d:prop></d:propfind>";

/// Élément lu : espace de noms, nom local, texte, enfants.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    pub ns: String,
    pub name: String,
    pub text: String,
    pub children: Vec<Node>,
}

impl Node {
    fn is(&self, ns: &str, name: &str) -> bool {
        self.ns == ns && self.name == name
    }

    /// Premier enfant `ns:name`.
    #[must_use]
    pub fn child(&self, ns: &str, name: &str) -> Option<&Self> {
        self.children.iter().find(|c| c.is(ns, name))
    }

    /// Enfants `ns:name`.
    pub fn children_named<'a>(
        &'a self,
        ns: &'a str,
        name: &'a str,
    ) -> impl Iterator<Item = &'a Self> + 'a {
        self.children.iter().filter(move |c| c.is(ns, name))
    }

    /// Premier élément `ns:name` parmi les descendants (en profondeur).
    #[must_use]
    pub fn find(&self, ns: &str, name: &str) -> Option<&Self> {
        self.children.iter().find_map(|c| {
            if c.is(ns, name) {
                Some(c)
            } else {
                c.find(ns, name)
            }
        })
    }

    /// Texte de l'enfant `ns:name`, sans blancs autour.
    fn text_of(&self, ns: &str, name: &str) -> Option<String> {
        self.child(ns, name).map(|c| c.text.trim().to_owned())
    }
}

fn invalid(message: &str) -> CalDavError {
    CalDavError::Protocol(message.to_owned())
}

/// Lit un document XML en arbre.
pub fn parse_tree(body: &[u8]) -> Result<Node, CalDavError> {
    let text = std::str::from_utf8(body).map_err(|_| invalid("encodage non UTF-8"))?;
    let mut reader = NsReader::from_str(text);
    reader.config_mut().check_end_names = true;
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let mut nodes = 0usize;
    loop {
        let (resolved, event) = reader
            .read_resolved_event()
            .map_err(|e| invalid(&e.to_string()))?;
        let ns = match resolved {
            ResolveResult::Bound(ns) => ns.as_ref().to_owned(),
            ResolveResult::Unbound | ResolveResult::Unknown(_) => String::new(),
        };
        match event {
            Event::DocType(_) => return Err(invalid("DTD refusée")),
            Event::Start(e) | Event::Empty(e) if root.is_some() => {
                let _ = e;
                return Err(invalid("plusieurs éléments racines"));
            }
            Event::Start(e) => {
                nodes += 1;
                if nodes > MAX_XML_NODES {
                    return Err(CalDavError::TooLarge);
                }
                stack.push(Node {
                    ns,
                    name: e.local_name().as_ref().to_owned(),
                    ..Node::default()
                });
                if stack.len() > MAX_XML_DEPTH {
                    return Err(invalid("imbrication trop profonde"));
                }
            }
            Event::Empty(e) => {
                nodes += 1;
                if nodes > MAX_XML_NODES {
                    return Err(CalDavError::TooLarge);
                }
                if stack.len() + 1 > MAX_XML_DEPTH {
                    return Err(invalid("imbrication trop profonde"));
                }
                let node = Node {
                    ns,
                    name: e.local_name().as_ref().to_owned(),
                    ..Node::default()
                };
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None => root = Some(node),
                }
            }
            Event::Text(t) => {
                if let Some(node) = stack.last_mut() {
                    node.text.push_str(&t.xml10_content());
                }
            }
            Event::CData(t) => {
                if let Some(node) = stack.last_mut() {
                    node.text.push_str(&t.into_inner());
                }
            }
            Event::GeneralRef(r) => {
                let resolved = if r.is_char_ref() {
                    r.resolve_char_ref()
                        .map_err(|e| invalid(&e.to_string()))?
                        .ok_or_else(|| invalid("référence de caractère invalide"))?
                } else {
                    match r.xml10_content().as_ref() {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(invalid("entité inconnue")),
                    }
                };
                if let Some(node) = stack.last_mut() {
                    node.text.push(resolved);
                }
            }
            Event::End(_) => {
                let node = stack.pop().ok_or_else(|| invalid("fin inattendue"))?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None => root = Some(node),
                }
            }
            Event::Eof => break,
            Event::Decl(_) | Event::PI(_) | Event::Comment(_) => {}
        }
    }
    if !stack.is_empty() {
        return Err(invalid("document incomplet"));
    }
    root.ok_or_else(|| invalid("document vide"))
}

/// Code d'une ligne de statut (`HTTP/1.1 200 OK`).
fn status_code(line: &str) -> Option<u16> {
    line.split_whitespace().nth(1)?.parse().ok()
}

/// Une réponse d'un `207 Multi-Status` : adresse, propriétés des
/// `propstat` en succès.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropResponse<'a> {
    pub href: String,
    pub props: Vec<&'a Node>,
}

impl<'a> PropResponse<'a> {
    /// Propriété `ns:name`.
    #[must_use]
    pub fn prop(&self, ns: &str, name: &str) -> Option<&'a Node> {
        self.props.iter().copied().find(|p| p.is(ns, name))
    }

    /// `href` contenu dans la propriété `ns:name`.
    #[must_use]
    pub fn href_in(&self, ns: &str, name: &str) -> Option<String> {
        self.prop(ns, name)?.text_of(DAV, "href")
    }
}

/// Réponses d'un `207 Multi-Status` (au plus `max`, `TooLarge` au-delà).
pub fn responses(root: &Node, max: usize) -> Result<Vec<PropResponse<'_>>, CalDavError> {
    if !root.is(DAV, "multistatus") {
        return Err(invalid("réponse multistatus attendue"));
    }
    let mut out = Vec::new();
    for response in root.children_named(DAV, "response") {
        if out.len() >= max {
            return Err(CalDavError::TooLarge);
        }
        let href = response.text_of(DAV, "href").unwrap_or_default();
        let props = response
            .children_named(DAV, "propstat")
            .filter(|ps| {
                ps.text_of(DAV, "status")
                    .and_then(|s| status_code(&s))
                    .is_none_or(|s| (200..300).contains(&s))
            })
            .filter_map(|ps| ps.child(DAV, "prop"))
            .flat_map(|p| p.children.iter())
            .collect();
        out.push(PropResponse { href, props });
    }
    Ok(out)
}

/// Espace de noms d'une forme de l'extension.
const fn namespace(dialect: ShareDialect) -> &'static str {
    match dialect {
        ShareDialect::CalendarServer => CALENDARSERVER,
        ShareDialect::OwnCloud => OWNCLOUD,
    }
}

/// Droit lu sous `node` (`access/read-write`, ou directement dessous).
fn access_in(node: &Node, ns: &str) -> Option<ShareAccess> {
    let scope = node.child(ns, "access").unwrap_or(node);
    if scope.child(ns, "read-write").is_some() {
        Some(ShareAccess::ReadWrite)
    } else if scope.child(ns, "read").is_some() {
        Some(ShareAccess::Read)
    } else {
        None
    }
}

/// Réponse d'une personne invitée, lue sous `node`.
fn status_in(node: &Node, ns: &str) -> Option<ShareStatus> {
    [
        ("invite-accepted", ShareStatus::Accepted),
        ("invite-noresponse", ShareStatus::Pending),
        ("invite-declined", ShareStatus::Declined),
        ("invite-invalid", ShareStatus::Invalid),
    ]
    .into_iter()
    .find(|(name, _)| node.child(ns, name).is_some())
    .map(|(_, status)| status)
}

/// Personne invitée lue dans un `invite` : désignation, nom, droit,
/// réponse (brutes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSharee {
    pub href: String,
    pub name: String,
    pub access: ShareAccess,
    pub status: ShareStatus,
}

/// Partage d'un agenda, tel que lu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawShares {
    pub dialect: Option<ShareDialect>,
    pub shared_with_me: bool,
    /// Propriétaire de l'agenda (`DAV:owner`), tel que cité.
    pub owner: Option<String>,
    /// Utilisateur (`DAV:current-user-principal`), tel que cité.
    pub me: Option<String>,
    pub sharees: Vec<RawSharee>,
    /// Personnes illisibles (sans désignation ni droit).
    pub unreadable: usize,
}

/// Partage d'un agenda, lu dans la réponse au [`SHARES_PROPFIND`]
/// (profondeur 0).
pub fn parse_shares(body: &[u8]) -> Result<RawShares, CalDavError> {
    let root = parse_tree(body)?;
    let list = responses(&root, 1)?;
    let Some(response) = list.first() else {
        return Err(invalid("réponse vide"));
    };
    let modes = response.prop(CALENDARSERVER, "allowed-sharing-modes");
    let cs_invite = response.prop(CALENDARSERVER, "invite");
    let oc_invite = response.prop(OWNCLOUD, "invite");
    let dialect = if modes.is_some_and(|m| m.child(CALENDARSERVER, "can-be-shared").is_some()) {
        Some(ShareDialect::CalendarServer)
    } else if oc_invite.is_some() {
        Some(ShareDialect::OwnCloud)
    } else if cs_invite.is_some() {
        Some(ShareDialect::CalendarServer)
    } else {
        None
    };
    let shared_with_me = response
        .prop(DAV, "resourcetype")
        .is_some_and(|t| t.child(CALENDARSERVER, "shared").is_some());
    let href_of = |name: &str| {
        response
            .prop(DAV, name)
            .and_then(|p| p.text_of(DAV, "href"))
    };
    let mut out = RawShares {
        dialect,
        shared_with_me,
        owner: href_of("owner"),
        me: href_of("current-user-principal"),
        ..RawShares::default()
    };
    let invite = match dialect {
        Some(ShareDialect::OwnCloud) => oc_invite,
        Some(ShareDialect::CalendarServer) => cs_invite,
        None => None,
    };
    if let (Some(invite), Some(dialect)) = (invite, dialect) {
        let ns = namespace(dialect);
        for user in invite.children_named(ns, "user") {
            let href = user.text_of(DAV, "href");
            match (href, access_in(user, ns)) {
                (Some(href), Some(access)) => out.sharees.push(RawSharee {
                    href,
                    name: user.text_of(ns, "common-name").unwrap_or_default(),
                    access,
                    status: status_in(user, ns).unwrap_or(ShareStatus::Pending),
                }),
                _ => out.unreadable += 1,
            }
        }
    }
    Ok(out)
}

/// Échappement XML d'un texte.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Corps du `POST` qui invite, change un droit ou retire un partage.
#[must_use]
pub fn share_body(dialect: ShareDialect, change: &ShareChange) -> String {
    let ns = namespace(dialect);
    let inner = match change {
        ShareChange::Set { sharee, access } => {
            let right = match access {
                ShareAccess::Read => "read",
                ShareAccess::ReadWrite => "read-write",
            };
            format!(
                "<s:set><d:href>{}</d:href><s:{right}/></s:set>",
                escape(sharee.as_str())
            )
        }
        ShareChange::Remove(sharee) => format!(
            "<s:remove><d:href>{}</d:href></s:remove>",
            escape(sharee.as_str())
        ),
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<s:share xmlns:d=\"DAV:\" xmlns:s=\"{ns}\">{inner}</s:share>"
    )
}

/// Boîte de notifications et dossier des agendas d'un principal (adresses
/// citées, à revalider).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawInbox {
    pub notifications: Option<String>,
    pub home: Option<String>,
}

/// Lit la réponse à l'[`INBOX_PROPFIND`].
pub fn parse_inbox(body: &[u8]) -> Result<RawInbox, CalDavError> {
    let root = parse_tree(body)?;
    let list = responses(&root, 1)?;
    let Some(response) = list.first() else {
        return Err(invalid("réponse vide"));
    };
    Ok(RawInbox {
        notifications: response.href_in(CALENDARSERVER, "notification-URL"),
        home: response.href_in(CALDAV, "calendar-home-set"),
    })
}

/// Ressources d'une boîte de notifications (hors la boîte elle-même,
/// collections omises), au plus `max` (les suivantes ignorées).
pub fn parse_notification_list(
    body: &[u8],
    max_responses: usize,
    max: usize,
) -> Result<Vec<String>, CalDavError> {
    let root = parse_tree(body)?;
    Ok(responses(&root, max_responses)?
        .into_iter()
        .filter(|r| {
            !r.prop(DAV, "resourcetype")
                .is_some_and(|t| t.child(DAV, "collection").is_some())
        })
        .map(|r| r.href)
        .filter(|h| !h.is_empty())
        .take(max)
        .collect())
}

/// Invitation lue dans une notification ; `None` si ce n'est pas une
/// invitation de partage d'agenda.
pub fn parse_notification(
    body: &[u8],
) -> Result<Option<(ShareDialect, RawInvitation)>, CalDavError> {
    let root = parse_tree(body)?;
    for dialect in [ShareDialect::CalendarServer, ShareDialect::OwnCloud] {
        let ns = namespace(dialect);
        if !root.is(ns, "notification") {
            continue;
        }
        let Some(invite) = root.child(ns, "invite-notification") else {
            return Ok(None);
        };
        let organizer = invite.child(ns, "organizer");
        let owner_name = organizer
            .and_then(|o| {
                o.text_of(ns, "common-name").or_else(|| {
                    let first = o.text_of(ns, "first-name").unwrap_or_default();
                    let last = o.text_of(ns, "last-name").unwrap_or_default();
                    let full = format!("{first} {last}");
                    (!full.trim().is_empty()).then_some(full)
                })
            })
            .unwrap_or_default();
        return Ok(Some((
            dialect,
            RawInvitation {
                uid: invite.text_of(ns, "uid").unwrap_or_default(),
                calendar: invite
                    .child(ns, "hosturl")
                    .and_then(|h| h.text_of(DAV, "href"))
                    .unwrap_or_default(),
                sharee: invite.text_of(DAV, "href").unwrap_or_default(),
                owner: organizer.and_then(|o| o.text_of(DAV, "href")),
                owner_name,
                name: invite.text_of(ns, "summary").unwrap_or_default(),
                access: access_in(invite, ns),
                status: status_in(invite, ns),
            },
        )));
    }
    Ok(None)
}

/// Corps du `POST` qui accepte ou refuse une invitation.
#[must_use]
pub fn reply_body(invitation: &ShareInvitation, accept: bool) -> String {
    let ns = namespace(invitation.dialect);
    let answer = if accept {
        "invite-accepted"
    } else {
        "invite-declined"
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<s:invite-reply xmlns:d=\"DAV:\" xmlns:s=\"{ns}\"><d:href>{}</d:href><s:{answer}/>\
<s:hosturl><d:href>{}</d:href></s:hosturl><s:in-reply-to>{}</s:in-reply-to></s:invite-reply>",
        escape(invitation.sharee.as_str()),
        escape(invitation.calendar.path()),
        escape(invitation.uid.as_str()),
    )
}

/// Adresse de l'agenda accepté (`shared-as`), si la réponse en donne une.
pub fn parse_reply(body: &[u8]) -> Result<Option<String>, CalDavError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let root = parse_tree(body)?;
    Ok([CALENDARSERVER, OWNCLOUD].into_iter().find_map(|ns| {
        let shared = if root.is(ns, "shared-as") {
            Some(&root)
        } else {
            root.find(ns, "shared-as")
        };
        shared.and_then(|s| s.text_of(DAV, "href"))
    }))
}

#[cfg(test)]
mod tests {
    use norelly_domain::calendar::remote::sharing::{ShareeId, read_invitation};
    use norelly_domain::calendar::remote::{DavUrl, SecretOrigin};

    use super::*;

    fn id(raw: &str) -> ShareeId {
        ShareeId::parse(raw).unwrap_or_else(|| panic!("{raw}"))
    }

    const CS_SHARES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/">
 <d:response><d:href>/cal/home/</d:href>
  <d:propstat><d:prop>
   <d:resourcetype><d:collection/><cs:shared-owner/></d:resourcetype>
   <cs:allowed-sharing-modes><cs:can-be-shared/><cs:can-be-published/></cs:allowed-sharing-modes>
   <cs:invite>
    <cs:organizer><d:href>mailto:moi@example.com</d:href></cs:organizer>
    <cs:user><d:href>mailto:bob@example.com</d:href><cs:common-name>Bob &amp; co</cs:common-name>
     <cs:invite-accepted/><cs:access><cs:read-write/></cs:access></cs:user>
    <cs:user><d:href>mailto:eve@example.com</d:href><cs:invite-noresponse/><cs:read/></cs:user>
    <cs:user><cs:common-name>Sans adresse</cs:common-name><cs:access><cs:read/></cs:access></cs:user>
   </cs:invite>
  </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  <d:propstat><d:prop><oc:invite xmlns:oc="http://owncloud.org/ns"/></d:prop>
   <d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>
 </d:response>
</d:multistatus>"#;

    #[test]
    fn calendarserver_shares_are_read() {
        let shares = parse_shares(CS_SHARES.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(shares.dialect, Some(ShareDialect::CalendarServer));
        assert!(!shares.shared_with_me);
        assert_eq!(
            shares.sharees,
            [
                RawSharee {
                    href: "mailto:bob@example.com".into(),
                    name: "Bob & co".into(),
                    access: ShareAccess::ReadWrite,
                    status: ShareStatus::Accepted,
                },
                RawSharee {
                    href: "mailto:eve@example.com".into(),
                    name: String::new(),
                    access: ShareAccess::Read,
                    status: ShareStatus::Pending,
                },
            ]
        );
        assert_eq!(shares.unreadable, 1);
    }

    #[test]
    fn owncloud_shares_are_read() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
<d:response><d:href>/remote.php/dav/calendars/moi/perso/</d:href><d:propstat><d:prop>
<d:resourcetype><d:collection/></d:resourcetype>
<oc:invite><oc:user><d:href>principal:principals/users/bob</d:href>
<oc:common-name>Bob</oc:common-name><oc:invite-accepted/>
<oc:access><oc:read/></oc:access></oc:user></oc:invite>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        let shares = parse_shares(xml.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(shares.dialect, Some(ShareDialect::OwnCloud));
        assert_eq!(shares.sharees.len(), 1);
        assert_eq!(shares.sharees[0].href, "principal:principals/users/bob");
        assert_eq!(shares.sharees[0].access, ShareAccess::Read);
    }

    #[test]
    fn unsupported_and_shared_with_me_calendars_are_recognised() {
        let none = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/c/</d:href>
<d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop>
<d:status>HTTP/1.1 200 OK</d:status></d:propstat>
<d:propstat><d:prop><x:invite xmlns:x="http://calendarserver.org/ns/"/></d:prop>
<d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response></d:multistatus>"#;
        assert_eq!(parse_shares(none.as_bytes()).map(|s| s.dialect), Ok(None));
        let shared = r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/">
<d:response><d:href>/c/</d:href><d:propstat><d:prop>
<d:resourcetype><d:collection/><cs:shared/></d:resourcetype></d:prop>
<d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        assert_eq!(
            parse_shares(shared.as_bytes()).map(|s| s.shared_with_me),
            Ok(true)
        );
    }

    #[test]
    fn owner_and_current_user_are_read() {
        assert!(SHARES_PROPFIND.contains("<d:owner/>"));
        assert!(SHARES_PROPFIND.contains("<d:current-user-principal/>"));
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
<d:response><d:href>/remote.php/dav/calendars/moi/famille_shared_by_anne/</d:href>
<d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype><oc:invite/>
<d:owner><d:href>/remote.php/dav/principals/users/anne</d:href></d:owner>
<d:current-user-principal><d:href>/remote.php/dav/principals/users/moi/</d:href>
</d:current-user-principal></d:prop>
<d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        let shares = parse_shares(xml.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            shares.owner.as_deref(),
            Some("/remote.php/dav/principals/users/anne")
        );
        assert_eq!(
            shares.me.as_deref(),
            Some("/remote.php/dav/principals/users/moi/")
        );
        // Absents (ou refusés) : rien.
        let shares = parse_shares(CS_SHARES.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((shares.owner, shares.me), (None, None));
    }

    #[test]
    fn share_bodies_are_escaped_in_the_announced_namespace() {
        let set = share_body(
            ShareDialect::CalendarServer,
            &ShareChange::Set {
                sharee: id("mailto:a&b@example.com"),
                access: ShareAccess::ReadWrite,
            },
        );
        assert!(
            set.contains("xmlns:s=\"http://calendarserver.org/ns/\""),
            "{set}"
        );
        assert!(
            set.contains(
                "<s:set><d:href>mailto:a&amp;b@example.com</d:href><s:read-write/></s:set>"
            ),
            "{set}"
        );
        let remove = share_body(
            ShareDialect::OwnCloud,
            &ShareChange::Remove(id("principal:principals/users/bob")),
        );
        assert!(
            remove.contains("xmlns:s=\"http://owncloud.org/ns\""),
            "{remove}"
        );
        assert!(
            remove.contains("<s:remove><d:href>principal:principals/users/bob</d:href></s:remove>"),
            "{remove}"
        );
        // Relu par le même lecteur : document bien formé.
        assert!(parse_tree(set.as_bytes()).is_ok());
        assert!(parse_tree(remove.as_bytes()).is_ok());
    }

    #[test]
    fn inbox_and_notification_list_are_read() {
        let xml = r#"<multistatus xmlns="DAV:"><response><href>/p/moi/</href><propstat><prop>
<notification-URL xmlns="http://calendarserver.org/ns/"><href xmlns="DAV:">/n/moi/</href></notification-URL>
<calendar-home-set xmlns="urn:ietf:params:xml:ns:caldav"><href xmlns="DAV:">/c/moi/</href></calendar-home-set>
</prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"#;
        assert_eq!(
            parse_inbox(xml.as_bytes()),
            Ok(RawInbox {
                notifications: Some("/n/moi/".into()),
                home: Some("/c/moi/".into()),
            })
        );
        let list = r#"<d:multistatus xmlns:d="DAV:">
<d:response><d:href>/n/moi/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/n/moi/1.xml</d:href><d:propstat><d:prop><d:resourcetype/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/n/moi/2.xml</d:href></d:response>
<d:response><d:href>/n/moi/3.xml</d:href></d:response>
</d:multistatus>"#;
        assert_eq!(
            parse_notification_list(list.as_bytes(), 10, 2),
            Ok(vec!["/n/moi/1.xml".to_owned(), "/n/moi/2.xml".to_owned()])
        );
        assert_eq!(
            parse_notification_list(list.as_bytes(), 3, 2),
            Err(CalDavError::TooLarge)
        );
    }

    const CS_NOTIFICATION: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<CS:notification xmlns:D="DAV:" xmlns:CS="http://calendarserver.org/ns/">
 <CS:dtstamp>20261204T090000Z</CS:dtstamp>
 <CS:invite-notification shared-type="calendar">
  <CS:uid>inv-1</CS:uid>
  <D:href>mailto:moi@example.com</D:href>
  <CS:invite-noresponse/>
  <CS:hosturl><D:href>/c/anne/famille/</D:href></CS:hosturl>
  <CS:organizer><D:href>mailto:anne@example.com</D:href><CS:common-name>Anne</CS:common-name></CS:organizer>
  <CS:access><CS:read-write/></CS:access>
  <CS:summary>Famille</CS:summary>
 </CS:invite-notification>
</CS:notification>"#;

    #[test]
    fn invitations_are_read_and_revalidated_by_the_domain() {
        let (dialect, raw) = parse_notification(CS_NOTIFICATION.as_bytes())
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("invitation"));
        assert_eq!(dialect, ShareDialect::CalendarServer);
        assert_eq!(
            raw,
            RawInvitation {
                uid: "inv-1".into(),
                calendar: "/c/anne/famille/".into(),
                sharee: "mailto:moi@example.com".into(),
                owner: Some("mailto:anne@example.com".into()),
                owner_name: "Anne".into(),
                name: "Famille".into(),
                access: Some(ShareAccess::ReadWrite),
                status: Some(ShareStatus::Pending),
            }
        );
        let base =
            DavUrl::parse("https://dav.example.com/n/moi/1.xml").unwrap_or_else(|e| panic!("{e}"));
        let invitation = read_invitation(&raw, dialect, &SecretOrigin::of(&base), &base)
            .unwrap_or_else(|| panic!("valide"));

        // Réponse : désignation, réponse, agenda, identifiant.
        let body = reply_body(&invitation, true);
        assert!(
            body.contains("<d:href>mailto:moi@example.com</d:href><s:invite-accepted/>"),
            "{body}"
        );
        assert!(
            body.contains("<s:hosturl><d:href>/c/anne/famille/</d:href></s:hosturl>"),
            "{body}"
        );
        assert!(
            body.contains("<s:in-reply-to>inv-1</s:in-reply-to>"),
            "{body}"
        );
        assert!(reply_body(&invitation, false).contains("<s:invite-declined/>"));
    }

    #[test]
    fn other_notifications_are_ignored() {
        let xml = r#"<CS:notification xmlns:CS="http://calendarserver.org/ns/">
<CS:resource-changed/></CS:notification>"#;
        assert_eq!(parse_notification(xml.as_bytes()), Ok(None));
        assert_eq!(parse_notification(b"<other xmlns=\"x\"/>"), Ok(None));
    }

    #[test]
    fn shared_as_is_read_from_reply() {
        let xml = r#"<CS:shared-as xmlns:D="DAV:" xmlns:CS="http://calendarserver.org/ns/">
<D:href>/c/moi/abc/</D:href></CS:shared-as>"#;
        assert_eq!(parse_reply(xml.as_bytes()), Ok(Some("/c/moi/abc/".into())));
        assert_eq!(parse_reply(b"  "), Ok(None));
        assert_eq!(parse_reply(b"<ok xmlns=\"DAV:\"/>"), Ok(None));
    }

    #[test]
    fn hostile_documents_are_refused() {
        let xxe = r#"<?xml version="1.0"?><!DOCTYPE m [<!ENTITY x SYSTEM "file:///etc/passwd">]>
<multistatus xmlns="DAV:"><response><href>&x;</href></response></multistatus>"#;
        assert!(parse_tree(xxe.as_bytes()).is_err());
        assert!(parse_tree(b"<a>&x;</a>").is_err());
        let deep = format!(
            "{}{}",
            "<a>".repeat(MAX_XML_DEPTH + 1),
            "</a>".repeat(MAX_XML_DEPTH + 1)
        );
        assert!(parse_tree(deep.as_bytes()).is_err());
        let wide = format!("<a>{}</a>", "<b/>".repeat(MAX_XML_NODES));
        assert_eq!(parse_tree(wide.as_bytes()), Err(CalDavError::TooLarge));
        assert!(parse_tree(b"<a></b>").is_err());
        assert!(parse_tree(b"<a/><b/>").is_err());
        assert!(parse_tree(b"\xff").is_err());
        assert!(parse_tree(b"").is_err());
        assert!(parse_shares(b"<a xmlns=\"DAV:\"/>").is_err());
    }
}
