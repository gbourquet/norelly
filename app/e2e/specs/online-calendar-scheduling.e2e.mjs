// Invitations envoyées par le serveur de l'agenda en ligne, de bout en
// bout, à la souris (locale fr imposée), contre le faux serveur CalDAV du
// réseau de test (e2e/caldav.mjs) qui annonce, pour ce scénario
// seulement, `calendar-auto-schedule` et l'adresse du compte de test :
// - l'agenda en ligne du compte est relié d'abord (« Agenda en ligne… ») ;
// - une réunion rangée dans l'agenda du compte : la fenêtre dit que
//   l'agenda en ligne enverra l'invitation à chaque nouveau participant ;
// - la même réunion rangée « Sur cet ordinateur » : la fenêtre revient à
//   l'invitation par mail ;
// - rien n'est enregistré (fenêtre fermée sans enregistrer).
import { $, browser, expect } from "@wdio/globals";
import { accountMenu, address, addTestAccount, deleteTaskLists, resetToMail } from "./helpers.mjs";

const control = process.env.NORELLY_E2E_CARDDAV ?? "";
const ONLINE = `Agenda en ligne — ${address}`;
const GUEST = "invite.serveur@norelly.test";
const BY_SERVER =
  "Votre agenda en ligne enverra l'invitation à chaque nouveau participant à l'enregistrement.";
const BY_MAIL = "Chaque nouveau participant recevra une invitation par mail à l'enregistrement.";

const button = (name) =>
  $(
    `//button[@aria-label="${name}" or normalize-space()="${name}"][not(ancestor::*[@aria-hidden="true"])]`,
  );
const field = (label) => $(`//label[span[normalize-space()="${label}"]]//input`);
const dialog = (title) => $(`//*[@role="dialog"][.//*[normalize-space()="${title}"]]`);

/** Le faux serveur annonce (ou non) l'envoi des invitations. */
async function serverScheduling(on) {
  await fetch(`${control}/agenda-en-ligne/envoi-serveur/${on ? "oui" : "non"}`, {
    method: "POST",
  });
}

/** Range la réunion ouverte dans l'agenda `name` de la liste « Agenda ». */
async function moveTo(form, name) {
  await form.$('//label[span[normalize-space()="Agenda"]]//select').selectByVisibleText(name);
  await form.$(".modal-title").click();
}

describe("invitations envoyées par le serveur de l'agenda en ligne", () => {
  before(async () => {
    await serverScheduling(true);
    await addTestAccount();
    await accountMenu(address, "Agenda en ligne…");
    const window = dialog(ONLINE);
    await window.waitForDisplayed({ timeout: 10000 });
    await field("Adresse du serveur").setValue("carddav.norelly.test");
    await window.$("button=Rechercher les agendas").click();
    // Serveur inconnu du fournisseur : hôte confirmé avant l'envoi du mot
    // de passe.
    await window.$("button=Envoyer le mot de passe à ce serveur").waitForDisplayed({
      timeout: 20000,
    });
    await window.$("button=Envoyer le mot de passe à ce serveur").click();
    await window
      .$('//fieldset[legend[normalize-space()="Agendas à synchroniser"]]')
      .waitForDisplayed({ timeout: 20000 });
    await window.$("button=Relier").click();
    // La synchronisation relit ce que le serveur annonce.
    await window.$("p*=Dernière synchronisation").waitForDisplayed({ timeout: 30000 });
    await window.$("button=Fermer").click();
    await window.waitForDisplayed({ reverse: true, timeout: 10000 });
    await $("nav").$("button=Agenda").click();
    await $('nav input[aria-label="Afficher « Jours fériés »"]').waitForDisplayed({
      timeout: 15000,
    });
  });

  // Nettoyage, même après un échec : serveur rendu aux autres scénarios
  // (sans envoi par le serveur), agenda en ligne délié, puis le compte.
  after(async () => {
    await serverScheduling(false);
    await browser.keys("Escape");
    await accountMenu(address, "Agenda en ligne…").catch(() => null);
    const unlink = dialog(ONLINE).$("button=Délier");
    if (await unlink.isDisplayed().catch(() => false)) await unlink.click();
    await browser.keys("Escape");
    // Listes de tâches reliées, gardées ici après « Délier » : retirées
    // pour que l'agenda en ligne les relie sous leur nom.
    await deleteTaskLists(["Tâches", "Lectures"]);
    await resetToMail();
  });

  it("dit qui enverra les invitations selon l'agenda de la réunion", async () => {
    await button("Nouvel événement").click();
    const form = $(
      `//*[@role="dialog"][@data-state="open"][.//*[@role="heading"][normalize-space()="Nouvel événement"]]`,
    );
    await form.waitForDisplayed();
    await field("Titre").setValue("Réunion par le serveur e2e");
    await moveTo(form, `Agenda (${address})`);
    await form.$('input[aria-label="Participants"]').setValue(GUEST);
    await browser.keys("Enter");
    await expect(form).toHaveText(expect.stringContaining(GUEST));

    await form.$(`p=${BY_SERVER}`).waitForDisplayed({ timeout: 15000 });

    await moveTo(form, "Sur cet ordinateur");
    await form.$(`p=${BY_MAIL}`).waitForDisplayed({ timeout: 15000 });
    await expect(form.$(`p=${BY_SERVER}`)).not.toBeExisting();

    // Fermée sans enregistrer : aucune invitation ne part.
    await browser.keys("Escape");
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
  });
});
