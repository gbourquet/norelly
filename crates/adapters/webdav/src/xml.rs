//! Corps XML des requêtes WebDAV et CardDAV, et lecture des réponses
//! `207 Multi-Status` (RFC 4918, RFC 6352).
//!
//! Une réponse est une donnée hostile : taille bornée avant lecture (par
//! l'appelant), profondeur bornée ([`MAX_XML_DEPTH`]), nombre de réponses
//! borné, DTD refusée (donc aucune entité externe ni expansion
//! d'entités), seules les références de caractère et les cinq entités
//! prédéfinies sont admises. Les éléments sont reconnus par leur nom
//! local, dans les espaces `DAV:` et CardDAV comme ailleurs.

use norelly_domain::carddav::{Href, MAX_XML_DEPTH};
use norelly_domain::ports::CardDavError;
use quick_xml::Reader;
use quick_xml::events::Event;

/// Découverte : principal, dossier des carnets, type et nom.
pub const DISCOVERY_PROPFIND: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\" xmlns:card=\"urn:ietf:params:xml:ns:carddav\"><d:prop>\
<d:current-user-principal/><card:addressbook-home-set/><d:resourcetype/><d:displayname/>\
</d:prop></d:propfind>";

/// Liste d'un carnet : type et ETag de chaque ressource.
pub const ENTRIES_PROPFIND: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\"><d:prop><d:resourcetype/><d:getetag/></d:prop></d:propfind>";

/// Découverte CalDAV (RFC 4791, RFC 6638, RFC 6578) : principal,
/// dossier des agendas, agenda par défaut, boîte d'envoi, type, nom, couleur,
/// composants, droits, rapports, étiquette et jeton.
pub const CALDAV_DISCOVERY_PROPFIND: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\" \
xmlns:cs=\"http://calendarserver.org/ns/\" xmlns:a=\"http://apple.com/ns/ical/\"><d:prop>\
<d:current-user-principal/><c:calendar-home-set/><c:schedule-default-calendar-URL/>\
<c:schedule-outbox-URL/><d:resourcetype/><d:displayname/><a:calendar-color/><c:supported-calendar-component-set/>\
<d:current-user-privilege-set/><d:supported-report-set/><cs:getctag/><d:sync-token/>\
</d:prop></d:propfind>";

/// Envoi des invitations par le serveur (RFC 6638) : boîtes de réception
/// et d'envoi d'agenda, adresses de l'utilisateur.
pub const SCHEDULING_PROPFIND: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><d:prop>\
<c:schedule-inbox-URL/><c:schedule-outbox-URL/><c:calendar-user-address-set/>\
</d:prop></d:propfind>";

/// Adresses lues au plus dans `calendar-user-address-set`.
pub const MAX_USER_ADDRESSES: usize = 64;

/// État d'un agenda : étiquette et jeton.
pub const CALENDAR_STATE_PROPFIND: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\" xmlns:cs=\"http://calendarserver.org/ns/\"><d:prop>\
<cs:getctag/><d:sync-token/></d:prop></d:propfind>";

/// Échappement XML d'un texte.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `REPORT addressbook-multiget` des fiches `hrefs`.
#[must_use]
pub fn multiget(hrefs: &[Href]) -> String {
    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<card:addressbook-multiget xmlns:d=\"DAV:\" xmlns:card=\"urn:ietf:params:xml:ns:carddav\">\
<d:prop><d:getetag/><card:address-data/></d:prop>",
    );
    for href in hrefs {
        body.push_str("<d:href>");
        body.push_str(&escape(href.as_str()));
        body.push_str("</d:href>");
    }
    body.push_str("</card:addressbook-multiget>");
    body
}

/// `REPORT calendar-multiget` des objets `hrefs`.
#[must_use]
pub fn calendar_multiget(hrefs: &[Href]) -> String {
    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<c:calendar-multiget xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\">\
<d:prop><d:getetag/><c:calendar-data/></d:prop>",
    );
    for href in hrefs {
        body.push_str("<d:href>");
        body.push_str(&escape(href.as_str()));
        body.push_str("</d:href>");
    }
    body.push_str("</c:calendar-multiget>");
    body
}

/// `REPORT sync-collection` (RFC 6578) depuis le jeton `token`.
#[must_use]
pub fn sync_collection(token: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:sync-collection xmlns:d=\"DAV:\"><d:sync-token>{}</d:sync-token>\
<d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>",
        escape(token)
    )
}

/// Une réponse d'un `207 Multi-Status`, propriétés des `propstat` en
/// succès seulement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DavResponse {
    pub href: String,
    /// Statut de la réponse elle-même (`404` d'une fiche absente), s'il
    /// est donné.
    pub status: Option<u16>,
    pub collection: bool,
    pub addressbook: bool,
    pub displayname: Option<String>,
    pub etag: Option<String>,
    pub address_data: Option<String>,
    pub current_user_principal: Option<String>,
    pub addressbook_home_set: Option<String>,
    /// Agenda (`resourcetype` CalDAV).
    pub calendar: bool,
    pub calendar_home_set: Option<String>,
    /// `schedule-default-calendar-URL`.
    pub default_calendar: Option<String>,
    pub calendar_color: Option<String>,
    /// Composants acceptés (`supported-calendar-component-set`), si donnés.
    pub components: Option<Vec<String>>,
    /// Droits de l'utilisateur (`current-user-privilege-set`), si donnés.
    pub privileges: Option<Vec<String>>,
    /// Rapports annoncés (`supported-report-set`).
    pub reports: Vec<String>,
    pub calendar_data: Option<String>,
    pub ctag: Option<String>,
    pub sync_token: Option<String>,
    /// `schedule-inbox-URL` (RFC 6638).
    pub schedule_inbox: Option<String>,
    /// `schedule-outbox-URL` (RFC 6638).
    pub schedule_outbox: Option<String>,
    /// `calendar-user-address-set`, au plus [`MAX_USER_ADDRESSES`].
    pub user_addresses: Vec<String>,
}

/// Réponse d'un destinataire dans un `schedule-response` (RFC 6638
/// § 10.2), brute : revalidée par le domaine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduleAnswer {
    pub recipient: String,
    pub status: String,
    pub calendar_data: Option<String>,
}

/// Lit un `schedule-response` : au plus `max_responses` destinataires
/// (`TooLarge` au-delà).
pub fn parse_schedule_response(
    body: &[u8],
    max_responses: usize,
) -> Result<Vec<ScheduleAnswer>, CardDavError> {
    let text = std::str::from_utf8(body).map_err(|_| invalid("encodage non UTF-8"))?;
    let mut reader = Reader::from_str(text);
    reader.config_mut().check_end_names = true;
    let mut path: Vec<String> = Vec::new();
    let mut out = Vec::new();
    let mut seen_root = false;
    let mut answer: Option<ScheduleAnswer> = None;
    let mut text_buf = String::new();
    loop {
        match reader.read_event().map_err(|e| invalid(&e.to_string()))? {
            Event::DocType(_) => return Err(invalid("DTD refusée")),
            Event::Start(e) => {
                let name = e.local_name().as_ref().to_owned();
                if path.is_empty() {
                    if seen_root {
                        return Err(invalid("plusieurs éléments racines"));
                    }
                    seen_root = true;
                }
                if name == "response" && path.len() == 1 {
                    if out.len() >= max_responses {
                        return Err(CardDavError::TooLarge);
                    }
                    answer = Some(ScheduleAnswer::default());
                }
                path.push(name);
                if path.len() > MAX_XML_DEPTH {
                    return Err(invalid("imbrication trop profonde"));
                }
                text_buf.clear();
            }
            Event::Empty(_) => {
                if path.is_empty() {
                    return Err(invalid("document vide"));
                }
            }
            Event::Text(t) => text_buf.push_str(&t.xml10_content()),
            Event::CData(t) => text_buf.push_str(&t.into_inner()),
            Event::GeneralRef(r) => text_buf.push(resolve_reference(&r)?),
            Event::End(_) => {
                let Some(name) = path.pop() else {
                    return Err(invalid("fin d'élément inattendue"));
                };
                let parent = path.last().map(String::as_str);
                let value = text_buf.trim().to_owned();
                match (name.as_str(), parent, answer.as_mut()) {
                    ("href", Some("recipient"), Some(a)) => a.recipient = value,
                    ("request-status", Some("response"), Some(a)) => a.status = value,
                    ("calendar-data", Some("response"), Some(a)) => a.calendar_data = Some(value),
                    ("response", _, Some(_)) if path.len() == 1 => out.extend(answer.take()),
                    _ => {}
                }
                text_buf.clear();
            }
            Event::Eof => break,
            Event::Decl(_) | Event::PI(_) | Event::Comment(_) => {}
        }
    }
    if !path.is_empty() || !seen_root {
        return Err(invalid("document incomplet"));
    }
    Ok(out)
}

/// Caractère d'une référence : de caractère, ou l'une des cinq entités
/// prédéfinies.
fn resolve_reference(r: &quick_xml::events::BytesRef<'_>) -> Result<char, CardDavError> {
    if r.is_char_ref() {
        return r
            .resolve_char_ref()
            .map_err(|e| invalid(&e.to_string()))?
            .ok_or_else(|| invalid("référence de caractère invalide"));
    }
    match r.xml10_content().as_ref() {
        "amp" => Ok('&'),
        "lt" => Ok('<'),
        "gt" => Ok('>'),
        "quot" => Ok('"'),
        "apos" => Ok('\''),
        _ => Err(invalid("entité inconnue")),
    }
}

/// Lit un `207 Multi-Status` : au plus `max_responses` réponses
/// (`TooLarge` au-delà).
pub fn parse_multistatus(
    body: &[u8],
    max_responses: usize,
) -> Result<Vec<DavResponse>, CardDavError> {
    parse_multistatus_token(body, max_responses).map(|(responses, _)| responses)
}

/// Lit un `207 Multi-Status` et son jeton de synchronisation (`sync-token`
/// à la racine, RFC 6578), s'il est donné.
pub fn parse_multistatus_token(
    body: &[u8],
    max_responses: usize,
) -> Result<(Vec<DavResponse>, Option<String>), CardDavError> {
    let text = std::str::from_utf8(body).map_err(|_| invalid("encodage non UTF-8"))?;
    let mut reader = Reader::from_str(text);
    reader.config_mut().check_end_names = true;
    let mut path: Vec<String> = Vec::new();
    let mut out = Vec::new();
    let mut seen_root = false;
    let mut response: Option<DavResponse> = None;
    // Propriétés et statut du `propstat` en cours.
    let mut propstat: Option<(DavResponse, Option<u16>)> = None;
    let mut text_buf = String::new();
    let mut token = None;
    loop {
        let event = reader.read_event().map_err(|e| invalid(&e.to_string()))?;
        match event {
            Event::DocType(_) => return Err(invalid("DTD refusée")),
            Event::Start(e) => {
                let name = e.local_name().as_ref().to_owned();
                if path.is_empty() {
                    if seen_root {
                        return Err(invalid("plusieurs éléments racines"));
                    }
                    seen_root = true;
                }
                open(
                    &name,
                    &path,
                    &mut response,
                    &mut propstat,
                    max_responses,
                    &out,
                )?;
                mark(&name, path.last().map(String::as_str), &e, &mut propstat);
                path.push(name);
                if path.len() > MAX_XML_DEPTH {
                    return Err(invalid("imbrication trop profonde"));
                }
                text_buf.clear();
            }
            Event::Empty(e) => {
                let name = e.local_name().as_ref().to_owned();
                if path.is_empty() {
                    return Err(invalid("document vide"));
                }
                if path.len() + 1 > MAX_XML_DEPTH {
                    return Err(invalid("imbrication trop profonde"));
                }
                mark(&name, path.last().map(String::as_str), &e, &mut propstat);
            }
            Event::Text(t) => {
                let content = t.xml10_content();
                text_buf.push_str(&content);
            }
            Event::CData(t) => {
                let content = t.into_inner();
                text_buf.push_str(&content);
            }
            Event::GeneralRef(r) => {
                let resolved = if r.is_char_ref() {
                    r.resolve_char_ref()
                        .map_err(|e| invalid(&e.to_string()))?
                        .ok_or_else(|| invalid("référence de caractère invalide"))?
                } else {
                    let name = r.xml10_content();
                    match name.as_ref() {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(invalid("entité inconnue")),
                    }
                };
                text_buf.push(resolved);
            }
            Event::End(_) => {
                let Some(name) = path.pop() else {
                    return Err(invalid("fin d'élément inattendue"));
                };
                if name == "sync-token" && path.len() == 1 && response.is_none() {
                    token = Some(text_buf.trim().to_owned());
                }
                close(
                    &name,
                    &path,
                    &text_buf,
                    &mut response,
                    &mut propstat,
                    &mut out,
                );
                text_buf.clear();
            }
            Event::Eof => break,
            Event::Decl(_) | Event::PI(_) | Event::Comment(_) => {}
        }
    }
    if !path.is_empty() || !seen_root {
        return Err(invalid("document incomplet"));
    }
    Ok((out, token))
}

/// Élément `name` (vide ou ouvert) sous `parent` dans un `propstat` :
/// type de ressource, composant, droit ou rapport.
fn mark(
    name: &str,
    parent: Option<&str>,
    element: &quick_xml::events::BytesStart<'_>,
    propstat: &mut Option<(DavResponse, Option<u16>)>,
) {
    let Some((props, _)) = propstat.as_mut() else {
        return;
    };
    match (parent, name) {
        (Some("resourcetype"), "collection") => props.collection = true,
        (Some("resourcetype"), "addressbook") => props.addressbook = true,
        (Some("resourcetype"), "calendar") => props.calendar = true,
        (_, "supported-calendar-component-set") => {
            props.components.get_or_insert_with(Vec::new);
        }
        (Some("supported-calendar-component-set"), "comp") => {
            let value = element
                .try_get_attribute("name")
                .ok()
                .flatten()
                .map(|a| a.value.into_owned());
            if let (Some(value), Some(set)) = (value, props.components.as_mut()) {
                set.push(value);
            }
        }
        (_, "current-user-privilege-set") => {
            props.privileges.get_or_insert_with(Vec::new);
        }
        (Some("privilege"), privilege) => {
            if let Some(set) = props.privileges.as_mut() {
                set.push(privilege.to_owned());
            }
        }
        (Some("report"), report) => props.reports.push(report.to_owned()),
        _ => {}
    }
}

fn invalid(message: &str) -> CardDavError {
    CardDavError::Protocol(message.to_owned())
}

/// Début d'un élément sous `path`.
fn open(
    name: &str,
    path: &[String],
    response: &mut Option<DavResponse>,
    propstat: &mut Option<(DavResponse, Option<u16>)>,
    max_responses: usize,
    out: &[DavResponse],
) -> Result<(), CardDavError> {
    match name {
        "response" if path.len() == 1 => {
            if out.len() >= max_responses {
                return Err(CardDavError::TooLarge);
            }
            *response = Some(DavResponse::default());
        }
        "propstat" if response.is_some() => {
            *propstat = Some((DavResponse::default(), None));
        }
        _ => {}
    }
    Ok(())
}

/// Code d'une ligne de statut (`HTTP/1.1 200 OK`).
fn status_code(line: &str) -> Option<u16> {
    line.split_whitespace().nth(1)?.parse().ok()
}

/// Fin de l'élément `name`, dont le parent est le dernier de `path`.
fn close(
    name: &str,
    path: &[String],
    text: &str,
    response: &mut Option<DavResponse>,
    propstat: &mut Option<(DavResponse, Option<u16>)>,
    out: &mut Vec<DavResponse>,
) {
    let parent = path.last().map(String::as_str);
    let text = text.trim();
    if let Some((props, status)) = propstat.as_mut() {
        match (name, parent) {
            ("status", Some("propstat")) => *status = status_code(text),
            ("displayname", _) => props.displayname = Some(text.to_owned()),
            ("getetag", _) => props.etag = Some(text.to_owned()),
            ("address-data", _) => props.address_data = Some(text.to_owned()),
            ("calendar-data", _) => props.calendar_data = Some(text.to_owned()),
            ("calendar-color", _) => props.calendar_color = Some(text.to_owned()),
            ("getctag", _) => props.ctag = Some(text.to_owned()),
            ("sync-token", _) => props.sync_token = Some(text.to_owned()),
            ("href", Some("calendar-home-set")) => {
                props.calendar_home_set = Some(text.to_owned());
            }
            ("href", Some("schedule-default-calendar-URL")) => {
                props.default_calendar = Some(text.to_owned());
            }
            ("href", Some("current-user-principal")) => {
                props.current_user_principal = Some(text.to_owned());
            }
            ("href", Some("addressbook-home-set")) => {
                props.addressbook_home_set = Some(text.to_owned());
            }
            ("href", Some("schedule-inbox-URL")) => {
                props.schedule_inbox = Some(text.to_owned());
            }
            ("href", Some("schedule-outbox-URL")) => {
                props.schedule_outbox = Some(text.to_owned());
            }
            ("href", Some("calendar-user-address-set")) => {
                if props.user_addresses.len() < MAX_USER_ADDRESSES {
                    props.user_addresses.push(text.to_owned());
                }
            }
            ("propstat", _) => {
                if let (Some((props, status)), Some(r)) = (propstat.take(), response.as_mut())
                    && status.is_none_or(|s| (200..300).contains(&s))
                {
                    merge(r, props);
                }
            }
            _ => {}
        }
        return;
    }
    let Some(r) = response.as_mut() else {
        return;
    };
    match (name, parent) {
        ("href", Some("response")) => r.href = text.to_owned(),
        ("status", Some("response")) => r.status = status_code(text),
        ("response", _) => {
            if let Some(r) = response.take() {
                out.push(r);
            }
        }
        _ => {}
    }
}

/// Propriétés d'un `propstat` en succès versées dans la réponse.
fn merge(response: &mut DavResponse, props: DavResponse) {
    response.collection |= props.collection;
    response.addressbook |= props.addressbook;
    response.calendar |= props.calendar;
    response.reports.extend(props.reports);
    let room = MAX_USER_ADDRESSES.saturating_sub(response.user_addresses.len());
    response
        .user_addresses
        .extend(props.user_addresses.into_iter().take(room));
    if props.components.is_some() {
        response.components = props.components;
    }
    if props.privileges.is_some() {
        response.privileges = props.privileges;
    }
    for (target, value) in [
        (&mut response.displayname, props.displayname),
        (&mut response.etag, props.etag),
        (&mut response.address_data, props.address_data),
        (
            &mut response.current_user_principal,
            props.current_user_principal,
        ),
        (
            &mut response.addressbook_home_set,
            props.addressbook_home_set,
        ),
        (&mut response.calendar_home_set, props.calendar_home_set),
        (&mut response.default_calendar, props.default_calendar),
        (&mut response.calendar_color, props.calendar_color),
        (&mut response.calendar_data, props.calendar_data),
        (&mut response.ctag, props.ctag),
        (&mut response.sync_token, props.sync_token),
        (&mut response.schedule_inbox, props.schedule_inbox),
        (&mut response.schedule_outbox, props.schedule_outbox),
    ] {
        if value.is_some() {
            *target = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(xml: &str) -> Result<Vec<DavResponse>, CardDavError> {
        parse_multistatus(xml.as_bytes(), 100)
    }

    const DISCOVERY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<multistatus xmlns="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
  <response>
    <href>/dav/</href>
    <propstat>
      <prop>
        <current-user-principal><href>/dav/principals/alice/</href></current-user-principal>
        <resourcetype><collection/></resourcetype>
      </prop>
      <status>HTTP/1.1 200 OK</status>
    </propstat>
    <propstat>
      <prop><C:addressbook-home-set/><displayname/></prop>
      <status>HTTP/1.1 404 Not Found</status>
    </propstat>
  </response>
</multistatus>"#;

    #[test]
    fn discovery_properties_are_read() {
        let responses = parse(DISCOVERY).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            responses,
            [DavResponse {
                href: "/dav/".into(),
                collection: true,
                current_user_principal: Some("/dav/principals/alice/".into()),
                ..DavResponse::default()
            }]
        );
    }

    #[test]
    fn books_cards_and_missing_resources_are_read() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">
<d:response><d:href>/b/contacts/</d:href><d:propstat><d:prop>
<d:resourcetype><d:collection/><card:addressbook/></d:resourcetype>
<d:displayname>Mes &amp; contacts &#x263A;</d:displayname></d:prop>
<d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/b/contacts/a.vcf</d:href><d:propstat><d:prop>
<d:getetag>"1"</d:getetag><card:address-data><![CDATA[BEGIN:VCARD
END:VCARD]]></card:address-data></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/b/contacts/x.vcf</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>
</d:multistatus>"#;
        let responses = parse(xml).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(responses.len(), 3);
        assert!(responses[0].addressbook && responses[0].collection);
        assert_eq!(
            responses[0].displayname.as_deref(),
            Some("Mes & contacts ☺")
        );
        assert_eq!(responses[1].etag.as_deref(), Some("\"1\""));
        assert_eq!(
            responses[1].address_data.as_deref(),
            Some("BEGIN:VCARD\nEND:VCARD")
        );
        assert_eq!(responses[2].status, Some(404));
    }

    #[test]
    fn hostile_documents_are_refused() {
        // Entité externe (XXE) : la DTD est refusée.
        let xxe = r#"<?xml version="1.0"?><!DOCTYPE m [<!ENTITY x SYSTEM "file:///etc/passwd">]>
<multistatus xmlns="DAV:"><response><href>&x;</href></response></multistatus>"#;
        assert!(parse(xxe).is_err());
        // Entité inconnue.
        assert!(
            parse(
                r#"<multistatus xmlns="DAV:"><response><href>&x;</href></response></multistatus>"#
            )
            .is_err()
        );
        // Profondeur.
        let deep = format!(
            "<multistatus xmlns=\"DAV:\">{}{}</multistatus>",
            "<a>".repeat(MAX_XML_DEPTH),
            "</a>".repeat(MAX_XML_DEPTH)
        );
        assert!(parse(&deep).is_err());
        // Mal formé.
        assert!(parse("<multistatus><response></multistatus>").is_err());
        assert!(parse("pas du xml").is_err());
        assert!(parse_multistatus(b"\xff\xfe", 10).is_err());
    }

    #[test]
    fn the_number_of_responses_is_bounded() {
        let many = format!(
            "<multistatus xmlns=\"DAV:\">{}</multistatus>",
            "<response><href>/a</href></response>".repeat(3)
        );
        assert_eq!(
            parse_multistatus(many.as_bytes(), 3).map(|r| r.len()),
            Ok(3)
        );
        assert_eq!(
            parse_multistatus(many.as_bytes(), 2),
            Err(CardDavError::TooLarge)
        );
    }

    #[test]
    fn scheduling_properties_are_read_and_bounded() {
        let addresses = "<d:href>mailto:a@example.com</d:href>".repeat(MAX_USER_ADDRESSES + 5);
        let xml = format!(
            "<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\">\
<d:response><d:href>/p/u/</d:href><d:propstat><d:prop>\
<c:schedule-inbox-URL><d:href>/cal/u/inbox/</d:href></c:schedule-inbox-URL>\
<c:schedule-outbox-URL><d:href>/cal/u/outbox/</d:href></c:schedule-outbox-URL>\
<c:calendar-user-address-set>{addresses}</c:calendar-user-address-set>\
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"
        );
        let responses = parse(&xml).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            responses[0].schedule_inbox.as_deref(),
            Some("/cal/u/inbox/")
        );
        assert_eq!(
            responses[0].schedule_outbox.as_deref(),
            Some("/cal/u/outbox/")
        );
        assert_eq!(responses[0].user_addresses.len(), MAX_USER_ADDRESSES);
        assert_eq!(responses[0].user_addresses[0], "mailto:a@example.com");
    }

    #[test]
    fn calendar_properties_are_read() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"
 xmlns:cs="http://calendarserver.org/ns/" xmlns:a="http://apple.com/ns/ical/">
<d:response><d:href>/cal/u/</d:href><d:propstat><d:prop>
<c:calendar-home-set><d:href>/cal/u/</d:href></c:calendar-home-set>
<d:resourcetype><d:collection/></d:resourcetype></d:prop>
<d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/cal/u/home/</d:href><d:propstat><d:prop>
<d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
<d:displayname>Maison</d:displayname><a:calendar-color>#FF0000FF</a:calendar-color>
<c:supported-calendar-component-set><c:comp name="VEVENT"/><c:comp name="VTODO"></c:comp></c:supported-calendar-component-set>
<d:current-user-privilege-set><d:privilege><d:read/></d:privilege><d:privilege><d:write-content/></d:privilege></d:current-user-privilege-set>
<d:supported-report-set><d:supported-report><d:report><d:sync-collection/></d:report></d:supported-report></d:supported-report-set>
<cs:getctag>"c1"</cs:getctag><d:sync-token>https://s/1</d:sync-token>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/cal/u/inbox/</d:href><d:propstat><d:prop>
<c:schedule-default-calendar-URL><d:href>/cal/u/home/</d:href></c:schedule-default-calendar-URL>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/cal/u/home/a.ics</d:href><d:propstat><d:prop>
<d:getetag>"1"</d:getetag><c:calendar-data>BEGIN:VCALENDAR</c:calendar-data>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:sync-token>https://s/2</d:sync-token>
</d:multistatus>"#;
        let (responses, token) =
            parse_multistatus_token(xml.as_bytes(), 10).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(token.as_deref(), Some("https://s/2"));
        assert_eq!(responses[0].calendar_home_set.as_deref(), Some("/cal/u/"));
        assert!(!responses[0].calendar);
        let home = &responses[1];
        assert!(home.calendar && home.collection);
        assert_eq!(home.calendar_color.as_deref(), Some("#FF0000FF"));
        assert_eq!(
            home.components.as_deref(),
            Some(&["VEVENT".to_owned(), "VTODO".to_owned()][..])
        );
        assert_eq!(
            home.privileges.as_deref(),
            Some(&["read".to_owned(), "write-content".to_owned()][..])
        );
        assert_eq!(home.reports, ["sync-collection"]);
        assert_eq!(home.ctag.as_deref(), Some("\"c1\""));
        assert_eq!(home.sync_token.as_deref(), Some("https://s/1"));
        assert_eq!(
            responses[2].default_calendar.as_deref(),
            Some("/cal/u/home/")
        );
        assert_eq!(
            responses[3].calendar_data.as_deref(),
            Some("BEGIN:VCALENDAR")
        );
        assert_eq!(responses[3].components, None);
    }

    #[test]
    fn the_schedule_outbox_is_read() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
<d:response><d:href>/p/u/</d:href><d:propstat><d:prop>
<c:schedule-outbox-URL><d:href>/cal/u/outbox/</d:href></c:schedule-outbox-URL>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
</d:multistatus>"#;
        let responses = parse(xml).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            responses[0].schedule_outbox.as_deref(),
            Some("/cal/u/outbox/")
        );
        assert!(CALDAV_DISCOVERY_PROPFIND.contains("<c:schedule-outbox-URL/>"));
    }

    #[test]
    fn a_schedule_response_is_read() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<C:schedule-response xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
<C:response><C:recipient><D:href>mailto:ana@exemple.fr</D:href></C:recipient>
<C:request-status>2.0;Success</C:request-status>
<C:calendar-data>BEGIN:VCALENDAR&#13;
FREEBUSY:a&amp;b&#13;
END:VCALENDAR</C:calendar-data></C:response>
<C:response><C:recipient><D:href>mailto:x@exemple.fr</D:href></C:recipient>
<C:request-status>3.7;Invalid calendar user</C:request-status></C:response>
</C:schedule-response>"#;
        let answers = parse_schedule_response(xml.as_bytes(), 10).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            answers,
            vec![
                ScheduleAnswer {
                    recipient: "mailto:ana@exemple.fr".into(),
                    status: "2.0;Success".into(),
                    calendar_data: Some("BEGIN:VCALENDAR\r\nFREEBUSY:a&b\r\nEND:VCALENDAR".into()),
                },
                ScheduleAnswer {
                    recipient: "mailto:x@exemple.fr".into(),
                    status: "3.7;Invalid calendar user".into(),
                    calendar_data: None,
                },
            ]
        );
        // Trop de destinataires, DTD, document incomplet : refusés.
        assert_eq!(
            parse_schedule_response(xml.as_bytes(), 1),
            Err(CardDavError::TooLarge)
        );
        assert!(
            parse_schedule_response(
                b"<!DOCTYPE x [<!ENTITY a \"b\">]><C:schedule-response xmlns:C=\"c\"/>",
                10
            )
            .is_err()
        );
        assert!(parse_schedule_response(b"<C:schedule-response xmlns:C=\"c\">", 10).is_err());
        assert!(parse_schedule_response(&[0xff, 0xfe], 10).is_err());
    }

    #[test]
    fn calendar_requests_are_escaped() {
        let href = Href::parse("/c/a&b.ics").unwrap_or_else(|e| panic!("{e}"));
        let body = calendar_multiget(&[href]);
        assert!(body.contains("<d:href>/c/a&amp;b.ics</d:href>"));
        assert!(body.contains("calendar-multiget"));
        let sync = sync_collection("https://s/1?a&b");
        assert!(sync.contains("<d:sync-token>https://s/1?a&amp;b</d:sync-token>"));
    }

    #[test]
    fn multiget_hrefs_are_escaped() {
        let href = Href::parse("/b/a&b.vcf").unwrap_or_else(|e| panic!("{e}"));
        let body = multiget(&[href]);
        assert!(body.contains("<d:href>/b/a&amp;b.vcf</d:href>"));
        assert!(body.contains("addressbook-multiget"));
    }
}
