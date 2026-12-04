// Faux serveur CardDAV des tests end-to-end (ADR-014), sur le réseau
// interne : HTTPS sur le port 443 (certificat signé par une autorité de
// test limitée à carddav.norelly.test), identifiants en HTTP Basic
// (utilisateur « norelly », mot de passe NORELLY_E2E_PASSWORD). Même
// chemin de découverte qu'un serveur réel : /.well-known/carddav redirige
// vers /dav/, principal /dav/principals/norelly/, dossier
// /dav/books/norelly/, carnet contacts/. Un carnet de départ porte une
// fiche, « Camille Durand ». Le port de contrôle 8080 (HTTP, lu par les
// scénarios et jamais par l'application) rend les fiches du carnet.
//
// Il publie aussi un agenda public (abonnement par lien, sans
// identifiants) : GET /agendas/feries.ics?jeton=e2e, iCalendar avec ETag,
// « 304 » si rien n'a changé. Un jour férié demain ; après un POST sur
// /agendas/suivant du port de contrôle, un match le surlendemain en plus.
//
// Il sert enfin l'agenda en ligne d'un compte (CalDAV, e2e/caldav.mjs) ;
// GET /agenda-en-ligne sur le port de contrôle rend ses objets,
// GET /agenda-en-ligne/partages les personnes invitées à ses agendas ;
// POST /agenda-en-ligne/envoi-serveur/oui (ou /non) fait annoncer (ou
// non) l'envoi des invitations par le serveur ; POST
// /agenda-en-ligne/reinitialiser remet son état de départ.
import fs from "node:fs";
import http from "node:http";
import https from "node:https";
import {
  handleCalDav,
  onlineCalendarObjects,
  onlineCalendarSharees,
  resetOnlineCalendar,
  setServerScheduling,
} from "./caldav.mjs";

const user = "norelly";
const password = process.env.NORELLY_E2E_PASSWORD ?? "";
const expected = `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`;
const home = `/dav/books/${user}/`;
const book = `${home}contacts/`;
const principal = `/dav/principals/${user}/`;

let version = 0;
/** Fiches du carnet, par chemin. */
const cards = new Map();
function put(path, data) {
  version += 1;
  const etag = `"v${version}"`;
  cards.set(path, { etag, data });
  return etag;
}
put(
  `${book}camille.vcf`,
  [
    "BEGIN:VCARD",
    "VERSION:3.0",
    "UID:camille",
    "FN:Camille Durand",
    "N:Durand;Camille;;;",
    "EMAIL;TYPE=INTERNET:camille.durand@norelly.test",
    "TEL;TYPE=CELL:06 11 22 33 44",
    "BDAY:19850412",
    "END:VCARD",
    "",
  ].join("\r\n"),
);

const escape = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const response = (href, props) =>
  `<d:response><d:href>${escape(href)}</d:href><d:propstat><d:prop>${props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>`;
const multistatus = (body) =>
  `<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">${body}</d:multistatus>`;
const bookProps =
  "<d:resourcetype><d:collection/><card:addressbook/></d:resourcetype><d:displayname>Contacts</d:displayname>";

function reply(res, status, body = "", headers = {}) {
  res.writeHead(status, { "Content-Length": Buffer.byteLength(body), ...headers });
  res.end(body);
}

/** Version de l'agenda publié : 1, puis 2 avec un match en plus. */
let feedVersion = 1;

/** Date `AAAAMMJJ` du jour à `offset` jours d'aujourd'hui (UTC). */
function dayFromNow(offset) {
  const day = new Date(Date.now() + offset * 86_400_000);
  return day.toISOString().slice(0, 10).replaceAll("-", "");
}

function publishedFeed() {
  const event = (uid, offset, summary) =>
    [
      "BEGIN:VEVENT",
      `UID:${uid}`,
      "DTSTAMP:20260101T000000Z",
      `DTSTART;VALUE=DATE:${dayFromNow(offset)}`,
      `DTEND;VALUE=DATE:${dayFromNow(offset + 1)}`,
      `SUMMARY:${summary}`,
      "END:VEVENT",
    ].join("\r\n");
  const events = [event("ferie@norelly.test", 1, "Jour férié e2e")];
  if (feedVersion > 1) events.push(event("match@norelly.test", 2, "Match e2e"));
  return [
    "BEGIN:VCALENDAR",
    "VERSION:2.0",
    "PRODID:-//Norelly//e2e//FR",
    ...events,
    "END:VCALENDAR",
    "",
  ].join("\r\n");
}

/** Agenda publié : public, conditionnel (ETag). */
function serveFeed(req, res, url) {
  if (req.method !== "GET" || url.searchParams.get("jeton") !== "e2e") return reply(res, 404);
  const etag = `"feed-${feedVersion}"`;
  if (req.headers["if-none-match"] === etag) return reply(res, 304, "", { ETag: etag });
  return reply(res, 200, publishedFeed(), {
    "Content-Type": "text/calendar; charset=utf-8",
    ETag: etag,
  });
}

function handle(req, res, body) {
  const url = new URL(req.url, "https://carddav.norelly.test");
  if (url.pathname === "/agendas/feries.ics") return serveFeed(req, res, url);
  if (handleCalDav(req, res, body, reply)) return;
  if (req.headers.authorization !== expected) {
    return reply(res, 401, "", { "WWW-Authenticate": 'Basic realm="norelly-e2e"' });
  }
  const path = decodeURI(new URL(req.url, "https://carddav.norelly.test").pathname);
  const xml = (text) =>
    reply(res, 207, multistatus(text), { "Content-Type": "application/xml; charset=utf-8" });
  const depth = req.headers.depth ?? "0";
  switch (req.method) {
    case "PROPFIND":
      if (path === "/.well-known/carddav") return reply(res, 301, "", { Location: "/dav/" });
      if (path === "/dav/" || path === "/")
        return xml(
          response(
            path,
            `<d:current-user-principal><d:href>${principal}</d:href></d:current-user-principal><d:resourcetype><d:collection/></d:resourcetype>`,
          ),
        );
      if (path === principal)
        return xml(
          response(
            path,
            `<card:addressbook-home-set><d:href>${home}</d:href></card:addressbook-home-set>`,
          ),
        );
      if (path === home)
        return xml(
          response(home, "<d:resourcetype><d:collection/></d:resourcetype>") +
            (depth === "1" ? response(book, bookProps) : ""),
        );
      if (path === book) {
        let text = response(book, bookProps);
        if (depth === "1")
          for (const [href, card] of cards)
            text += response(href, `<d:getetag>${escape(card.etag)}</d:getetag><d:resourcetype/>`);
        return xml(text);
      }
      return reply(res, 404);
    case "REPORT": {
      if (path !== book) return reply(res, 404);
      let text = "";
      for (const match of body.matchAll(/href>([^<]+)</g)) {
        const href = match[1].replace(/&amp;/g, "&");
        const card = cards.get(href);
        text += card
          ? response(
              href,
              `<d:getetag>${escape(card.etag)}</d:getetag><card:address-data>${escape(card.data)}</card:address-data>`,
            )
          : `<d:response><d:href>${escape(href)}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>`;
      }
      return xml(text);
    }
    case "PUT": {
      if (!path.startsWith(book) || path === book) return reply(res, 404);
      const current = cards.get(path);
      const ifMatch = req.headers["if-match"];
      const create = req.headers["if-none-match"] === "*";
      if (create ? current !== undefined : current === undefined || current.etag !== ifMatch) {
        return reply(res, 412);
      }
      return reply(res, create ? 201 : 204, "", { ETag: put(path, body) });
    }
    case "DELETE": {
      const current = cards.get(path);
      if (current === undefined) return reply(res, 404);
      if (current.etag !== req.headers["if-match"]) return reply(res, 412);
      cards.delete(path);
      return reply(res, 204);
    }
    default:
      return reply(res, 405);
  }
}

https
  .createServer(
    { cert: fs.readFileSync("/certs/tls.crt"), key: fs.readFileSync("/certs/tls.key") },
    (req, res) => {
      const chunks = [];
      req.on("data", (c) => chunks.push(c));
      req.on("end", () => handle(req, res, Buffer.concat(chunks).toString("utf8")));
    },
  )
  .listen(443);

http
  .createServer((req, res) => {
    if (req.method === "POST" && req.url === "/agendas/suivant") {
      feedVersion += 1;
      return reply(res, 204);
    }
    if (req.method === "POST" && req.url === "/agenda-en-ligne/reinitialiser") {
      resetOnlineCalendar();
      return reply(res, 204);
    }
    if (req.method === "POST" && req.url?.startsWith("/agenda-en-ligne/envoi-serveur/")) {
      setServerScheduling(req.url.endsWith("/oui"));
      return reply(res, 204);
    }
    if (req.url === "/agenda-en-ligne/partages") {
      res.writeHead(200, { "Content-Type": "application/json" });
      return res.end(JSON.stringify(onlineCalendarSharees()));
    }
    if (req.url === "/agenda-en-ligne") {
      res.writeHead(200, { "Content-Type": "application/json" });
      return res.end(JSON.stringify(onlineCalendarObjects()));
    }
    const body = JSON.stringify([...cards.values()].map((c) => c.data));
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(body);
  })
  .listen(8080);

console.log("serveur CardDAV prêt");
