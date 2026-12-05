// Import et export des tâches de bout en bout, à la souris (locale fr) :
// - une liste « Import e2e » est créée dans la vue Tâches ;
// - « Importer un agenda… », dans « Plus… » sous la liste des agendas,
//   accepte un fichier de tâches seules (export de Thunderbird) : la
//   fenêtre dit « 2 tâche(s) », ne demande aucun agenda, propose « Mes
//   tâches » puis la liste choisie, et chiffre l'import ;
// - l'import met les tâches dans la liste choisie ; le même fichier
//   réimporté n'y ajoute rien ;
// - le menu « ⋯ » de la liste propose « Exporter… », qui enregistre la
//   liste entière (tâche faite comprise) dans un fichier .ics ;
// - nettoyage, même après un échec : la liste (et ses tâches) supprimée.
import { mkdtempSync, readFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { $, $$, browser, expect } from "@wdio/globals";
import {
  calendarListAction,
  chooseOption,
  openMenu,
  pickFile,
  resetToMail,
  saveFile,
} from "./helpers.mjs";

const data = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../../../crates/adapters/calendar/tests/fixtures/import",
);
const out = mkdtempSync(path.join(os.tmpdir(), "norelly-taches-"));

const LISTE = "Import e2e";

const dialog = (title) =>
  $(`//*[@role="dialog"][@data-state="open"][.//*[normalize-space()="${title}"]]`);

/** Entrée de menu dont le libellé est exactement `label`. */
const menuItem = (label) =>
  $(`//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="${label}"]]`);

/** Liste `name` du panneau de gauche. */
const listButton = (name) =>
  $(
    `//nav//button[.//span[contains(concat(" ", @class, " "), " name ")][normalize-space()="${name}"]]`,
  );

const listMenu = (name) => $(`button[aria-label="Actions de la liste ${name}"]`);

/** Sélecteur des listes de la fenêtre d'import. */
const taskListSelect = (preview) =>
  preview.$('//label[.//span[normalize-space()="Mettre les tâches dans"]]//select');

async function showTasks() {
  await $("nav").$("button=Tâches").click();
  await $("#task-lists-title").waitForDisplayed({ timeout: 10000 });
}

async function importTasks() {
  await $("nav").$("button=Agenda").click();
  await $("#calendar-list-title").waitForDisplayed({ timeout: 10000 });
  await calendarListAction("Importer un agenda…");
  await pickFile("Choisir l'agenda à importer", path.join(data, "taches.ics"));
  const preview = dialog("Importer un agenda");
  await preview.waitForDisplayed({ timeout: 20000 });
  return preview;
}

/** Choisit la liste `LISTE` dans la fenêtre d'import. */
async function chooseList(preview) {
  const select = taskListSelect(preview);
  const option = select.$(`option=${LISTE}`);
  await chooseOption(preview, select, await option.getAttribute("value"));
}

async function deleteListIfPresent() {
  await showTasks();
  if (!(await listButton(LISTE).isExisting())) return;
  await openMenu(listMenu(LISTE));
  await menuItem("Supprimer la liste…").click();
  const confirm = dialog(`Supprimer la liste « ${LISTE} » ?`);
  await confirm.waitForDisplayed();
  await confirm.$("button=Supprimer la liste").click();
  await confirm.waitForDisplayed({ reverse: true, timeout: 10000 });
}

describe("import et export des tâches", () => {
  before(async () => {
    await showTasks();
    await $("nav").$("button*=Nouvelle liste").click();
    // Le bouton « Nouvelle liste » ouvre la fenêtre « Nouvelle liste de
    // tâches ».
    const form = dialog("Nouvelle liste de tâches");
    await form.waitForDisplayed();
    await form.$('input[type="text"]').setValue(LISTE);
    await form.$("button=Créer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    await listButton(LISTE).waitForDisplayed({ timeout: 10000 });
  });

  // Un scénario interrompu peut laisser une fenêtre ouverte : elle est
  // refermée pour que la liste soit supprimée.
  after(async () => {
    for (let i = 0; i < 5 && (await $$('[role="dialog"][data-state="open"]')).length > 0; i++) {
      await browser.keys("Escape");
      await browser.pause(300);
    }
    await deleteListIfPresent();
    await resetToMail();
  });

  it("importe un fichier de tâches seules dans la liste choisie", async () => {
    const preview = await importTasks();
    await expect(preview.$("p*=2 tâche(s)")).toBeDisplayed();
    // Aucun agenda à choisir : le fichier n'a pas d'événement.
    await expect(preview.$("span=Importer dans")).not.toBeExisting();
    // « Mes tâches » proposée d'abord.
    const select = taskListSelect(preview);
    await expect(select.$("option:checked")).toHaveText("Mes tâches");
    await chooseList(preview);
    await expect(preview.$("span=2 tâche(s) ajoutée(s)")).toBeDisplayed();
    await preview.$("button=Importer").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 20000 });
    await expect($("span*=2 tâche(s) ajoutée(s), 0 mise(s) à jour.")).toBeDisplayed();
  });

  it("réimporté dans la même liste : rien à importer", async () => {
    const preview = await importTasks();
    await chooseList(preview);
    await expect(
      preview.$("span=2 tâche(s) déjà dans la liste, laissée(s) de côté"),
    ).toBeDisplayed();
    await expect(preview.$("button=Importer")).toBeDisabled();
    await preview.$("button=Annuler").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 10000 });
  });

  it("« Exporter… » du menu de la liste enregistre ses tâches dans un .ics", async () => {
    await showTasks();
    const file = path.join(out, "import-e2e.ics");
    await openMenu(listMenu(LISTE));
    await menuItem("Exporter…").click();
    await saveFile(`Exporter la liste « ${LISTE} »`, file);
    await expect(
      $('//*[@role="status"][contains(normalize-space(), "exportée dans « import-e2e.ics »")]'),
    ).toBeDisplayed({ wait: 20000 });
    await browser.waitUntil(async () => {
      try {
        return readFileSync(file).length > 0;
      } catch {
        return false;
      }
    });
    const unfolded = readFileSync(file)
      .toString("utf8")
      .replace(/\r\n[ \t]/g, "");
    expect(unfolded.startsWith("BEGIN:VCALENDAR\r\n")).toBe(true);
    expect(unfolded).toContain(`X-WR-CALNAME:${LISTE}\r\n`);
    expect(unfolded).toContain("SUMMARY:Appeler le plombier (import e2e)\r\n");
    expect(unfolded).toContain("SUMMARY:Acheter du lait (import e2e)\r\n");
    expect(unfolded).toContain("X-MOZ-GENERATION:2\r\n");
    expect(unfolded).not.toContain("METHOD:");
  });
});
