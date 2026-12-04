// Agenda en ligne d'un compte, de bout en bout, à la souris (locale fr
// imposée), contre le faux serveur CalDAV du réseau de test
// (e2e/caldav.mjs, servi par e2e/carddav.mjs en HTTPS) :
// - « Agenda en ligne… » dans le menu « ⋯ » du compte ouvre le dialogue,
//   identifiant prérempli, « même mot de passe que pour le courrier »
//   coché ;
// - nom du serveur seul saisi : le serveur, inconnu du fournisseur, est
//   montré et confirmé avant de recevoir le mot de passe du courrier
//   (« Ne pas envoyer » l'écarte et continue la recherche, ici sans autre
//   adresse : l'échec est expliqué, la recherche se refait) ;
//   Rust trouve les agendas (adresse bien
//   connue, principal, dossier des agendas) ; les listes de tâches ne
//   sont pas proposées comme agendas mais à part, sous les agendas ;
//   l'agenda principal et ceux en lecture seule sont signalés, tous
//   cochés ;
// - « Relier » : l'événement du serveur arrive dans l'agenda du compte,
//   l'agenda en lecture seule apparaît dans la liste ;
// - les listes de tâches reliées apparaissent dans « Tâches » avec la
//   tâche du serveur ; une tâche ajoutée ici part sur le serveur ; la
//   liste en lecture seule porte un cadenas et se consulte sans ajout ;
// - un événement de l'agenda en lecture seule s'ouvre en consultation ;
//   « Nouvel événement » ne propose pas cet agenda ;
// - un événement créé ici dans l'agenda du compte part sur le serveur
//   avec « Synchroniser maintenant » (« Plus… » sous la liste des
//   agendas) ;
// - « Délier » (menu « ⋯ » du compte, dans le courrier) : les événements
//   restent ici, rien n'est supprimé sur le serveur.
import { $, browser, expect } from "@wdio/globals";
import {
  accountMenu,
  address,
  addTestAccount,
  calendarListAction,
  resetToMail,
} from "./helpers.mjs";

const control = process.env.NORELLY_E2E_CARDDAV ?? "";
const TITLE = `Agenda en ligne — ${address}`;

const button = (name) =>
  $(
    `//button[@aria-label="${name}" or normalize-space()="${name}"][not(ancestor::*[@aria-hidden="true"])]`,
  );
const field = (label) => $(`//label[span[normalize-space()="${label}"]]//input`);
const dialog = () => $(`//*[@role="dialog"][.//*[normalize-space()="${TITLE}"]]`);
// Un événement à heure fixe est un `li.event` qui contient un
// `button.event-button` : seul le `li` est visé (mode strict).
const event = (title) =>
  $(
    `//li[contains(concat(" ", normalize-space(@class), " "), " event ")][.//*[normalize-space()="${title}"]]`,
  );

/** Agendas d'événements proposés par la recherche, tous cochés : « Maison »
 * et « Jours fériés » (les listes de tâches sont proposées à part), le
 * faux serveur étant remis à son état de départ avant ce scénario. */
const PROPOSED = 2;
/** Listes de tâches proposées : « Tâches » et « Lectures » (en lecture
 * seule). */
const PROPOSED_LISTS = 2;

/** Remet le faux serveur CalDAV à son état de départ (port de contrôle). */
async function resetServer() {
  const response = await fetch(`${control}/agenda-en-ligne/reinitialiser`, { method: "POST" });
  if (!response.ok) throw new Error(`remise à zéro du faux serveur : ${response.status}`);
}

/** Objets de l'agenda en ligne du faux serveur (port de contrôle). */
async function remoteObjects() {
  const response = await fetch(`${control}/agenda-en-ligne`);
  return response.json();
}

/** Vue du courrier : le menu « ⋯ » d'un compte n'est que dans celle-ci. */
async function showMail() {
  const toolbar = $('[role="toolbar"][aria-label="Navigation dans l\'agenda"]');
  if (await toolbar.isExisting()) {
    await $("nav").$("button=Courrier").click();
    await toolbar.waitForExist({ reverse: true, timeout: 10000 });
  }
}

async function openOnlineCalendar() {
  await accountMenu(address, "Agenda en ligne…");
  const window = dialog();
  await window.waitForDisplayed({ timeout: 10000 });
  return window;
}

async function waitFor(check, what) {
  await browser.waitUntil(check, { timeout: 20000, timeoutMsg: `attendu : ${what}` });
}

describe("agenda en ligne d'un compte", () => {
  before(async () => {
    // État propre : aucun agenda partagé accepté par un autre scénario.
    await resetServer();
    await addTestAccount();
  });

  // Nettoyage, même après un échec : agenda délié (rien n'est supprimé sur
  // le serveur), vue semaine, puis le compte, depuis le courrier.
  after(async () => {
    await browser.keys("Escape");
    await showMail();
    const window = await openOnlineCalendar().catch(() => null);
    if (window !== null) {
      const unlink = window.$("button=Délier");
      if (await unlink.isDisplayed().catch(() => false)) await unlink.click();
      await browser.keys("Escape");
    }
    const week = button("Semaine");
    if (await week.isDisplayed().catch(() => false)) await week.click();
    await resetToMail();
  });

  it("propose l'identifiant du compte et le mot de passe du courrier", async () => {
    const window = await openOnlineCalendar();
    await expect(field("Identifiant")).toHaveValue(address);
    await expect(
      window.$(
        '//label[span[normalize-space()="Utiliser le même mot de passe que pour le courrier"]]//input',
      ),
    ).toBeSelected();
    await expect(field("Mot de passe de l'agenda")).not.toBeDisplayed();
  });

  it("trouve les agendas d'événements depuis le nom du serveur", async () => {
    const window = dialog();
    await field("Adresse du serveur").setValue("carddav.norelly.test");
    await window.$("button=Rechercher les agendas").click();
    // Serveur inconnu du fournisseur : le mot de passe du courrier ne lui
    // part qu'une fois l'hôte confirmé.
    const asking = window.$("p*=Le serveur carddav.norelly.test demande");
    await asking.waitForDisplayed({ timeout: 20000 });
    // « Ne pas envoyer » : ce serveur est écarté, la recherche continue ;
    // sans autre adresse à essayer, l'échec est expliqué.
    await window.$("button=Ne pas envoyer").click();
    await window.$("p.error").waitForDisplayed({ timeout: 20000 });
    await expect(asking).not.toBeExisting();
    await window.$("button=Rechercher les agendas").click();
    await asking.waitForDisplayed({ timeout: 20000 });
    await window.$("button=Envoyer le mot de passe à ce serveur").click();
    const choices = window.$('//fieldset[legend[normalize-space()="Agendas à synchroniser"]]');
    await choices.waitForDisplayed({ timeout: 20000 });
    await expect(choices.$("span=Maison")).toBeDisplayed();
    await expect(choices.$("span=Jours fériés")).toBeDisplayed();
    await expect(choices.$("span=Tâches")).not.toBeExisting();
    await expect(choices.$("span*=agenda principal")).toBeDisplayed();
    await expect(choices.$("span*=lecture seule")).toBeDisplayed();
    const boxes = await choices.$$('input[type="checkbox"]');
    expect(boxes.length).toBe(PROPOSED);
    for (const box of boxes) await expect(box).toBeSelected();
    const lists = window.$(
      '//fieldset[legend[normalize-space()="Listes de tâches à synchroniser"]]',
    );
    await expect(lists.$("span=Tâches")).toBeDisplayed();
    await expect(lists.$("span=Lectures")).toBeDisplayed();
    const listBoxes = await lists.$$('input[type="checkbox"]');
    expect(listBoxes.length).toBe(PROPOSED_LISTS);
    for (const box of listBoxes) await expect(box).toBeSelected();
  });

  it("relie les agendas : l'événement du serveur arrive", async () => {
    const window = dialog();
    await window.$("button=Relier").click();
    await window.$(`p*=Relié à ${PROPOSED} agenda(s)`).waitForDisplayed({ timeout: 20000 });
    await window.$("p*=1 en lecture seule").waitForDisplayed();
    await window.$(`span*=Et ${PROPOSED_LISTS} liste(s) de tâches`).waitForDisplayed();
    await window.$("p*=Dernière synchronisation").waitForDisplayed({ timeout: 30000 });
    await window.$("button=Fermer").click();
    await window.waitForDisplayed({ reverse: true, timeout: 10000 });

    await $("nav").$("button=Agenda").click();
    await $('nav input[aria-label="Afficher « Jours fériés »"]').waitForDisplayed({
      timeout: 15000,
    });
    await button("Jour").click();
    await button("Jour suivant").click();
    await event("Rendez-vous e2e").waitForDisplayed({ timeout: 15000 });
  });

  it("un événement de l'agenda en lecture seule se lit sans se modifier", async () => {
    await button("Jour suivant").click();
    await event("Férié en ligne e2e").waitForDisplayed({ timeout: 15000 });
    await event("Férié en ligne e2e").click();
    const details = $('//*[@role="dialog"][.//*[normalize-space()="Férié en ligne e2e"]]');
    await details.waitForDisplayed();
    await expect(details).toHaveText(
      expect.stringContaining("Cet événement vient d'un agenda en ligne en lecture seule"),
    );
    await expect(details.$("button=Modifier")).not.toBeExisting();
    await browser.keys("Escape");
    await details.waitForDisplayed({ reverse: true });
    await button("Jour précédent").click();
  });

  it("envoie sur le serveur un événement créé ici", async () => {
    await button("Nouvel événement").click();
    const form = $(`//*[@role="dialog"][.//*[normalize-space()="Nouvel événement"]]`);
    await form.waitForDisplayed();
    await field("Titre").setValue("Créé ici e2e");
    // L'agenda en lecture seule n'est pas proposé ; l'événement va dans
    // l'agenda du compte, relié au serveur.
    const calendar = form.$('//label[span[normalize-space()="Agenda"]]//select');
    const names = [];
    for (const option of await calendar.$$("option")) names.push(await option.getText());
    expect(names).toContain(`Agenda (${address})`);
    expect(names).not.toContain(`Jours fériés (${address})`);
    await calendar.selectByVisibleText(`Agenda (${address})`);
    await form.$(".modal-title").click();
    await form.$("button=Enregistrer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });

    await calendarListAction("Synchroniser maintenant");
    await waitFor(
      async () => Object.values(await remoteObjects()).some((o) => o.includes("Créé ici e2e")),
      "l'événement créé ici sur le serveur",
    );
  });

  it("les listes de tâches reliées se synchronisent", async () => {
    await $("nav").$("button=Tâches").click();
    const list = (name) =>
      $(
        `//nav//button[.//span[contains(concat(" ", @class, " "), " name ")][normalize-space()="${name}"]]`,
      );
    await list("Tâches").waitForDisplayed({ timeout: 15000 });
    await list("Tâches").click();
    const view = $('section[aria-label^="Tâches de la liste "]');
    await view.$("span=Pain en ligne e2e").waitForDisplayed({ timeout: 15000 });
    // Tâche ajoutée ici : envoyée au serveur peu après.
    const add = view.$('input[placeholder="Ajouter une tâche, puis Entrée"]');
    await add.setValue("Lait ici e2e");
    await browser.keys("Enter");
    await view.$("span=Lait ici e2e").waitForDisplayed({ timeout: 10000 });
    await waitFor(
      async () => Object.values(await remoteObjects()).some((o) => o.includes("Lait ici e2e")),
      "la tâche ajoutée ici sur le serveur",
    );
    // Liste en lecture seule : cadenas, consultation seulement.
    await expect(list("Lectures").$('[aria-label="En lecture seule"]')).toBeDisplayed();
    await list("Lectures").click();
    await view.$("span=Roman en ligne e2e").waitForDisplayed({ timeout: 15000 });
    await expect(view.$("p*=Liste en lecture seule sur le serveur")).toBeDisplayed();
    await expect(view.$('input[placeholder="Ajouter une tâche, puis Entrée"]')).not.toBeExisting();
    await expect(
      view.$('input[aria-label="Marquer « Roman en ligne e2e » comme faite"]'),
    ).toBeDisabled();
  });

  it("délie l'agenda en ligne sans rien supprimer", async () => {
    await showMail();
    const window = await openOnlineCalendar();
    await window.$("button=Délier").click();
    await window.$("button=Rechercher les agendas").waitForDisplayed({ timeout: 10000 });
    await browser.keys("Escape");
    await window.waitForDisplayed({ reverse: true, timeout: 10000 });
    // Les événements restent dans l'agenda du compte : celui du serveur,
    // demain, est toujours là.
    await $("nav").$("button=Agenda").click();
    await button("Jour").click();
    await button("Aujourd'hui").click();
    await button("Jour suivant").click();
    await event("Rendez-vous e2e").waitForDisplayed({ timeout: 15000 });
    const remote = Object.values(await remoteObjects());
    expect(remote.some((o) => o.includes("Rendez-vous e2e"))).toBe(true);
    expect(remote.some((o) => o.includes("Créé ici e2e"))).toBe(true);
  });
});
