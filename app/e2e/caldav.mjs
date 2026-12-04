// Faux serveur CalDAV des tests end-to-end (ADR-019), servi par le faux
// serveur CardDAV (e2e/carddav.mjs) sur le même hôte HTTPS,
// carddav.norelly.test : identifiants en HTTP Basic, utilisateur
// « norelly@norelly.test » (l'adresse du compte de test, proposée par
// Norelly) ou « norelly », mot de passe NORELLY_E2E_PASSWORD (celui du
// courrier). Même chemin de découverte qu'un serveur réel :
// /.well-known/caldav redirige vers /cal/, principal
// /cal/principals/norelly/ (agenda par défaut : maison/), dossier
// /cal/calendars/norelly/ avec trois collections :
// - maison/ : modifiable, un événement « Rendez-vous e2e » demain ;
// - feries/ : lecture seule (aucun droit d'écriture) ;
// - taches/ : tâches seulement (VTODO), jamais proposée.
// Pas de `sync-collection` : Norelly compare la liste des objets (ETag) à
// chaque changement d'étiquette (getctag) de l'agenda.

const password = process.env.NORELLY_E2E_PASSWORD ?? "";
const accepted = ["norelly@norelly.test", "norelly"].map(
  (user) => `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`,
);
const principal = "/cal/principals/norelly/";
const home = "/cal/calendars/norelly/";

/** Collections : nom, couleur, composants acceptés, écriture permise. */
const calendars = new Map([
  [`${home}maison/`, { name: "Maison", color: "#3A7BD5FF", comps: ["VEVENT"], writable: true }],
  [`${home}feries/`, { name: "Jours fériés", color: "#D53A3AFF", comps: ["VEVENT"], writable: false }],
  [`${home}taches/`, { name: "Tâches", color: null, comps: ["VTODO"], writable: false }],
]);

let version = 0;
/** Étiquette (getctag) de chaque agenda, changée à chaque écriture. */
const ctags = new Map([...calendars.keys()].map((path) => [path, "ctag-0"]));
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

store(`${home}maison/rendez-vous.ics`, event("rdv@norelly.test", 1, "Rendez-vous e2e"));
store(`${home}feries/ferie.ics`, event("ferie-en-ligne@norelly.test", 2, "Férié en ligne e2e"));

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
              `<c:schedule-default-calendar-URL><d:href>${home}maison/</d:href></c:schedule-default-calendar-URL>`,
          ),
        );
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
    default:
      reply(res, 405);
      return true;
  }
}
