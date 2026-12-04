// Partage de l'agenda de bout en bout, à la souris (locale fr imposée) :
// - « Exporter… » du menu « ⋯ » d'un agenda ouvre le sélecteur
//   d'enregistrement du système ; le fichier iCalendar est écrit par Rust
//   (nom de l'agenda, fuseau décrit, lignes CRLF repliées à 75 octets,
//   aucune méthode iTIP) et le bilan s'affiche sous la liste ;
// - « Envoyer par mail » dans la fiche d'un événement ouvre l'éditeur sur
//   un nouveau message : titre en sujet, l'événement joint
//   (`<titre>.ics`) ; envoyé, Mailpit reçoit la pièce `text/calendar`
//   publiée (`METHOD:PUBLISH`) ;
// - nettoyage, même après un échec : l'événement créé est supprimé, le
//   compte retiré.
//
// Indépendance de l'heure : l'événement est créé la semaine suivante, son
// rappel par défaut ne s'ouvre pas pendant le scénario.
import { mkdtempSync, readFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { $, $$, browser, expect } from "@wdio/globals";
import {
  addTestAccount,
  clickUncovered,
  mailpitMessage,
  mailpitMessages,
  mailpitPart,
  openMenu,
  resetToMail,
  saveFile,
} from "./helpers.mjs";

const TITLE = "Atelier d'export";
const out = mkdtempSync(path.join(os.tmpdir(), "norelly-agenda-"));

/** Bouton visible dont le libellé (texte ou `aria-label`) est `name`. */
const button = (name) =>
  $(
    `//button[@aria-label="${name}" or normalize-space()="${name}"][not(ancestor::*[@aria-hidden="true"])]`,
  );

/** Dialogue ouvert titré `name`. */
const dialog = (name) =>
  $(`//*[@role="dialog"][@data-state="open"][.//*[@role="heading"][normalize-space()="${name}"]]`);

const dayColumns = () => $$('ul[aria-label^="Événements du "]');
/** Créneau libre du `index`-ième jour affiché. */
const slot = (index) =>
  $(
    `(//ul[starts-with(@aria-label, "Événements du ")])[${index + 1}]//button[starts-with(@aria-label, "Créer un événement le ")]`,
  );
const openEvent = (name) => $(`button[aria-label^="Ouvrir l'événement : ${name}, "]`);

async function waitFor(check, message, timeout = 20000) {
  await browser.waitUntil(check, { timeout, interval: 300, timeoutMsg: message });
}

/** Supprime l'événement du scénario s'il existe (semaine suivante), par
 * sa fiche ; dialogues ouverts refermés d'abord. */
async function deleteCreatedEvent() {
  const openDialogs = () => $$('[role="dialog"][data-state="open"]');
  for (let i = 0; i < 5 && (await openDialogs()).length > 0; i++) {
    await browser.keys("Escape");
    await browser.pause(300);
  }
  if (!(await button("Semaine").isExisting())) await $("nav").$("button=Agenda").click();
  await button("Semaine").click();
  await button("Aujourd'hui").click();
  await button("Semaine suivante").click();
  const event = openEvent(TITLE);
  const present = await event
    .waitForExist({ timeout: 5000 })
    .then(() => true)
    .catch(() => false);
  if (!present) return;
  await clickUncovered(event);
  const details = dialog(TITLE);
  await details.waitForDisplayed();
  await details.$("button*=Supprimer").click();
  await details.$("button=Oui, supprimer").click();
  await details.waitForDisplayed({ reverse: true, timeout: 10000 });
  await event.waitForExist({ reverse: true, timeout: 10000 });
}

describe("partage de l'agenda", () => {
  before(async () => {
    await addTestAccount();
    await $("nav").$("button=Agenda").click();
    await button("Semaine").click();
    await waitFor(async () => (await dayColumns()).length === 7, "semaine affichée");
    await button("Semaine suivante").click();
    // Création rapide, le mardi de la semaine suivante, dans l'agenda
    // proposé (« Sur cet ordinateur »).
    await slot(1).click();
    const quick = dialog("Nouvel événement");
    await quick.waitForDisplayed();
    await quick.$('input[placeholder="Ajouter un titre"]').setValue(TITLE);
    await browser.keys("Enter");
    await quick.waitForDisplayed({ reverse: true, timeout: 10000 });
    await openEvent(TITLE).waitForDisplayed({ timeout: 10000 });
  });

  // Nettoyage, même après un échec : l'événement créé (l'agenda « Sur cet
  // ordinateur » est gardé d'un fichier de scénarios à l'autre), puis le
  // compte.
  after(async () => {
    await deleteCreatedEvent();
    await resetToMail();
  });

  it("« Exporter… » enregistre l'agenda dans un fichier .ics", async () => {
    const file = path.join(out, "mon-agenda.ics");
    await openMenu(button("Actions de l'agenda « Sur cet ordinateur »"));
    await browser.pause(500);
    await $('[role="menuitem"]*=Exporter').click();
    await saveFile("Exporter l'agenda « Sur cet ordinateur »", file);
    await expect(
      $("nav").$(
        '//*[@role="status"][contains(normalize-space(), "exporté dans « mon-agenda.ics »")]',
      ),
    ).toBeDisplayed({ wait: 20000 });

    const text = readFileSync(file).toString("utf8");
    expect(text.startsWith("BEGIN:VCALENDAR\r\n")).toBe(true);
    const unfolded = text.replace(/\r\n[ \t]/g, "");
    expect(unfolded).toContain("X-WR-CALNAME:Sur cet ordinateur\r\n");
    expect(unfolded).toContain(`SUMMARY:${TITLE}\r\n`);
    // Chaque fuseau cité est décrit. Le fuseau du système dépend de la
    // machine : en UTC (conteneur des scénarios), les heures sont écrites
    // en UTC (`…Z`) et aucun fuseau n'est cité.
    const zones = new Set([...unfolded.matchAll(/;TZID=([^:;\r\n]+)/g)].map((z) => z[1]));
    for (const zone of zones) expect(unfolded).toContain(`BEGIN:VTIMEZONE\r\nTZID:${zone}\r\n`);
    expect(unfolded).toMatch(/\r\nDTSTART(;TZID=[^:]+)?:\d{8}T\d{6}Z?\r\n/);
    expect(unfolded).toMatch(/\r\nDTSTAMP:\d{8}T\d{6}Z\r\n/);
    expect(unfolded).not.toContain("METHOD:");
    // CRLF partout, aucune ligne de plus de 75 octets.
    expect(text.replace(/\r\n/g, "")).not.toMatch(/[\r\n]/);
    for (const line of text.split("\r\n")) {
      expect(Buffer.byteLength(line, "utf8")).toBeLessThanOrEqual(75);
    }
  });

  it("« Envoyer par mail » joint l'événement à un nouveau message", async () => {
    const event = openEvent(TITLE);
    await clickUncovered(event);
    const details = dialog(TITLE);
    await details.waitForDisplayed();
    const send = details.$("button=Envoyer par mail");
    await expect(send).toHaveAttribute("title", "Joindre cet événement à un nouveau message");
    await send.click();
    await details.waitForDisplayed({ reverse: true, timeout: 10000 });

    const editor = $('[role="dialog"][data-state="open"]');
    await editor.waitForDisplayed({ timeout: 20000 });
    await expect(editor.$("#compose-subject")).toHaveValue(TITLE);
    await expect(editor).toHaveText(expect.stringContaining(`${TITLE}.ics`));
    await editor.$('[aria-label="À"]').setValue("bob@norelly.test");
    await browser.keys("Enter");
    await editor.$("button*=Envoyer").click();
    await editor.waitForDisplayed({ reverse: true, timeout: 20000 });

    await waitFor(
      async () => (await mailpitMessages()).some((m) => m.Subject === TITLE),
      "message absent de Mailpit",
    );
    const sent = (await mailpitMessages()).find((m) => m.Subject === TITLE);
    const message = await mailpitMessage(sent.ID);
    const part = (message.Attachments ?? []).find((a) => a.FileName === `${TITLE}.ics`);
    expect(part?.ContentType).toMatch(/^text\/calendar/);
    const ics = (await mailpitPart(sent.ID, part.PartID)).replace(/\r?\n[ \t]/g, "");
    expect(ics).toContain("METHOD:PUBLISH");
    expect(ics).toContain(`SUMMARY:${TITLE}`);
  });
});
