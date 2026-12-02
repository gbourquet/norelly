// Données et gestes communs aux scénarios de captures d'écran
// (captures.e2e.mjs, inbox-dark.e2e.mjs) : même langue, même compte, mêmes
// messages, même taille de fenêtre.
import { readFileSync } from "node:fs";
import path from "node:path";
import { $, browser } from "@wdio/globals";
import { password } from "../specs/helpers.mjs";

export const lang = process.env.NORELLY_E2E_LANG ?? "fr";
export const out = process.env.NORELLY_E2E_CAPTURES;
if (!out) throw new Error("NORELLY_E2E_CAPTURES non défini (lancer via pnpm -C app e2e)");

const t = JSON.parse(readFileSync(path.resolve("messages", `${lang}.json`), "utf8"));

/** Message du catalogue, paramètres remplacés. */
export function msg(key, params = {}) {
  const text = t[key];
  if (typeof text !== "string") throw new Error(`clé absente du catalogue ${lang} : ${key}`);
  return text.replace(/\{(\w+)\}/g, (_, name) => String(params[name] ?? ""));
}

/** Compte de la capture : un utilisateur Dovecot par langue. */
export const user = lang === "fr" ? "marie" : "mary";
export const address = `${user}@norelly.test`;

export const content = {
  fr: {
    name: "Marie Durand",
    messages: [
      [
        "Alice Martin <alice@norelly.test>",
        "Pique-nique de dimanche",
        "Bonjour Marie,\n\nOn se retrouve dimanche à midi au parc ? J'apporte la tarte aux pommes.\n\nAlice",
      ],
      [
        "Paul Bernard <paul@norelly.test>",
        "Photos des vacances",
        "Coucou,\n\nVoici enfin les photos de l'été. Dis-moi lesquelles tu préfères !\n\nPaul",
      ],
      [
        "Mairie de Valfleuri <contact@norelly.test>",
        "Inscriptions à la bibliothèque",
        "Madame,\n\nLes inscriptions pour la nouvelle saison sont ouvertes jusqu'au 30 novembre.\n\nLe service culturel",
      ],
      [
        "Docteur Leroy <cabinet@norelly.test>",
        "Rappel de rendez-vous",
        "Bonjour,\n\nNous vous rappelons votre rendez-vous de mardi à 10 h 30.\n\nLe secrétariat",
      ],
    ],
    reply: "Avec plaisir, à dimanche ! Je prends les jus de fruits.",
    folder: "Jardin",
    renamed: "Potager",
    subfolder: "Cuisine",
    newFolder: "Santé",
    search: "tarte",
    suggest: "ler",
    labels: ["Associations", "Famille"],
    contacts: [
      ["Alice", "Martin", "alice@norelly.test", "Association des parents d'élèves"],
      ["Paul", "Bernard", "paul@norelly.test", ""],
      ["Jeanne", "Leroy", "jeanne@norelly.test", "Cabinet médical Leroy"],
    ],
    contactDetails: {
      title: "Présidente",
      street: "12 rue des Lilas",
      code: "69003",
      city: "Lyon",
      country: "France",
      label: "maison",
      website: "www.ape-valfleuri.example",
    },
    list: {
      name: "Famille",
      description: "Pour organiser les repas du dimanche",
      members: [
        ["ali", "Alice Martin"],
        ["pau", "Paul Bernard"],
      ],
      suggest: "fam",
    },
  },
  en: {
    name: "Mary Smith",
    messages: [
      [
        "Alice Martin <alice@norelly.test>",
        "Sunday picnic",
        "Hi Mary,\n\nShall we meet at the park on Sunday at noon? I'll bring the apple pie.\n\nAlice",
      ],
      [
        "Paul Brown <paul@norelly.test>",
        "Holiday photos",
        "Hello,\n\nHere are the summer photos at last. Tell me which ones you like best!\n\nPaul",
      ],
      [
        "Greenfield Town Hall <contact@norelly.test>",
        "Library registration",
        "Dear Ms Smith,\n\nRegistration for the new season is open until 30 November.\n\nThe culture department",
      ],
      [
        "Dr Lee's surgery <surgery@norelly.test>",
        "Appointment reminder",
        "Hello,\n\nThis is a reminder of your appointment on Tuesday at 10:30.\n\nThe front desk",
      ],
    ],
    reply: "Great, until Sunday! I can bring drinks.",
    folder: "Garden",
    renamed: "Vegetables",
    subfolder: "Recipes",
    newFolder: "Health",
    search: "pie",
    suggest: "lee",
    labels: ["Clubs", "Family"],
    contacts: [
      ["Alice", "Martin", "alice@norelly.test", "Parents' association"],
      ["Paul", "Brown", "paul@norelly.test", ""],
      ["Jane", "Lee", "jane@norelly.test", "Dr Lee's surgery"],
    ],
    contactDetails: {
      title: "Chair",
      street: "12 Lilac Street",
      code: "GL1 1AA",
      city: "Greenfield",
      country: "United Kingdom",
      label: "home",
      website: "www.greenfield-pta.example",
    },
    list: {
      name: "Family",
      description: "To organise Sunday lunches",
      members: [
        ["ali", "Alice Martin"],
        ["pau", "Paul Brown"],
      ],
      suggest: "fam",
    },
  },
}[lang];

/** Messages bruts, du plus récent au plus ancien (le premier est en tête de liste). */
export function rawMessages() {
  const base = Date.UTC(2026, 10, 4, 9, 0, 0);
  return content.messages.map(([from, subject, body], i) => {
    const date = new Date(base - i * 5 * 3600 * 1000).toUTCString().replace("GMT", "+0000");
    // Expéditeurs authentifiés par le serveur du compte (`authserv-id` du
    // domaine de l'hôte IMAP, imap.norelly.test).
    const domain = from.replace(/^.*@([^>]+)>?$/, "$1");
    return `Authentication-Results: mx.norelly.test; dmarc=pass header.from=${domain}
From: ${from}
To: ${content.name} <${address}>
Subject: ${subject}
Date: ${date}
Message-ID: <capture-${lang}-${i}@norelly.test>
MIME-Version: 1.0
Content-Type: text/plain; charset=utf-8

${body}
`;
  });
}

/** Invitations des captures, dans la langue de la capture : la réunion
 * d'Alice (organisatrice et expéditrice), la même envoyée par un tiers,
 * une répétition déplacée, la réunion organisée par le compte, à laquelle
 * Paul propose un autre horaire. */
export const invitations = {
  fr: {
    meeting: "Conseil d'école",
    location: "École Jules-Ferry – salle 3",
    spoof: "Point budget urgent",
    spoofFrom: "Service planning <planning@exemple.net>",
    moved: "Répétition de la chorale",
    movedSubject: "Invitation mise à jour : Répétition de la chorale",
    roomBefore: "Salle Jaune",
    roomAfter: "Salle Bleue",
    organized: "Préparation de la kermesse",
    proposalSubject: "Paul propose un autre horaire",
    proposalComment: "Plutôt l'après-midi, si possible",
  },
  en: {
    meeting: "School council",
    location: "Jules Verne School – room 3",
    spoof: "Urgent budget review",
    spoofFrom: "Scheduling desk <planning@exemple.net>",
    moved: "Choir rehearsal",
    movedSubject: "Updated invitation: Choir rehearsal",
    roomBefore: "Yellow room",
    roomAfter: "Blue room",
    organized: "Summer fair planning",
    proposalSubject: "Paul proposes a new time",
    proposalComment: "Afternoon would suit me better, if possible",
  },
}[lang];

/** Heure iCalendar UTC (`AAAAMMJJTHHMMSSZ`) dans `days` jours à `hour` h,
 * jours comptés depuis le passage (le conteneur est à l'heure UTC). */
export function icalUtc(days, hour) {
  const d = new Date();
  d.setUTCDate(d.getUTCDate() + days);
  d.setUTCHours(hour, 0, 0, 0);
  return d
    .toISOString()
    .replace(/[-:]/g, "")
    .replace(/\.\d{3}/, "");
}

/**
 * Mail iTIP de méthode `method` (texte lisible et `text/calendar` en
 * alternatives, comme Google), envoyé par `from` (authentifié par le
 * serveur du compte), dont l'événement est décrit par les lignes `vevent`.
 * Message-ID préfixé `capture-<langue>-invitation-` : retrouvé pour le
 * retirer de la boîte après les captures.
 */
export function itipMail({ id, from, subject, method = "REQUEST", vevent, minute = 0 }) {
  const domain = from.replace(/^.*@([^>]+)>?$/, "$1");
  const date = new Date(Date.UTC(2026, 10, 5, 10, minute, 0)).toUTCString().replace("GMT", "+0000");
  return `Authentication-Results: mx.norelly.test; dmarc=pass header.from=${domain}
From: ${from}
To: ${content.name} <${address}>
Subject: ${subject}
Date: ${date}
Message-ID: <capture-${lang}-invitation-${id}@norelly.test>
MIME-Version: 1.0
Content-Type: multipart/alternative; boundary="alt"

--alt
Content-Type: text/plain; charset=utf-8

${subject}
--alt
Content-Type: text/calendar; charset=utf-8; method=${method}

BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Norelly//captures//FR
METHOD:${method}
BEGIN:VEVENT
${vevent.join("\n")}
END:VEVENT
END:VCALENDAR
--alt--
`;
}

/** Organisatrice et participants des invitations d'Alice : Alice, le
 * compte (sans réponse), Paul (accepte), Jeanne ou Jane (peut-être). */
function guests() {
  const [, paul, other] = content.contacts;
  return [
    "ORGANIZER;CN=Alice Martin:mailto:alice@norelly.test",
    "ATTENDEE;CN=Alice Martin;ROLE=CHAIR;PARTSTAT=ACCEPTED:mailto:alice@norelly.test",
    `ATTENDEE;CN=${content.name};ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:${address}`,
    `ATTENDEE;CN=${paul[0]} ${paul[1]};PARTSTAT=ACCEPTED:mailto:${paul[2]}`,
    `ATTENDEE;CN=${other[0]} ${other[1]};PARTSTAT=TENTATIVE:mailto:${other[2]}`,
  ];
}

/** Invitation d'Alice, aujourd'hui de 12 h à 13 h (à côté du déjeuner de
 * l'agenda), envoyée par `from` (Alice elle-même par défaut). */
export function meetingInvitation(id, title, from = "Alice Martin <alice@norelly.test>") {
  return itipMail({
    id,
    from,
    subject: msg("invitation_label", { title }),
    vevent: [
      `UID:capture-${lang}-${id}@norelly.test`,
      `DTSTAMP:${icalUtc(0, 8)}`,
      `DTSTART:${icalUtc(0, 12)}`,
      `DTEND:${icalUtc(0, 13)}`,
      `SUMMARY:${title}`,
      `LOCATION:${invitations.location}`,
      ...guests(),
    ],
  });
}

/** Version `sequence` de la répétition d'Alice, dans une semaine (hors de
 * la semaine capturée), à 18 h + `shift`, dans la salle `room`. */
export function movedInvitation(sequence, shift, room, subject) {
  return itipMail({
    id: `moved-${sequence}`,
    from: "Alice Martin <alice@norelly.test>",
    subject,
    minute: sequence + 1,
    vevent: [
      `UID:capture-${lang}-moved@norelly.test`,
      `SEQUENCE:${sequence}`,
      `DTSTAMP:${icalUtc(0, 6 + sequence)}`,
      `DTSTART:${icalUtc(7, 18 + shift)}`,
      `DTEND:${icalUtc(7, 19 + shift)}`,
      `SUMMARY:${invitations.moved}`,
      `LOCATION:${room}`,
      ...guests(),
    ],
  });
}

/** Proposition (`METHOD:COUNTER`) de Paul sur la réunion `uid` du compte :
 * dans trois jours, de 14 h à 15 h, avec un mot. */
export function proposalMail(uid) {
  return itipMail({
    id: "proposal",
    from: content.messages[1][0],
    subject: invitations.proposalSubject,
    method: "COUNTER",
    minute: 10,
    vevent: [
      `UID:${uid}`,
      `DTSTAMP:${icalUtc(0, 8)}`,
      `DTSTART:${icalUtc(3, 14)}`,
      `DTEND:${icalUtc(3, 15)}`,
      `SUMMARY:${invitations.organized}`,
      `COMMENT:${invitations.proposalComment}`,
      `ORGANIZER:mailto:${address}`,
      `ATTENDEE;PARTSTAT=TENTATIVE:mailto:${content.contacts[1][2]}`,
    ],
  });
}

/** Enregistre une capture de la fenêtre. */
export async function capture(name) {
  // Laisse le temps aux transitions (focus, ouverture des fenêtres).
  await browser.pause(400);
  await browser.saveScreenshot(path.join(out, `${name}.png`));
}

/** Taille de la fenêtre de toutes les captures. */
export async function captureWindowSize() {
  try {
    await browser.setWindowSize(1200, 780);
  } catch {
    // Taille de l'écran virtuel (Xvfb) conservée.
  }
}

/**
 * Ajoute le compte de la capture à la souris, depuis l'écran d'accueil,
 * jusqu'à son apparition dans le panneau de gauche. `shot(nom)` est appelé
 * aux étapes capturées (sans effet pour un scénario qui ne les veut pas).
 */
export async function addCaptureAccount(shot) {
  await $("main")
    .$(`button=${msg("welcome_add_account")}`)
    .click();
  await $("#account-address").setValue(address);
  await $("#account-password").setValue(password);
  // Nom affiché qui imite une adresse : message sous le champ.
  await $("#account-name").setValue("support@banque.fr");
  await $("#account-name-error").waitForDisplayed({ timeout: 10000 });
  await shot("display-name-refused");
  await $("#account-name").setValue(content.name);
  await $("#account-name-error").waitForDisplayed({ reverse: true, timeout: 10000 });
  await shot("add-account");
  await $(`button=${msg("common_continue")}`).click();
  await $("#imap-host").waitForDisplayed({ timeout: 90000 });
  await $("#imap-port").setValue("31993");
  await $("#imap-username").setValue(user);
  await $("#smtp-port").setValue("1025");
  await $("#smtp-username").setValue("norelly");
  await shot("servers");
  await $(`button=${msg("add_test_and_add")}`).click();
  // Certificats autosignés du réseau de test : l'avertissement est capturé
  // une fois, puis la confiance est accordée (IMAP, puis SMTP).
  const entry = $(`span=${address}`);
  const trust = $(`button=${msg("add_cert_trust")}`);
  for (let i = 0; i < 2; i++) {
    await browser.waitUntil(
      async () => (await trust.isDisplayed()) || (await entry.isDisplayed()),
      {
        timeout: 60000,
      },
    );
    if (await entry.isDisplayed()) break;
    if (i === 0) await shot("certificate");
    await trust.click();
  }
  await entry.waitForDisplayed({ timeout: 60000 });
}
