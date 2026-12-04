// Abonnement à un agenda publié par lien, de bout en bout, à la souris
// (locale fr imposée), contre l'agenda public du faux serveur du réseau de
// test (e2e/carddav.mjs, HTTPS) :
// - « S'abonner à un agenda… » sous la liste des agendas ouvre le
//   dialogue ; un lien webcal:// collé suffit, le nom est choisi ;
// - l'agenda abonné apparaît « Sur cet ordinateur », signalé en lecture
//   seule, sans son lien ; son événement s'affiche ; sa fiche explique
//   qu'il ne se modifie pas ici et ne propose pas de le modifier ;
// - « Nouvel événement » ne propose pas l'agenda abonné ;
// - son menu « ⋯ » : « Rafraîchir » fait arriver l'événement ajouté entre
//   temps au flux, « Se désabonner… » le retire après confirmation.
import { $, browser, expect } from "@wdio/globals";
import {
  addTestAccount,
  clickUncovered,
  openMenu,
  removeCalendarIfPresent,
  resetToMail,
} from "./helpers.mjs";

const control = process.env.NORELLY_E2E_CARDDAV ?? "";
const LINK = "webcal://carddav.norelly.test/agendas/feries.ics?jeton=e2e";
const NAME = "Fériés e2e";

const button = (name) =>
  $(
    `//button[@aria-label="${name}" or normalize-space()="${name}"][not(ancestor::*[@aria-hidden="true"])]`,
  );
const field = (label) => $(`//label[span[normalize-space()="${label}"]]//input`);
const dialog = (title) => $(`//*[@role="dialog"][.//*[normalize-space()="${title}"]]`);
const event = (title) => $(`//*[contains(@class, "event")][.//*[normalize-space()="${title}"]]`);

async function waitFor(check, what) {
  await browser.waitUntil(check, { timeout: 15000, timeoutMsg: `attendu : ${what}` });
}

/** Passe à la semaine qui contient demain et après-demain. */
async function showComingDays() {
  await button("Jour").click();
  await button("Jour suivant").click();
}

describe("abonnement à un agenda par lien", () => {
  before(async () => {
    await addTestAccount();
    await $("nav").$("button=Agenda").click();
    await $('nav input[aria-label="Afficher « Sur cet ordinateur »"]').waitForDisplayed({
      timeout: 15000,
    });
  });

  // Nettoyage, même après un échec : l'agenda abonné (gardé d'un fichier
  // de scénarios à l'autre), la vue semaine (la vue choisie est retenue
  // d'un lancement à l'autre), puis le compte, depuis le courrier.
  after(async () => {
    await removeCalendarIfPresent(NAME);
    await button("Semaine").click();
    await resetToMail();
  });

  it("s'abonne à un lien webcal : agenda en lecture seule, sans son lien", async () => {
    await clickUncovered(button("S'abonner à un agenda…"));
    const window = dialog("S'abonner à un agenda");
    await window.waitForDisplayed();
    await expect(window.$("button=S'abonner")).toBeDisabled();
    await field("Lien de l'agenda").setValue(LINK);
    await field("Nom (facultatif)").setValue(NAME);
    await window.$("button=S'abonner").click();
    await window.waitForDisplayed({ reverse: true, timeout: 20000 });

    const toggle = $(`nav input[aria-label="Afficher « ${NAME} »"]`);
    await toggle.waitForDisplayed();
    await expect(
      $(
        '//*[@role="img"][@aria-label="Agenda abonné (carddav.norelly.test) : en lecture seule, mis à jour automatiquement"]',
      ),
    ).toBeDisplayed();
    // Le jeton du lien n'est montré nulle part.
    await expect($("nav")).not.toHaveText(expect.stringContaining("jeton"));

    await showComingDays();
    await event("Jour férié e2e").waitForDisplayed({ timeout: 15000 });
  });

  it("un événement abonné se lit sans se modifier", async () => {
    await event("Jour férié e2e").click();
    const details = $('//*[@role="dialog"][.//*[normalize-space()="Jour férié e2e"]]');
    await details.waitForDisplayed();
    await expect(details).toHaveText(
      expect.stringContaining("Cet événement vient d'un agenda abonné"),
    );
    await expect(details.$("button=Modifier")).not.toBeExisting();
    await browser.keys("Escape");
    await details.waitForDisplayed({ reverse: true });

    // « Nouvel événement » ne propose pas l'agenda abonné.
    await button("Nouvel événement").click();
    const editor = dialog("Nouvel événement");
    await editor.waitForDisplayed();
    const choices = await editor.$("//label[span='Agenda']//select").$$("option");
    const names = [];
    for (const option of choices) names.push(await option.getText());
    expect(names).not.toContain(NAME);
    await browser.keys("Escape");
    await editor.waitForDisplayed({ reverse: true });
  });

  it("« Rafraîchir » fait arriver la nouvelle version du flux", async () => {
    await fetch(`${control}/agendas/suivant`, { method: "POST" });
    await openMenu(button(`Actions de l'agenda « ${NAME} »`));
    await $('[role="menuitem"]*=Rafraîchir').click();
    await button("Jour suivant").click();
    await event("Match e2e").waitForDisplayed({ timeout: 15000 });
  });

  it("« Se désabonner… » retire l'agenda et ses événements", async () => {
    await openMenu(button(`Actions de l'agenda « ${NAME} »`));
    await expect($('[role="menuitem"]*=Supprimer')).not.toBeExisting();
    await $('[role="menuitem"]*=Se désabonner').click();
    const confirm = dialog(`Se désabonner de « ${NAME} » ?`);
    await confirm.waitForDisplayed();
    await confirm.$("button=Se désabonner").click();
    await confirm.waitForDisplayed({ reverse: true });
    await waitFor(
      async () => !(await $(`nav input[aria-label="Afficher « ${NAME} »"]`).isExisting()),
      "agenda retiré",
    );
    await expect(event("Match e2e")).not.toBeExisting();
  });
});
