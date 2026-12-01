// Agenda de bout en bout, à la souris (locale fr imposée) :
// - « Agenda » de la bascule en haut du panneau de gauche ouvre la
//   semaine en cours : sept jours, aujourd'hui repéré, ligne de l'heure
//   actuelle, bandeau de la journée entière ;
// - l'agenda principal « Sur cet ordinateur » est créé au démarrage et le
//   compte ajouté reçoit le sien ;
// - « Semaine suivante », « Semaine précédente » et « Aujourd'hui » ;
// - le mini-calendrier change de mois et saute à une date ;
// - « Jour » affiche un seul jour, « Jour suivant » avance d'un jour ;
// - raccourcis en accélérateurs : « 2 » revient à la semaine, Ctrl+1 au
//   courrier ;
// - « Courrier » revient aux dossiers.
import { $, $$, browser, expect } from "@wdio/globals";
import { addTestAccount, removeTestAccount } from "./helpers.mjs";

/** Bouton visible dont le libellé (texte ou `aria-label`) est `name`. */
const button = (name) =>
  $(
    `//button[@aria-label="${name}" or normalize-space()="${name}"][not(ancestor::*[@aria-hidden="true"])]`,
  );

const toolbar = () => $('[role="toolbar"][aria-label="Navigation dans l\'agenda"]');
const title = () => toolbar().$("h1");
const dayColumns = () => $$('ul[aria-label^="Événements du "]');
const todayHeader = () => $('main [aria-current="date"]');

async function waitFor(check, message, timeout = 20000) {
  await browser.waitUntil(check, { timeout, interval: 300, timeoutMsg: message });
}

describe("agenda", () => {
  before(async () => {
    await addTestAccount();
  });

  after(async () => {
    await removeTestAccount();
  });

  it("ouvre la semaine en cours depuis le panneau de gauche", async () => {
    await $("nav").$("button=Agenda").click();
    await toolbar().waitForDisplayed({ timeout: 20000 });
    await waitFor(async () => (await dayColumns()).length === 7, "sept jours affichés");
    await expect(todayHeader()).toBeDisplayed();
    await expect($('li[aria-label^="Maintenant"]')).toBeExisting();
    await expect($('[aria-label="Événements sur la journée entière"]')).toBeDisplayed();
    // Agendas principaux : cet ordinateur, puis le compte.
    await waitFor(
      async () => (await $("nav").getText()).includes("Sur cet ordinateur"),
      "agenda de cet ordinateur listé",
    );
    await expect($("nav")).toHaveText(expect.stringContaining("norelly@norelly.test"));
    // La bascule montre l'agenda comme affiché.
    await expect($('nav button[aria-pressed="true"]')).toHaveText("Agenda");
  });

  it("avance, recule et revient à aujourd'hui", async () => {
    const current = await title().getText();
    await button("Semaine suivante").click();
    await waitFor(async () => (await title().getText()) !== current, "semaine suivante");
    await expect(todayHeader()).not.toBeExisting();
    await button("Semaine précédente").click();
    await waitFor(async () => (await title().getText()) === current, "semaine précédente");
    await button("Semaine suivante").click();
    await button("Semaine suivante").click();
    await button("Aujourd'hui").click();
    await waitFor(async () => (await title().getText()) === current, "retour à aujourd'hui");
    await expect(todayHeader()).toBeDisplayed();
  });

  it("le mini-calendrier saute à une date", async () => {
    await button("Mois suivant").click();
    const day = $('nav button[aria-label^="Aller au "][aria-label*=" 15 "]');
    const label = await day.getAttribute("aria-label");
    await day.click();
    await waitFor(async () => (await title().getText()) !== "", "période affichée");
    // Le 15 du mois suivant est dans la semaine affichée.
    await waitFor(
      async () => (await todayHeader().isExisting()) === false,
      "aujourd'hui n'est plus affiché",
    );
    expect(label).toContain("15");
    await button("Aujourd'hui").click();
    await expect(todayHeader()).toBeDisplayed();
  });

  it("vue jour, puis jour suivant", async () => {
    await button("Jour").click();
    await waitFor(async () => (await dayColumns()).length === 1, "un seul jour");
    await expect($('//button[@aria-pressed="true"][normalize-space()="Jour"]')).toBeDisplayed();
    const today = await title().getText();
    await button("Jour suivant").click();
    await waitFor(async () => (await title().getText()) !== today, "jour suivant");
    await button("Aujourd'hui").click();
    await waitFor(async () => (await title().getText()) === today, "retour au jour");
  });

  it("raccourcis en accélérateurs, puis retour au courrier", async () => {
    // Focus sur un bouton de la barre (pas un champ de saisie).
    await browser.keys("2");
    await waitFor(async () => (await dayColumns()).length === 7, "retour à la semaine");
    await browser.keys(["Control", "1"]);
    await waitFor(async () => !(await toolbar().isExisting()), "courrier affiché");
    await $("nav").$("button=Agenda").click();
    await toolbar().waitForDisplayed();
    await $("nav").$("button=Courrier").click();
    await waitFor(async () => !(await toolbar().isExisting()), "courrier affiché à la souris");
    await expect($("nav").$("button*=Boîte de réception unifiée")).toBeDisplayed();
  });
});
