// Partage d'un agenda en ligne, de bout en bout, à la souris (locale fr
// imposée), contre le faux serveur CalDAV du réseau de test
// (e2e/caldav.mjs, servi par e2e/carddav.mjs en HTTPS) :
// - l'agenda en ligne du compte est relié d'abord (« Agenda en ligne… ») ;
// - le menu « ⋯ » de l'agenda du compte propose « Partager… » ; celui de
//   l'agenda en lecture seule dit pourquoi il ne se partage pas, sans
//   action ;
// - « Partager… » : inviter une adresse avec « Peut modifier », la
//   personne apparaît dans la liste et sur le serveur ; « Retirer » la
//   fait disparaître des deux ;
// - l'invitation reçue de Bob apparaît sous la liste des agendas, avec
//   son adresse ;
//   « Accepter » ajoute « Famille » aux agendas du compte, et son
//   événement arrive à la synchronisation suivante.
import { $, browser, expect } from "@wdio/globals";
import {
  accountMenu,
  address,
  addTestAccount,
  deleteTaskLists,
  openMenu,
  resetToMail,
} from "./helpers.mjs";

const control = process.env.NORELLY_E2E_CARDDAV ?? "";
const ONLINE = `Agenda en ligne — ${address}`;
const SHARE = "Partager « Agenda »";
const INVITATION = "Bob (bob@norelly.test) vous invite à « Famille »";

const button = (name) =>
  $(
    `//button[@aria-label="${name}" or normalize-space()="${name}"][not(ancestor::*[@aria-hidden="true"])]`,
  );
const field = (label) => $(`//label[span[normalize-space()="${label}"]]//input`);
const dialog = (title) => $(`//*[@role="dialog"][.//*[normalize-space()="${title}"]]`);
const menuOf = (name) =>
  $(
    `//h3[normalize-space()="${address}"]/following-sibling::ul[1]//button[@aria-label="Actions de l'agenda « ${name} »"]`,
  );
/** Pavé d'un événement de la vue jour ou semaine (`li.event`, pas le
 * bouton `event-button` qu'il contient). */
const event = (title) =>
  $(
    `//li[contains(concat(" ", normalize-space(@class), " "), " event ")][.//*[normalize-space()="${title}"]]`,
  );

/** Personnes invitées aux agendas du faux serveur (port de contrôle). */
async function remoteSharees() {
  const response = await fetch(`${control}/agenda-en-ligne/partages`);
  return Object.values(await response.json()).flat();
}

async function waitFor(check, what) {
  await browser.waitUntil(check, { timeout: 20000, timeoutMsg: `attendu : ${what}` });
}

describe("partage d'un agenda en ligne", () => {
  before(async () => {
    // État de départ du faux serveur : l'invitation à « Famille » attend,
    // personne n'est invité à « Maison ».
    const reset = await fetch(`${control}/agenda-en-ligne/reinitialiser`, { method: "POST" });
    if (!reset.ok) throw new Error(`remise à zéro du faux serveur : ${reset.status}`);
    await addTestAccount();
    await accountMenu(address, "Agenda en ligne…");
    const window = dialog(ONLINE);
    await window.waitForDisplayed({ timeout: 10000 });
    await field("Adresse du serveur").setValue("carddav.norelly.test");
    await window.$("button=Rechercher les agendas").click();
    // Serveur inconnu du fournisseur : confirmé avant de recevoir le mot de
    // passe du courrier.
    const send = window.$("button=Envoyer le mot de passe à ce serveur");
    await send.waitForDisplayed({ timeout: 20000 });
    await send.click();
    await window
      .$('//fieldset[legend[normalize-space()="Agendas à synchroniser"]]')
      .waitForDisplayed({ timeout: 20000 });
    await window.$("button=Relier").click();
    await window.$("p*=Dernière synchronisation").waitForDisplayed({ timeout: 30000 });
    await window.$("button=Fermer").click();
    await window.waitForDisplayed({ reverse: true, timeout: 10000 });
    await $("nav").$("button=Agenda").click();
    await $('nav input[aria-label="Afficher « Jours fériés »"]').waitForDisplayed({
      timeout: 15000,
    });
  });

  // Nettoyage, même après un échec : agenda en ligne délié (rien n'est
  // supprimé sur le serveur), vue semaine, puis le compte.
  after(async () => {
    await browser.keys("Escape");
    await accountMenu(address, "Agenda en ligne…").catch(() => null);
    const unlink = dialog(ONLINE).$("button=Délier");
    if (await unlink.isDisplayed().catch(() => false)) await unlink.click();
    await browser.keys("Escape");
    const week = button("Semaine");
    if (await week.isDisplayed().catch(() => false)) await week.click();
    // Listes de tâches reliées, gardées ici après « Délier » : retirées
    // pour qu'un scénario suivant les relie sous leur nom.
    await deleteTaskLists(["Tâches", "Lectures"]);
    await resetToMail();
  });

  it("explique pourquoi un agenda en lecture seule ne se partage pas", async () => {
    await openMenu(menuOf("Jours fériés"));
    const menu = $('[role="menu"]');
    await menu.waitForDisplayed({ timeout: 10000 });
    await expect(menu.$("p*=seul son propriétaire peut le partager")).toBeDisplayed();
    await expect(menu.$('//*[@role="menuitem"][normalize-space()="Partager…"]')).not.toBeExisting();
    await browser.keys("Escape");
  });

  it("invite une personne, la liste, puis lui retire l'accès", async () => {
    await openMenu(menuOf("Agenda"));
    const share = $('//*[@role="menuitem"][normalize-space()="Partager…"]');
    await share.waitForDisplayed({ timeout: 20000 });
    await share.click();
    const window = dialog(SHARE);
    await window.waitForDisplayed({ timeout: 10000 });
    await window.$("p=Personne d'autre n'a accès à cet agenda.").waitForDisplayed({
      timeout: 20000,
    });

    await field("Adresse mail de la personne").setValue("carole@norelly.test");
    await window.$("select").selectByAttribute("value", "read_write");
    await window.$("button=Inviter").click();
    await window.$("span=carole@norelly.test").waitForDisplayed({ timeout: 20000 });
    await expect(window.$("span*=Peut modifier")).toBeDisplayed();
    await waitFor(
      async () => (await remoteSharees()).some((s) => s.href === "mailto:carole@norelly.test"),
      "la personne invitée sur le serveur",
    );

    await window.$('button[aria-label="Retirer l\'accès de carole@norelly.test"]').click();
    await window.$("p=Personne d'autre n'a accès à cet agenda.").waitForDisplayed({
      timeout: 20000,
    });
    await waitFor(
      async () => (await remoteSharees()).length === 0,
      "plus personne d'invité sur le serveur",
    );
    await window.$("button=Fermer").click();
    await window.waitForDisplayed({ reverse: true, timeout: 10000 });
  });

  it("accepte l'agenda que Bob partage : il s'ajoute aux agendas du compte", async () => {
    await $(`span=${INVITATION}`).waitForDisplayed({ timeout: 20000 });
    await button("Accepter l'invitation à « Famille »").click();
    await $("p*=« Famille » a été ajouté à vos agendas").waitForDisplayed({ timeout: 20000 });
    await expect($(`span=${INVITATION}`)).not.toBeExisting();
    await $('nav input[aria-label="Afficher « Famille »"]').waitForDisplayed({ timeout: 15000 });

    await button("Jour").click();
    await button("Jour suivant").click();
    await event("Repas de famille e2e").waitForDisplayed({ timeout: 30000 });
  });
});
