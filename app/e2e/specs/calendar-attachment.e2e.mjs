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
// - nettoyage : l'agenda créé est supprimé, le compte retiré.
import { $, expect } from "@wdio/globals";
import { address, addTestAccount, appendMessages, resetToMail } from "./helpers.mjs";

const TICKET = "Votre billet Paris-Lyon";
const PROGRAMME = "Programme de la conférence";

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
Message-ID: <${id}@norelly.test>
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

after(resetToMail);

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
    ]);
    await addTestAccount();
  });

  after(resetToMail);

  it("montre le billet et l'ajoute à un nouvel agenda", async () => {
    const list = await openMail(TICKET);
    await expect(list).toHaveText(expect.stringContaining("Train Paris-Lyon, "), {
      wait: 30000,
    });
    // Pas une invitation : aucune carte en tête du message.
    await expect($('section[aria-label^="Invitation"]')).not.toBeExisting();
    await list.$("button*=Ajouter à l'agenda").click();
    const preview = dialog("Importer un agenda");
    await preview.waitForDisplayed({ timeout: 20000 });
    await expect(preview.$("p*=billet.ics : 1 événement(s)")).toBeDisplayed();
    await preview.$("select").selectByAttribute("value", "new");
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
    const select = preview.$("select");
    const option = select.$("option=billet");
    await select.selectByAttribute("value", await option.getAttribute("value"));
    await expect(preview.$("p=Tout est déjà dans cet agenda : rien à importer.")).toBeDisplayed();
    await preview.$("button=Annuler").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 10000 });
  });

  it("compte les événements d'un programme", async () => {
    const list = await openMail(PROGRAMME);
    await expect(list).toHaveText(expect.stringContaining("3 événements"), { wait: 30000 });
    await expect(list.$("button*=Ajouter à l'agenda")).toBeDisplayed();
  });

  it("supprime l'agenda créé", async () => {
    await $("nav").$("button=Agenda").click();
    await $("#calendar-list-title").waitForDisplayed({ timeout: 10000 });
    await $('button[aria-label="Actions de l\'agenda « billet »"]').click();
    await $(
      '//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="Supprimer…"]]',
    ).click();
    const confirm = dialog("Supprimer l'agenda « billet » ?");
    await confirm.waitForDisplayed();
    await confirm.$("button=Supprimer l'agenda").click();
    await confirm.waitForDisplayed({ reverse: true, timeout: 10000 });
  });
});
