// Fichier d'agenda joint à un mail, de bout en bout, à la souris (locale
// fr imposée) :
// - un billet de train (fichier `billet.ics` sans méthode, type
//   `application/octet-stream`) déposé dans la boîte de réception : la
//   pièce jointe montre « Train Paris-Lyon, … » et « Ajouter à l'agenda »,
//   sans carte d'invitation ;
// - le bouton ouvre la fenêtre d'import ; ajouté à un nouvel agenda
//   « billet », le rendez-vous y entre ; ajouté une seconde fois, il est
//   reconnu : rien à importer ;
// - un programme publié (`METHOD:PUBLISH`, trois événements) montre
//   « 3 événements » ;
// - le billet modifié (même UID, version suivante) : un nouvel agenda est
//   proposé par défaut, et l'agenda « billet » nomme l'événement qui
//   serait modifié ;
// - une réunion organisée par l'utilisateur, ajoutée à l'agenda
//   « réunions », puis un mail piégé (même UID, version 99, autre horaire
//   et autre organisateur) : rien à importer, la réunion reste intacte ;
// - nettoyage, même après un échec : les agendas créés sont supprimés,
//   les messages déposés retirés du serveur, le compte retiré.
import { $, expect } from "@wdio/globals";
import {
  address,
  chooseOption,
  importDestination,
  addTestAccount,
  appendMessages,
  expungeMessages,
  openMenu,
  removeCalendarIfPresent,
  resetToMail,
} from "./helpers.mjs";

const TICKET = "Votre billet Paris-Lyon";
const TICKET_CHANGED = "Votre billet Paris-Lyon modifié";
const PROGRAMME = "Programme de la conférence";
const MEETING = "Ma réunion d'équipe";
const TRAPPED = "Billet pour la réunion";

/** Heure iCalendar UTC (`AAAAMMJJTHHMMSSZ`) dans `days` jours à `hour` h. */
function icalUtc(days, hour) {
  const d = new Date();
  d.setUTCDate(d.getUTCDate() + days);
  d.setUTCHours(hour, 0, 0, 0);
  return d
    .toISOString()
    .replace(/[-:]/g, "")
    .replace(/\.\d{3}/, "");
}

function vevent(uid, title, days) {
  return `BEGIN:VEVENT
UID:${uid}
DTSTAMP:${icalUtc(0, 8)}
DTSTART:${icalUtc(days, 9)}
DTEND:${icalUtc(days, 11)}
SUMMARY:${title}
LOCATION:Gare de Lyon
END:VEVENT
`;
}

/** Réunion `uid` de titre `title`, version `sequence`, organisée par
 * `organizer`, dans `days` jours. */
function meeting(uid, title, sequence, organizer, days) {
  return `BEGIN:VEVENT
UID:${uid}
DTSTAMP:${icalUtc(0, 8)}
SEQUENCE:${sequence}
DTSTART:${icalUtc(days, 14)}
DTEND:${icalUtc(days, 15)}
SUMMARY:${title}
ORGANIZER:mailto:${organizer}
ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:mallory@norelly.test
END:VEVENT
`;
}

function vcalendar(method, events) {
  return `BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Transport//e2e//FR
${method ? `METHOD:${method}\n` : ""}${events.join("")}END:VCALENDAR
`;
}

/** Mail de sujet `subject` avec la pièce jointe `name`. */
function mailWith(id, subject, type, name, ics) {
  return `From: Transport <billets@norelly.test>
To: ${address}
Subject: ${subject}
Date: Mon, 2 Nov 2026 08:00:00 +0000
Message-ID: <agenda-joint-${id}@norelly.test>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary="mix"

--mix
Content-Type: text/plain; charset=utf-8

Bon voyage.
--mix
Content-Type: ${type}
Content-Disposition: attachment; filename="${name}"

${ics}
--mix--
`;
}

const dialog = (title) =>
  $(`//*[@role="dialog"][@data-state="open"][.//*[normalize-space()="${title}"]]`);

/**
 * Aperçu d'une pièce jointe de `list` contenant `text`. Cherché dans le
 * texte de la page : le pilote de WebKit rend vide le texte d'un élément
 * qui peut être tronqué par des points de suspension, comme l'aperçu et
 * le nom d'une pièce jointe.
 */
const offer = (list, text) =>
  list.$(`.//*[contains(@class, "offer")][contains(normalize-space(), "${text}")]`);

/** Ouvre le mail de sujet `subject` ; renvoie la liste de ses pièces jointes. */
async function openMail(subject) {
  await $("nav").$("button*=Boîte de réception unifiée").click();
  const row = $(`span=${subject}`);
  await row.waitForDisplayed({ timeout: 90000 });
  await row.click();
  const list = $('ul[aria-label="Pièces jointes"]');
  await list.waitForDisplayed({ timeout: 30000 });
  return list;
}

describe("fichier d'agenda joint à un mail", () => {
  before(async () => {
    await appendMessages([
      mailWith(
        "billet",
        TICKET,
        "application/octet-stream",
        "billet.ics",
        vcalendar(null, [vevent("billet@norelly.test", "Train Paris-Lyon", 3)]),
      ),
      mailWith(
        "programme",
        PROGRAMME,
        "text/calendar; charset=utf-8; method=PUBLISH",
        "programme.ics",
        vcalendar("PUBLISH", [
          vevent("accueil@norelly.test", "Accueil", 4),
          vevent("ateliers@norelly.test", "Ateliers", 5),
          vevent("cloture@norelly.test", "Clôture", 6),
        ]),
      ),
      mailWith(
        "billet-modifie",
        TICKET_CHANGED,
        "application/octet-stream",
        "billet.ics",
        vcalendar(null, [
          vevent("billet@norelly.test", "Train Paris-Lyon", 3).replace(
            "LOCATION:Gare de Lyon",
            "SEQUENCE:1\nLOCATION:Gare de Bercy",
          ),
        ]),
      ),
      mailWith(
        "reunion",
        MEETING,
        "application/octet-stream",
        "reunion.ics",
        vcalendar(null, [meeting("equipe@norelly.test", "Réunion d'équipe", 0, address, 7)]),
      ),
      // Même UID, version 99, autre horaire, autre organisateur.
      mailWith(
        "piege",
        TRAPPED,
        "application/octet-stream",
        "billet.ics",
        vcalendar(null, [
          meeting("equipe@norelly.test", "Réunion déplacée", 99, "mallory@norelly.test", 8),
        ]),
      ),
    ]);
    await addTestAccount();
  });

  // Nettoyage, même après un échec : les agendas créés (gardés d'un
  // fichier de scénarios à l'autre), les messages déposés (ils pèseraient
  // sur la liste des scénarios suivants), puis le compte.
  after(async () => {
    await removeCalendarIfPresent("billet");
    await removeCalendarIfPresent("réunions");
    await resetToMail();
    await expungeMessages("agenda-joint-");
  });

  it("montre le billet et l'ajoute à un nouvel agenda", async () => {
    const list = await openMail(TICKET);
    await offer(list, "Train Paris-Lyon, ").waitForDisplayed({ timeout: 30000 });
    // Pas une invitation : aucune carte en tête du message.
    await expect($('section[aria-label^="Invitation"]')).not.toBeExisting();
    await list.$("button*=Ajouter à l'agenda").click();
    const preview = dialog("Importer un agenda");
    await preview.waitForDisplayed({ timeout: 20000 });
    await expect(preview.$("p*=billet.ics : 1 événement(s)")).toBeDisplayed();
    await chooseOption(preview, importDestination(preview), "new");
    await expect(preview.$('input[type="text"]')).toHaveValue("billet");
    await preview.$("button=Importer").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 20000 });
    await expect($("span*=1 événement(s) ajouté(s), 0 mis à jour.")).toBeDisplayed();
  });

  it("ajouté une seconde fois : reconnu, rien à importer", async () => {
    const list = await openMail(TICKET);
    await list.$("button*=Ajouter à l'agenda").click();
    const preview = dialog("Importer un agenda");
    await preview.waitForDisplayed({ timeout: 20000 });
    const select = importDestination(preview);
    const option = select.$("option=billet");
    await chooseOption(preview, select, await option.getAttribute("value"));
    await expect(preview.$("p=Tout est déjà dans cet agenda : rien à importer.")).toBeDisplayed();
    await preview.$("button=Annuler").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 10000 });
  });

  it("compte les événements d'un programme", async () => {
    const list = await openMail(PROGRAMME);
    await offer(list, "3 événements").waitForDisplayed({ timeout: 30000 });
    await expect(list.$("button*=Ajouter à l'agenda")).toBeDisplayed();
  });

  it("un billet modifié propose un nouvel agenda et nomme ce qui changerait", async () => {
    const list = await openMail(TICKET_CHANGED);
    await list.$("button*=Ajouter à l'agenda").click();
    const preview = dialog("Importer un agenda");
    await preview.waitForDisplayed({ timeout: 20000 });
    // Une pièce jointe qui modifierait un événement : nouvel agenda proposé.
    await expect(importDestination(preview)).toHaveValue("new");
    const select = importDestination(preview);
    const option = select.$("option=billet");
    await chooseOption(preview, select, await option.getAttribute("value"));
    await expect(preview.$("p=Événements de cet agenda qui seront modifiés :")).toBeDisplayed();
    await expect(preview.$("li=Train Paris-Lyon")).toBeDisplayed();
    await preview.$("button=Annuler").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 10000 });
  });

  it("une réunion de l'utilisateur ajoutée à l'agenda", async () => {
    const list = await openMail(MEETING);
    await list.$("button*=Ajouter à l'agenda").click();
    const preview = dialog("Importer un agenda");
    await preview.waitForDisplayed({ timeout: 20000 });
    await chooseOption(preview, importDestination(preview), "new");
    await preview.$('input[type="text"]').setValue("réunions");
    await preview.$("button=Importer").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 20000 });
  });

  it("un mail piégé ne modifie pas la réunion existante", async () => {
    const list = await openMail(TRAPPED);
    await list.$("button*=Ajouter à l'agenda").click();
    const preview = dialog("Importer un agenda");
    await preview.waitForDisplayed({ timeout: 20000 });
    const select = importDestination(preview);
    const option = select.$("option=réunions");
    await chooseOption(preview, select, await option.getAttribute("value"));
    await expect(preview.$("p=Tout est déjà dans cet agenda : rien à importer.")).toBeDisplayed();
    await expect(preview.$("button=Importer")).toBeDisabled();
    await preview.$("button=Annuler").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 10000 });
    // La réunion garde son titre dans l'agenda.
    await $("nav").$("button=Agenda").click();
    await $("#calendar-list-title").waitForDisplayed({ timeout: 10000 });
    await expect($("body")).not.toHaveText(expect.stringContaining("Réunion déplacée"));
  });

  for (const name of ["billet", "réunions"]) {
    it(`supprime l'agenda « ${name} »`, async () => {
      await $("nav").$("button=Agenda").click();
      await $("#calendar-list-title").waitForDisplayed({ timeout: 10000 });
      const menu = $(`button[aria-label="Actions de l'agenda « ${name} »"]`);
      await openMenu(menu);
      await $(
        '//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="Supprimer…"]]',
      ).click();
      const confirm = dialog(`Supprimer l'agenda « ${name} » ?`);
      await confirm.waitForDisplayed();
      await confirm.$("button=Supprimer l'agenda").click();
      await confirm.waitForDisplayed({ reverse: true, timeout: 10000 });
      await menu.waitForExist({ reverse: true, timeout: 10000 });
    });
  }
});
