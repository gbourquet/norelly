// Tâches de bout en bout, à la souris (locale fr imposée) :
// - « Tâches » de la bascule en haut du panneau de gauche affiche la
//   liste « Mes tâches », créée d'office ; le bouton est enfoncé ;
// - le champ « Ajouter une tâche » ajoute une tâche (Entrée, puis le
//   bouton « Ajouter ») ; le nombre de tâches à faire suit ;
// - la case coche une tâche, qui quitte la liste ; « Afficher les tâches
//   faites » la montre barrée ; la décocher la remet à faire ;
// - « Modifier » ouvre la tâche : notes et échéance avec heure,
//   affichées sous le titre ; « Retirer l'échéance » l'efface ;
// - « Supprimer » retire une tâche ;
// - « Nouvelle liste » crée une liste, choisie aussitôt ; un nom déjà
//   pris est refusé ; son menu « ⋯ » la renomme puis la supprime après
//   une confirmation qui dit combien de tâches disparaissent ; « Mes
//   tâches » n'a pas « Supprimer la liste… » ;
// - Ctrl+1 revient au courrier, Ctrl+3 aux tâches ; « Courrier » revient
//   aux dossiers.
//
// Le profil est commun aux scénarios : tout ce qui est créé ici est
// supprimé à la fin (tâches de « Mes tâches », liste ajoutée).
import { $, $$, browser, expect } from "@wdio/globals";
import { addTestAccount, openMenu, removeTestAccount } from "./helpers.mjs";

const PAIN = "Acheter du pain (e2e)";
const RAPPORT = "Envoyer le rapport (e2e)";
const LISTE = "Courses e2e";

/** Bouton visible dont le libellé (texte ou `aria-label`) est `name`. */
const button = (name) =>
  $(
    `//button[@aria-label="${name}" or normalize-space()="${name}"][not(ancestor::*[@aria-hidden="true"])]`,
  );

/** Dialogue ouvert titré `name`. */
const dialog = (name) =>
  $(`//*[@role="dialog"][@data-state="open"][.//*[@role="heading"][normalize-space()="${name}"]]`);

/** Entrée de menu dont le libellé est exactement `label`. */
const menuItem = (label) =>
  $(`//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="${label}"]]`);

const view = () => $('section[aria-label^="Tâches de la liste "]');
const addField = () => view().$('input[placeholder="Ajouter une tâche, puis Entrée"]');
/** Ligne de la tâche `title`. */
const row = (title) =>
  view().$(
    `//li[.//span[contains(concat(" ", @class, " "), " text ")][normalize-space()="${title}"]]`,
  );
const check = (title) => $(`input[aria-label="Marquer « ${title} » comme faite"]`);
const uncheck = (title) => $(`input[aria-label="Remettre « ${title} » à faire"]`);
/** Liste `name` du panneau de gauche. */
const listButton = (name) =>
  $(
    `//nav//button[.//span[contains(concat(" ", @class, " "), " name ")][normalize-space()="${name}"]]`,
  );

async function waitFor(check, message, timeout = 20000) {
  await browser.waitUntil(check, { timeout, interval: 300, timeoutMsg: message });
}

async function deleteTask(title) {
  await button(`Supprimer « ${title} »`).click();
  await row(title).waitForExist({ reverse: true, timeout: 10000 });
}

describe("tâches", () => {
  before(async () => {
    await addTestAccount();
  });

  // Un scénario interrompu peut laisser un dialogue ouvert ou les tâches
  // affichées : ils sont refermés pour que le compte soit supprimé.
  after(async () => {
    const openDialogs = () => $$('[role="dialog"][data-state="open"]');
    for (let i = 0; i < 5 && (await openDialogs()).length > 0; i++) {
      await browser.keys("Escape");
      await browser.pause(300);
    }
    if (await view().isExisting()) {
      await $("nav").$("button=Courrier").click();
      await waitFor(async () => !(await view().isExisting()), "courrier affiché");
    }
    await removeTestAccount();
  });

  it("ouvre « Mes tâches » depuis la bascule du panneau de gauche", async () => {
    await $("nav").$("button=Tâches").click();
    await view().waitForDisplayed({ timeout: 20000 });
    await expect(view().$("h1")).toHaveText("Mes tâches");
    await expect(listButton("Mes tâches")).toBeDisplayed();
    await expect($('nav button[aria-pressed="true"]')).toHaveText("Tâches");
  });

  it("ajoute une tâche en tapant son titre, au clavier puis au bouton", async () => {
    await addField().setValue(PAIN);
    await browser.keys("Enter");
    await row(PAIN).waitForDisplayed({ timeout: 10000 });
    await expect(addField()).toHaveValue("");
    await addField().setValue(RAPPORT);
    await view().$("button=Ajouter").click();
    await row(RAPPORT).waitForDisplayed({ timeout: 10000 });
  });

  it("coche une tâche, la retrouve dans les tâches faites, la décoche", async () => {
    await check(PAIN).click();
    await row(PAIN).waitForExist({ reverse: true, timeout: 10000 });
    const toggle = view().$("button*=Afficher les tâches faites");
    await toggle.click();
    await uncheck(PAIN).waitForDisplayed({ timeout: 10000 });
    await uncheck(PAIN).click();
    await check(PAIN).waitForDisplayed({ timeout: 10000 });
    await view().$("button*=Masquer les tâches faites").click();
  });

  it("ajoute des notes et une échéance, puis retire l'échéance", async () => {
    await button(`Modifier « ${RAPPORT} »`).click();
    const form = dialog("Tâche");
    await form.waitForDisplayed();
    await form.$("textarea").setValue("Chiffres du trimestre");
    await form.$('input[type="date"]').setValue("2030-06-03");
    await form.$('input[type="time"]').setValue("18:30");
    await form.$("button=Enregistrer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect(row(RAPPORT)).toHaveText(expect.stringContaining("Chiffres du trimestre"));
    await expect(row(RAPPORT)).toHaveText(expect.stringContaining("Échéance : 3 juin 2030"));

    await row(RAPPORT).$(`button[title="Modifier « ${RAPPORT} »"]`).click();
    await form.waitForDisplayed();
    await form.$("button=Retirer l'échéance").click();
    await form.$("button=Enregistrer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect(row(RAPPORT)).not.toHaveText(expect.stringContaining("Échéance"));
  });

  it("crée, renomme puis supprime une liste ; « Mes tâches » reste", async () => {
    await $("nav").$("button=Nouvelle liste").click();
    const form = dialog("Nouvelle liste de tâches");
    await form.waitForDisplayed();
    await form.$("input").setValue(LISTE);
    await form.$("button=Créer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect(view().$("h1")).toHaveText(LISTE);
    await addField().setValue("Lait");
    await browser.keys("Enter");
    await row("Lait").waitForDisplayed({ timeout: 10000 });

    // Nom déjà pris (à la casse près) : refusé, la fenêtre l'explique.
    await $("nav").$("button=Nouvelle liste").click();
    await form.waitForDisplayed();
    await form.$("input").setValue("mes tâches");
    await form.$("button=Créer").click();
    await expect(form.$('[role="alert"]')).toHaveText("Une liste de tâches porte déjà ce nom.");
    await form.$("button=Annuler").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });

    await openMenu(button(`Actions de la liste ${LISTE}`));
    await menuItem("Renommer la liste…").click();
    const rename = dialog("Renommer la liste");
    await rename.waitForDisplayed();
    await rename.$("input").setValue(`${LISTE} du samedi`);
    await rename.$("button=Renommer").click();
    await rename.waitForDisplayed({ reverse: true, timeout: 10000 });
    await listButton(`${LISTE} du samedi`).waitForDisplayed({ timeout: 10000 });

    // « Mes tâches » ne propose pas la suppression.
    await openMenu(button("Actions de la liste Mes tâches"));
    await menuItem("Renommer la liste…").waitForDisplayed();
    await expect(menuItem("Supprimer la liste…")).not.toBeExisting();
    await browser.keys("Escape");

    await openMenu(button(`Actions de la liste ${LISTE} du samedi`));
    await menuItem("Supprimer la liste…").click();
    const confirm = dialog(`Supprimer la liste « ${LISTE} du samedi » ?`);
    await confirm.waitForDisplayed();
    await expect(confirm).toHaveText(
      expect.stringContaining("Ses tâches (1) seront supprimées aussi."),
    );
    await confirm.$("button=Supprimer la liste").click();
    await confirm.waitForDisplayed({ reverse: true, timeout: 10000 });
    await listButton(`${LISTE} du samedi`).waitForExist({ reverse: true, timeout: 10000 });
    await expect(view().$("h1")).toHaveText("Mes tâches");
  });

  it("raccourcis en accélérateurs, puis supprime les tâches créées", async () => {
    await browser.keys(["Control", "1"]);
    await waitFor(async () => !(await view().isExisting()), "courrier affiché");
    await browser.keys(["Control", "3"]);
    await view().waitForDisplayed({ timeout: 10000 });
    await deleteTask(PAIN);
    await deleteTask(RAPPORT);
    await $("nav").$("button=Courrier").click();
    await waitFor(async () => !(await view().isExisting()), "courrier affiché");
  });
});
