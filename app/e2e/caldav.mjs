// Faux serveur CalDAV des tests end-to-end (ADR-019), servi par le faux
// serveur CardDAV (e2e/carddav.mjs) sur le même hôte HTTPS,
// carddav.norelly.test : identifiants en HTTP Basic, utilisateur
// « norelly@norelly.test » (l'adresse du compte de test, proposée par
// Norelly) ou « norelly », mot de passe NORELLY_E2E_PASSWORD (celui du
// courrier). Même chemin de découverte qu'un serveur réel :
// /.well-known/caldav redirige vers /cal/, principal
// /cal/principals/norelly/ (agenda par défaut : maison/), dossier
// /cal/calendars/norelly/ avec quatre collections :
// - maison/ : modifiable, un événement « Rendez-vous e2e » demain ;
// - feries/ : lecture seule (aucun droit d'écriture) ;
// - taches/ : liste de tâches (VTODO seulement), modifiable, une tâche
//   « Pain en ligne e2e » ; proposée comme liste, jamais comme agenda ;
// - lectures/ : liste de tâches en lecture seule, une tâche « Roman en
//   ligne e2e ».
// Pas de `sync-collection` : Norelly compare la liste des objets (ETag) à
// chaque changement d'étiquette (getctag) de l'agenda.
//
// Partage (extension CalendarServer) : maison/ se partage (personnes
// invitées lues et changées par POST sur l'agenda) ; feries/ est en
// lecture seule, donc pas partageable. Boîte de notifications
// /cal/notifications/norelly/ : une invitation de Bob à « Famille », qui,
// acceptée (POST invite-reply sur le dossier des agendas), ajoute
// famille/ (partagé avec l'utilisateur, un événement « Repas de famille
// e2e » demain) et répond par son adresse (shared-as).
//
// Envoi des invitations par le serveur (RFC 6638), seulement après
// setServerScheduling(true) (port de contrôle) : OPTIONS annonce
// `calendar-auto-schedule` dans l'en-tête DAV, le principal cite ses
// boîtes de réception et d'envoi (vides) et l'adresse du compte de test.
//
// resetOnlineCalendar() (port de contrôle) remet cet état de départ : un
// scénario n'hérite pas de ce qu'un autre a laissé (agenda partagé
// accepté, objets créés, personnes invitées, envoi par le serveur).

const password = process.env.NORELLY_E2E_PASSWORD ?? "";
const accepted = ["norelly@norelly.test", "norelly"].map(
  (user) => `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`,
);
const principal = "/cal/principals/norelly/";
const home = "/cal/calendars/norelly/";
const notifications = "/cal/notifications/norelly/";
const scheduleInbox = "/cal/inbox/norelly/";
const scheduleOutbox = "/cal/outbox/norelly/";

/** Le serveur annonce l'envoi des invitations (`calendar-auto-schedule`). */
let serverScheduling = false;

/** Active ou coupe l'envoi des invitations par le serveur (port de
 * contrôle) ; coupé par défaut, comme pour les autres scénarios. */
export function setServerScheduling(on) {
  serverScheduling = on;
}

/** Collections : nom, couleur, composants acceptés, écriture permise. */
const calendars = new Map();

let version = 0;
/** Étiquette (getctag) de chaque agenda, changée à chaque écriture. */
const ctags = new Map();
/** Objets, par chemin : ETag et iCalendar. */
const objects = new Map();

function store(path, data) {
  version += 1;
  const etag = `"e${version}"`;
  objects.set(path, { etag, data });
  ctags.set(path.slice(0, path.lastIndexOf("/") + 1), `ctag-${version}`);
  return etag;
}

/** Date `AAAAMMJJ` du jour à `offset` jours d'aujourd'hui (UTC). */
function dayFromNow(offset) {
  const day = new Date(Date.now() + offset * 86_400_000);
  return day.toISOString().slice(0, 10).replaceAll("-", "");
}

function todo(uid, summary) {
  return [
    "BEGIN:VCALENDAR",
    "VERSION:2.0",
    "PRODID:-//Norelly//e2e caldav//FR",
    "BEGIN:VTODO",
    `UID:${uid}`,
    "DTSTAMP:20260101T000000Z",
    "LAST-MODIFIED:20260101T000000Z",
    `SUMMARY:${summary}`,
    "STATUS:NEEDS-ACTION",
    "END:VTODO",
    "END:VCALENDAR",
    "",
  ].join("\r\n");
}

function event(uid, offset, summary) {
  return [
    "BEGIN:VCALENDAR",
    "VERSION:2.0",
    "PRODID:-//Norelly//e2e caldav//FR",
    "BEGIN:VEVENT",
    `UID:${uid}`,
    "DTSTAMP:20260101T000000Z",
    "LAST-MODIFIED:20260101T000000Z",
    `DTSTART:${dayFromNow(offset)}T090000Z`,
    `DTEND:${dayFromNow(offset)}T100000Z`,
    `SUMMARY:${summary}`,
    "END:VEVENT",
    "END:VCALENDAR",
    "",
  ].join("\r\n");
}

/** Personnes invitées à chaque agenda : désignation, droit, réponse. */
const sharees = new Map();
/** Agendas partagés avec l'utilisateur. */
const sharedWithMe = new Set();
/** Invitations reçues, en attente. */
const invites = [];

/** Remet l'état de départ du serveur (port de contrôle) : quatre
 * collections, deux événements, deux tâches, une invitation en attente, rien de
 * partagé, envoi des invitations par le serveur coupé. Les ETag et
 * étiquettes continuent de croître : un client ne prend jamais un objet
 * remis pour l'ancien. */
export function resetOnlineCalendar() {
  calendars.clear();
  calendars.set(`${home}maison/`, {
    name: "Maison",
    color: "#3A7BD5FF",
    comps: ["VEVENT"],
    writable: true,
  });
  calendars.set(`${home}feries/`, {
    name: "Jours fériés",
    color: "#D53A3AFF",
    comps: ["VEVENT"],
    writable: false,
  });
  calendars.set(`${home}taches/`, {
    name: "Tâches",
    color: null,
    comps: ["VTODO"],
    writable: true,
  });
  calendars.set(`${home}lectures/`, {
    name: "Lectures",
    color: null,
    comps: ["VTODO"],
    writable: false,
  });
  ctags.clear();
  for (const path of calendars.keys()) ctags.set(path, `ctag-${version}`);
  objects.clear();
  store(`${home}maison/rendez-vous.ics`, event("rdv@norelly.test", 1, "Rendez-vous e2e"));
  store(`${home}feries/ferie.ics`, event("ferie-en-ligne@norelly.test", 2, "Férié en ligne e2e"));
  store(`${home}taches/pain.ics`, todo("pain-en-ligne@norelly.test", "Pain en ligne e2e"));
  store(`${home}lectures/roman.ics`, todo("roman-en-ligne@norelly.test", "Roman en ligne e2e"));
  sharees.clear();
  sharees.set(`${home}maison/`, []);
  sharedWithMe.clear();
  invites.length = 0;
  invites.push({
    uid: "invitation-famille-e2e",
    host: "/cal/calendars/bob/famille/",
    owner: "mailto:bob@norelly.test",
    ownerName: "Bob",
    name: "Famille",
    access: "read-write",
  });
  serverScheduling = false;
}

resetOnlineCalendar();

const escape = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const ok = (href, props) =>
  `<d:response><d:href>${escape(href)}</d:href><d:propstat><d:prop>${props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>`;
const multistatus = (body) =>
  `<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:a="http://apple.com/ns/ical/">${body}</d:multistatus>`;

function calendarProps(path) {
  const calendar = calendars.get(path);
  const privileges = calendar.writable
    ? "<d:privilege><d:read/></d:privilege><d:privilege><d:write-content/></d:privilege>"
    : "<d:privilege><d:read/></d:privilege>";
  return (
    "<d:resourcetype><d:collection/><c:calendar/></d:resourcetype>" +
    `<d:displayname>${escape(calendar.name)}</d:displayname>` +
    (calendar.color ? `<a:calendar-color>${calendar.color}</a:calendar-color>` : "") +
    `<c:supported-calendar-component-set>${calendar.comps.map((c) => `<c:comp name="${c}"/>`).join("")}</c:supported-calendar-component-set>` +
    `<d:current-user-privilege-set>${privileges}</d:current-user-privilege-set>` +
    `<cs:getctag>${ctags.get(path)}</cs:getctag>`
  );
}

/** Propriétés de partage d'un agenda (PROPFIND qui demande `invite`). */
function shareProps(path) {
  const calendar = calendars.get(path);
  if (sharedWithMe.has(path))
    return "<d:resourcetype><d:collection/><c:calendar/><cs:shared/></d:resourcetype>";
  let props = "<d:resourcetype><d:collection/><c:calendar/></d:resourcetype>";
  if (!calendar.writable || !sharees.has(path)) return props;
  props += "<cs:allowed-sharing-modes><cs:can-be-shared/></cs:allowed-sharing-modes><cs:invite>";
  for (const s of sharees.get(path))
    props +=
      `<cs:user><d:href>${escape(s.href)}</d:href><cs:invite-noresponse/>` +
      `<cs:access><cs:${s.access}/></cs:access></cs:user>`;
  return `${props}</cs:invite>`;
}

/** Notification d'une invitation reçue. */
function notification(invite) {
  return (
    `<?xml version="1.0" encoding="utf-8"?><cs:notification xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/">` +
    `<cs:dtstamp>20260101T000000Z</cs:dtstamp><cs:invite-notification>` +
    `<cs:uid>${escape(invite.uid)}</cs:uid><d:href>mailto:norelly@norelly.test</d:href>` +
    `<cs:invite-noresponse/><cs:hosturl><d:href>${escape(invite.host)}</d:href></cs:hosturl>` +
    `<cs:organizer><d:href>${escape(invite.owner)}</d:href><cs:common-name>${escape(invite.ownerName)}</cs:common-name></cs:organizer>` +
    `<cs:access><cs:${invite.access}/></cs:access><cs:summary>${escape(invite.name)}</cs:summary>` +
    `</cs:invite-notification></cs:notification>`
  );
}

/** Texte du premier élément `name` (nom local) d'un corps XML. */
function bodyText(body, name) {
  const match = body.match(new RegExp(`:${name}>([^<]*)<`));
  return match ? match[1].replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&") : null;
}

/** Personnes invitées aux agendas, pour le port de contrôle. */
export function onlineCalendarSharees() {
  return Object.fromEntries(sharees);
}

/** Objets d'un agenda (chemin, ETag, iCalendar). */
function objectsOf(calendar) {
  return [...objects].filter(([path]) => path.startsWith(calendar) && path !== calendar);
}

/** Objets de tous les agendas, pour le port de contrôle. */
export function onlineCalendarObjects() {
  return Object.fromEntries([...objects].map(([path, o]) => [path, o.data]));
}

/** Requête CalDAV (sous /cal/ ou /.well-known/caldav) ; faux si le chemin
 * n'est pas celui de l'agenda en ligne. */
export function handleCalDav(req, res, body, reply) {
  const path = decodeURI(new URL(req.url, "https://carddav.norelly.test").pathname);
  if (path !== "/.well-known/caldav" && !path.startsWith("/cal/")) return false;
  if (!accepted.includes(req.headers.authorization)) {
    reply(res, 401, "", { "WWW-Authenticate": 'Basic realm="norelly-e2e-caldav"' });
    return true;
  }
  const xml = (text) =>
    reply(res, 207, multistatus(text), { "Content-Type": "application/xml; charset=utf-8" });
  const depth = req.headers.depth ?? "0";
  const calendarPath = path.slice(0, path.lastIndexOf("/") + 1);
  switch (req.method) {
    case "PROPFIND": {
      if (path === "/.well-known/caldav") {
        reply(res, 301, "", { Location: "/cal/" });
        return true;
      }
      if (path === "/cal/") {
        xml(
          ok(
            path,
            `<d:current-user-principal><d:href>${principal}</d:href></d:current-user-principal><d:resourcetype><d:collection/></d:resourcetype>`,
          ),
        );
        return true;
      }
      if (path === principal) {
        xml(
          ok(
            path,
            `<c:calendar-home-set><d:href>${home}</d:href></c:calendar-home-set>` +
              `<c:schedule-default-calendar-URL><d:href>${home}maison/</d:href></c:schedule-default-calendar-URL>` +
              `<cs:notification-URL><d:href>${notifications}</d:href></cs:notification-URL>` +
              (serverScheduling
                ? `<c:schedule-inbox-URL><d:href>${scheduleInbox}</d:href></c:schedule-inbox-URL>` +
                  `<c:schedule-outbox-URL><d:href>${scheduleOutbox}</d:href></c:schedule-outbox-URL>` +
                  "<c:calendar-user-address-set><d:href>mailto:norelly@norelly.test</d:href></c:calendar-user-address-set>"
                : ""),
          ),
        );
        return true;
      }
      if (serverScheduling && path === scheduleInbox) {
        xml(ok(path, "<d:resourcetype><d:collection/><c:schedule-inbox/></d:resourcetype>"));
        return true;
      }
      if (path === notifications) {
        let text = ok(path, "<d:resourcetype><d:collection/><cs:notification/></d:resourcetype>");
        if (depth === "1")
          invites.forEach((_, n) => (text += ok(`${path}${n}.xml`, "<d:resourcetype/>")));
        xml(text);
        return true;
      }
      if (calendars.has(path) && body.includes("invite")) {
        xml(ok(path, shareProps(path)));
        return true;
      }
      if (path === home) {
        let text = ok(home, "<d:resourcetype><d:collection/></d:resourcetype>");
        if (depth === "1") for (const c of calendars.keys()) text += ok(c, calendarProps(c));
        xml(text);
        return true;
      }
      if (calendars.has(path)) {
        let text = ok(path, calendarProps(path));
        if (depth === "1")
          for (const [href, o] of objectsOf(path))
            text += ok(href, `<d:getetag>${escape(o.etag)}</d:getetag><d:resourcetype/>`);
        xml(text);
        return true;
      }
      reply(res, 404);
      return true;
    }
    case "GET": {
      const invite = path.startsWith(notifications)
        ? invites[Number(path.slice(notifications.length).replace(/\.xml$/, ""))]
        : undefined;
      if (invite === undefined) reply(res, 404);
      else
        reply(res, 200, notification(invite), { "Content-Type": "application/xml; charset=utf-8" });
      return true;
    }
    case "POST": {
      if (sharees.has(path) && body.includes(":share")) {
        const href = bodyText(body, "href");
        if (href === null) {
          reply(res, 400);
          return true;
        }
        const others = sharees.get(path).filter((s) => s.href !== href);
        if (!body.includes(":remove>"))
          others.push({ href, access: body.includes(":read-write/>") ? "read-write" : "read" });
        sharees.set(path, others);
        reply(res, 200);
        return true;
      }
      if (path === home && body.includes(":invite-reply")) {
        const n = invites.findIndex((i) => i.uid === bodyText(body, "in-reply-to"));
        if (n < 0) {
          reply(res, 404);
          return true;
        }
        const [invite] = invites.splice(n, 1);
        if (!body.includes(":invite-accepted/>")) {
          reply(res, 200);
          return true;
        }
        const shared = `${home}famille/`;
        calendars.set(shared, {
          name: invite.name,
          color: "#2E8540FF",
          comps: ["VEVENT"],
          writable: true,
        });
        sharedWithMe.add(shared);
        ctags.set(shared, "ctag-0");
        store(`${shared}repas.ics`, event("repas@norelly.test", 1, "Repas de famille e2e"));
        reply(
          res,
          200,
          `<?xml version="1.0" encoding="utf-8"?><cs:shared-as xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:href>${shared}</d:href></cs:shared-as>`,
          { "Content-Type": "application/xml; charset=utf-8" },
        );
        return true;
      }
      reply(res, 405);
      return true;
    }
    case "REPORT": {
      if (!calendars.has(path) || !body.includes("calendar-multiget")) {
        reply(res, 404);
        return true;
      }
      let text = "";
      for (const match of body.matchAll(/href>([^<]+)</g)) {
        const href = match[1].replace(/&amp;/g, "&");
        const o = objects.get(href);
        text += o
          ? ok(
              href,
              `<d:getetag>${escape(o.etag)}</d:getetag><c:calendar-data>${escape(o.data)}</c:calendar-data>`,
            )
          : `<d:response><d:href>${escape(href)}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>`;
      }
      xml(text);
      return true;
    }
    case "PUT": {
      const calendar = calendars.get(calendarPath);
      if (calendar === undefined || path === calendarPath) {
        reply(res, 404);
        return true;
      }
      if (!calendar.writable) {
        reply(res, 403);
        return true;
      }
      const current = objects.get(path);
      const create = req.headers["if-none-match"] === "*";
      if (create ? current !== undefined : current?.etag !== req.headers["if-match"]) {
        reply(res, 412);
        return true;
      }
      reply(res, create ? 201 : 204, "", { ETag: store(path, body) });
      return true;
    }
    case "DELETE": {
      const current = objects.get(path);
      if (current === undefined) reply(res, 404);
      else if (!calendars.get(calendarPath)?.writable) reply(res, 403);
      else if (current.etag !== req.headers["if-match"]) reply(res, 412);
      else {
        objects.delete(path);
        version += 1;
        ctags.set(calendarPath, `ctag-${version}`);
        reply(res, 204);
      }
      return true;
    }
    case "OPTIONS": {
      const dav = serverScheduling
        ? "1, 3, calendar-access, calendar-auto-schedule"
        : "1, 3, calendar-access";
      reply(res, 200, "", { DAV: dav, Allow: "OPTIONS, GET, PUT, DELETE, PROPFIND, REPORT, POST" });
      return true;
    }
    default:
      reply(res, 405);
      return true;
  }
}
