// Import d'un agenda de bout en bout, à la souris :
// - « Importer un agenda… », dans « Plus… » sous la liste des agendas,
//   ouvre le sélecteur
//   du système ; un export de Google Agenda donne un aperçu chiffré pour
//   l'agenda proposé, puis pour un nouvel agenda nommé d'après le fichier ;
// - l'import crée l'agenda « google » et ses événements ;
// - le même fichier réimporté dans cet agenda : tout y est déjà, rien à
//   importer ;
// - nettoyage : l'agenda importé est supprimé (et, même après un échec,
//   à la fin du scénario) ;
// - un ancien export vCalendar d'Outlook (.vcs) s'importe de la même
//   façon dans un nouvel agenda, puis se réimporte sans doublon.
import path from "node:path";
import { fileURLToPath } from "node:url";
import { $, expect } from "@wdio/globals";
import {
  calendarListAction,
  chooseOption,
  importDestination,
  openMenu,
  pickFile,
  removeCalendarIfPresent,
  resetToMail,
} from "./helpers.mjs";

const data = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../../../crates/adapters/calendar/tests/fixtures/import",
);

const dialog = (title) => $(`//*[@role="dialog"][.//*[normalize-space()="${title}"]]`);

const pickTitle = "Choisir l'agenda à importer";

/** « Importer un agenda… » dans « Plus… » sous la liste, fichier
 * choisi ; renvoie la fenêtre d'aperçu. */
async function importFile(name) {
  await calendarListAction("Importer un agenda…");
  await pickFile(pickTitle, path.join(data, name));
  const preview = dialog("Importer un agenda");
  await preview.waitForDisplayed({ timeout: 20000 });
  return preview;
}

describe("import d'un agenda", () => {
  before(async () => {
    await $("nav").$("button=Agenda").click();
    await $("#calendar-list-title").waitForDisplayed({ timeout: 10000 });
  });

  // Nettoyage, même après un échec : les agendas importés (gardés d'un
  // fichier de scénarios à l'autre), puis retour au courrier.
  after(async () => {
    await removeCalendarIfPresent("google");
    await removeCalendarIfPresent("outlook");
    await resetToMail();
  });

  it("importe un export de Google Agenda dans un nouvel agenda", async () => {
    const preview = await importFile("google.ics");
    await expect(preview.$("p*=google.ics : 3 événement(s)")).toBeDisplayed();
    await expect(preview.$("span=3 événement(s) ajouté(s)")).toBeDisplayed();
    await chooseOption(preview, importDestination(preview), "new");
    const name = preview.$('input[type="text"]');
    await expect(name).toHaveValue("google");
    await preview.$("button=Importer").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 20000 });
    await expect($("span*=3 événement(s) ajouté(s), 0 mis à jour.")).toBeDisplayed();
    await expect(
      $('section[aria-labelledby="calendar-list-title"]').$("span=google"),
    ).toBeDisplayed();
  });

  it("réimporté dans le même agenda : rien à importer", async () => {
    const preview = await importFile("google.ics");
    const select = importDestination(preview);
    const option = select.$("option=google");
    await chooseOption(preview, select, await option.getAttribute("value"));
    await expect(
      preview.$("span=3 événement(s) déjà dans l'agenda, laissé(s) de côté"),
    ).toBeDisplayed();
    await expect(preview.$("p=Tout est déjà dans cet agenda : rien à importer.")).toBeDisplayed();
    await expect(preview.$("button=Importer")).toBeDisabled();
    await preview.$("button=Annuler").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 10000 });
  });

  it("supprime l'agenda importé", async () => {
    await deleteCalendar("google");
  });

  it("importe un ancien fichier vCalendar (.vcs) d'Outlook comme un .ics", async () => {
    const preview = await importFile("outlook.vcs");
    await expect(preview.$("p*=outlook.vcs : 2 événement(s)")).toBeDisplayed();
    await chooseOption(preview, importDestination(preview), "new");
    await expect(preview.$('input[type="text"]')).toHaveValue("outlook");
    await expect(preview.$("span=2 événement(s) ajouté(s)")).toBeDisplayed();
    await preview.$("button=Importer").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 20000 });
    await expect($("span*=2 événement(s) ajouté(s), 0 mis à jour.")).toBeDisplayed();

    // Réimporté dans cet agenda : rien en double.
    const again = await importFile("outlook.vcs");
    const select = importDestination(again);
    const option = select.$("option=outlook");
    await chooseOption(again, select, await option.getAttribute("value"));
    await expect(again.$("p=Tout est déjà dans cet agenda : rien à importer.")).toBeDisplayed();
    await again.$("button=Annuler").click();
    await again.waitForDisplayed({ reverse: true, timeout: 10000 });

    await deleteCalendar("outlook");
  });
});

/** Supprime l'agenda `name` par son menu « ⋯ ». */
async function deleteCalendar(name) {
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
}
