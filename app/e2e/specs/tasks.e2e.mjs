// Tâches de bout en bout, à la souris (locale fr imposée) :
// - « Tâches » de la bascule en haut du panneau de gauche affiche la
//   liste « Mes tâches », créée d'office ; le bouton est enfoncé ;
// - le champ « Ajouter une tâche » ajoute une tâche (Entrée, puis le
//   bouton « Ajouter ») ; le nombre de tâches à faire suit ;
// - la case coche une tâche, qui quitte la liste ; « Afficher les tâches
//   faites » la montre barrée ; la décocher la remet à faire ; sans tâche
//   faite, la section et son bouton disparaissent, repliés ;
// - « Modifier » ouvre la tâche : notes et échéance avec heure,
//   affichées sous le titre ; « Retirer l'échéance » l'efface ;
// - une tâche due aujourd'hui paraît dans l'agenda, distincte des
//   événements : sa case la coche depuis l'agenda, son titre ouvre la
//   tâche, où « Ajouter un rappel » ajoute un rappel gardé à
//   l'enregistrement ; le bouton « Tâches » de la barre de l'agenda les
//   masque puis les réaffiche ;
// - « Supprimer » retire une tâche ;
// - « Ajouter une sous-tâche » découpe une tâche en étapes, affichées en
//   retrait avec l'avancement (« 1 sur 2 ») ; cocher la tâche propose de
//   cocher aussi ses sous-tâches ; la supprimer dit combien de
//   sous-tâches partent avec elle ;
// - la fenêtre de la tâche règle sa priorité et la marque « En cours » :
//   étiquettes dans la liste ; les menus « Afficher » et « Trier par »
//   filtrent (en retard, toutes) et trient (priorité) la liste ;
// - « Répéter » (grisé sans échéance) répète une tâche chaque jour,
//   rappelé sous le titre ; la cocher la laisse à faire au lendemain et
//   range la fois faite dans les tâches faites ; avec des sous-tâches,
//   la cocher ne pose pas de question et remet ses étapes à faire ;
//   « Ne se répète pas » arrête la répétition ;
// - « Nouvelle liste » crée une liste, choisie aussitôt ; un nom déjà
//   pris est refusé ; son menu « ⋯ » la renomme puis la supprime après
//   une confirmation qui dit combien de tâches disparaissent ; « Mes
//   tâches » n'a pas « Supprimer la liste… » ;
// - Ctrl+1 revient au courrier, Ctrl+3 aux tâches ; « Courrier » revient
//   aux dossiers ;
// - « Plus… » → « Créer une tâche » sur un mail ouvert : tâches
//   affichées, fenêtre « Nouvelle tâche » préremplie (sujet sans « Re : »,
//   notes citant l'expéditeur), puis « Ouvrir le mail d'origine » dans la
//   fenêtre de la tâche revient au courrier sur ce mail ; même commande
//   au clic droit sur la conversation, « Annuler » ne crée rien.
//
// Le profil est commun aux scénarios : tout ce qui est créé ici est
// supprimé à la fin (tâches de « Mes tâches », liste ajoutée).
import { $, $$, browser, expect } from "@wdio/globals";
import {
  address,
  addTestAccount,
  appendMessages,
  barAction,
  openContextMenu,
  openMenu,
  removeTestAccount,
} from "./helpers.mjs";

const PAIN = "Acheter du pain (e2e)";
const RAPPORT = "Envoyer le rapport (e2e)";
const POUBELLES = "Sortir les poubelles (e2e)";
const LISTE = "Courses e2e";
const DEMENAGER = "Déménager (e2e)";
const RELECTURE = "Relire le devis (e2e)";

/** Mail qui demande quelque chose, à transformer en tâche. */
const quoteMail = `From: Inès Moreau <ines@norelly.test>
To: ${address}
Subject: Re: ${RELECTURE}
Date: Mon, 2 Nov 2026 08:00:00 +0000
Message-ID: <taches-devis@norelly.test>
MIME-Version: 1.0
Content-Type: text/plain; charset=utf-8

Peux-tu relire le devis avant vendredi ?
`;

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
/** Bouton « Afficher / Masquer les tâches faites (n) ». */
const doneToggle = () => view().$("button*=les tâches faites");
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
    await appendMessages([quoteMail]);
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
    // Plus aucune tâche faite : la section se replie, son bouton disparaît.
    await doneToggle().waitForExist({ reverse: true, timeout: 10000 });
  });

  it("ajoute des notes et une échéance, puis retire l'échéance", async () => {
    await button(`Modifier « ${RAPPORT} »`).click();
    const form = dialog("Tâche");
    await form.waitForDisplayed();
    const notes = form.$("textarea");
    await notes.setValue("Chiffres du trimestre");
    await expect(notes).toHaveValue("Chiffres du trimestre");
    await form.$('input[type="date"]').setValue("2030-06-03");
    await form.$('input[type="time"]').setValue("18:30");
    // La saisie de l'échéance garde les notes tapées avant.
    await expect(notes).toHaveValue("Chiffres du trimestre");
    await form.$("button=Enregistrer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    // Début des notes sous le titre. Coupé au besoin (`overflow: hidden`),
    // il est absent du texte que WebKitWebDriver rend pour la ligne : il
    // est vérifié affiché, puis lu dans la page.
    const notesText = row(RAPPORT).$(".notes-text");
    await expect(notesText).toBeDisplayed();
    await expect(notesText).toHaveElementProperty("innerText", "Chiffres du trimestre");
    await expect(row(RAPPORT)).toHaveText(expect.stringContaining("Échéance : 3 juin 2030"));

    // Un clic sur le titre ouvre aussi la tâche.
    await row(RAPPORT).$("button.title").click();
    await form.waitForDisplayed();
    await form.$("button=Retirer l'échéance").click();
    await form.$("button=Enregistrer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect(row(RAPPORT)).not.toHaveText(expect.stringContaining("Échéance"));
  });

  it("découpe une tâche en sous-tâches, la coche avec elles, la supprime avec", async () => {
    await addField().setValue(DEMENAGER);
    await browser.keys("Enter");
    await row(DEMENAGER).waitForDisplayed({ timeout: 10000 });

    await button(`Ajouter une sous-tâche à « ${DEMENAGER} »`).click();
    const field = view().$('input[placeholder="Titre de la sous-tâche, puis Entrée"]');
    await field.waitForDisplayed();
    await field.setValue("Cartons");
    await browser.keys("Enter");
    await check("Cartons").waitForDisplayed({ timeout: 10000 });
    await field.setValue("Adresse");
    await view().$("form*=Fermer").$("button=Ajouter").click();
    await check("Adresse").waitForDisplayed({ timeout: 10000 });
    await view().$("button=Fermer").click();
    await expect(view().$(`ul[aria-label="Sous-tâches de « ${DEMENAGER} »"]`)).toBeDisplayed();
    await expect(view()).toHaveText(expect.stringContaining("0 sur 2"));

    // Une étape cochée fait avancer la tâche, qui reste à faire.
    await check("Cartons").click();
    await uncheck("Cartons").waitForDisplayed({ timeout: 10000 });
    await expect(view()).toHaveText(expect.stringContaining("1 sur 2"));
    await expect(row(DEMENAGER)).toBeDisplayed();

    // Cocher la tâche : le dialogue propose de cocher aussi les étapes.
    await check(DEMENAGER).click();
    const ask = dialog(`Marquer « ${DEMENAGER} » comme faite ?`);
    await ask.waitForDisplayed();
    await expect(ask).toHaveText(
      expect.stringContaining("Une de ses sous-tâches est encore à faire."),
    );
    await ask.$("button=Annuler").click();
    await ask.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect(check(DEMENAGER)).not.toBeSelected();
    await check(DEMENAGER).click();
    await ask.waitForDisplayed();
    await ask.$("button=Cocher aussi les sous-tâches").click();
    await ask.waitForDisplayed({ reverse: true, timeout: 10000 });
    await row(DEMENAGER).waitForExist({ reverse: true, timeout: 10000 });

    // Dans les tâches faites, avec ses étapes ; la supprimer les emporte.
    await view().$("button*=Afficher les tâches faites").click();
    await uncheck(DEMENAGER).waitForDisplayed({ timeout: 10000 });
    await expect(view()).toHaveText(expect.stringContaining("2 sur 2"));
    await button(`Supprimer « ${DEMENAGER} »`).click();
    const confirm = dialog(`Supprimer « ${DEMENAGER} » ?`);
    await confirm.waitForDisplayed();
    await expect(confirm).toHaveText(
      expect.stringContaining("Ses 2 sous-tâches seront supprimées elles aussi."),
    );
    await confirm.$("button=Supprimer la tâche").click();
    await confirm.waitForDisplayed({ reverse: true, timeout: 10000 });
    await row(DEMENAGER).waitForExist({ reverse: true, timeout: 10000 });
    await expect(uncheck("Cartons")).not.toBeExisting();
    await doneToggle().waitForExist({ reverse: true, timeout: 10000 });
  });

  it("règle priorité et « en cours », puis filtre et trie la liste", async () => {
    await button(`Modifier « ${RAPPORT} »`).click();
    const form = dialog("Tâche");
    await form.waitForDisplayed();
    // Le menu « Priorité », désigné par son libellé (la fenêtre en a d'autres).
    await form
      .$("//label[span[normalize-space()='Priorité']]//select")
      .selectByVisibleText("Haute");
    await form.$("label=En cours").click();
    await form.$("button=Enregistrer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect(row(RAPPORT).$(".badge.priority")).toHaveText("Haute");
    await expect(row(RAPPORT).$(".badge.in-process")).toHaveText("En cours");

    const show = view().$("//label[span[normalize-space()='Afficher']]//select");
    const sort = view().$("//label[span[normalize-space()='Trier par']]//select");
    const titles = async () =>
      Promise.all(
        await view()
          .$$("li .text")
          .map((el) => el.getText()),
      );

    await sort.selectByVisibleText("Priorité");
    await waitFor(async () => (await titles())[0] === RAPPORT, "tâche haute en tête");

    // « En retard » : aucune des deux tâches n'a d'échéance passée.
    await show.selectByVisibleText("En retard");
    await expect(view().$("p=Aucune tâche ici.")).toBeDisplayed();

    await show.selectByVisibleText("Toutes");
    await row(PAIN).waitForDisplayed({ timeout: 10000 });
    await expect(view().$("button*=Afficher les tâches faites")).not.toBeExisting();

    // Retour à la vue habituelle.
    await show.selectByVisibleText("À faire");
    await sort.selectByVisibleText("Ordre d'ajout");
    await waitFor(async () => (await titles())[0] === PAIN, "ordre d'ajout");
  });

  it("montre une tâche due aujourd'hui dans l'agenda : cochable, ouvrable, masquable", async () => {
    const now = new Date();
    const today = [now.getFullYear(), now.getMonth() + 1, now.getDate()]
      .map((n) => String(n).padStart(2, "0"))
      .join("-");
    await button(`Modifier « ${RAPPORT} »`).click();
    const form = dialog("Tâche");
    await form.waitForDisplayed();
    await form.$('input[type="date"]').setValue(today);
    await form.$('input[type="time"]').setValue("23:00");
    // Rappels : proposés une fois l'échéance choisie.
    await form.$("button=Ajouter un rappel").click();
    await expect(form.$('select[aria-label="Rappel 1"]')).toBeDisplayed();
    await form.$("button=Enregistrer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });

    await $("nav").$("button=Agenda").click();
    await $("main").$("button=Semaine").click();
    const chip = $(`button[aria-label="Ouvrir la tâche « ${RAPPORT} », échéance à 23:00"]`);
    await chip.waitForDisplayed({ timeout: 20000 });
    // Jamais recopiée en événement.
    await expect($(`button[aria-label^="Ouvrir l'événement : ${RAPPORT}"]`)).not.toBeExisting();

    // Cochée depuis l'agenda, elle y reste, barrée ; décochée de même.
    await check(RAPPORT).click();
    await uncheck(RAPPORT).waitForDisplayed({ timeout: 10000 });
    await uncheck(RAPPORT).click();
    await check(RAPPORT).waitForDisplayed({ timeout: 10000 });

    // Son titre ouvre la tâche, rappel compris.
    await chip.click();
    await form.waitForDisplayed();
    await expect(form.$('select[aria-label="Rappel 1"]')).toBeDisplayed();
    await form.$("button=Annuler").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });

    // « Tâches » de la barre de l'agenda : masque puis réaffiche.
    const toggle = $('//main//button[@aria-pressed="true"][normalize-space()="Tâches"]');
    await toggle.click();
    await chip.waitForExist({ reverse: true, timeout: 10000 });
    await $('//main//button[@aria-pressed="false"][normalize-space()="Tâches"]').click();
    await chip.waitForDisplayed({ timeout: 10000 });

    await $("nav").$("button=Tâches").click();
    await view().waitForDisplayed({ timeout: 10000 });
  });

  it("répète une tâche, la coche pour une fois, puis arrête la répétition", async () => {
    await addField().setValue(POUBELLES);
    await browser.keys("Enter");
    await row(POUBELLES).waitForDisplayed({ timeout: 10000 });

    await button(`Modifier « ${POUBELLES} »`).click();
    const form = dialog("Tâche");
    await form.waitForDisplayed();
    const repeat = form.$('//label[.//span[normalize-space()="Répéter"]]//select');
    // Sans échéance, la répétition attend une date.
    await expect(repeat).toBeDisabled();
    await form.$('input[type="date"]').setValue("2030-06-04");
    await expect(repeat).toBeEnabled();
    await repeat.selectByAttribute("value", "daily");
    await form.$("button=Enregistrer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect(row(POUBELLES)).toHaveText(expect.stringContaining("Se répète : Chaque jour"));

    // Cochée : reste à faire, au lendemain ; la fois faite est rangée.
    await check(POUBELLES).click();
    await waitFor(
      async () => (await row(POUBELLES).getText()).includes("Échéance : 5 juin 2030"),
      "tâche répétée avancée au lendemain",
    );
    await expect(check(POUBELLES)).not.toBeChecked();
    await view().$("button*=Afficher les tâches faites").click();
    await uncheck(POUBELLES).waitForDisplayed({ timeout: 10000 });
    // Même titre que la tâche à faire : la fois faite est désignée par sa ligne.
    await $(
      `//li[.//input[@aria-label="Remettre « ${POUBELLES} » à faire"]]//button[@aria-label="Supprimer « ${POUBELLES} »"]`,
    ).click();
    await uncheck(POUBELLES).waitForExist({ reverse: true, timeout: 10000 });
    await expect(check(POUBELLES)).toBeDisplayed();
    await doneToggle().waitForExist({ reverse: true, timeout: 10000 });

    // Ses sous-tâches, liste de contrôle réutilisée : une étape cochée le
    // reste ; cocher la tâche, sans question, l'avance et remet l'étape à
    // faire.
    await button(`Ajouter une sous-tâche à « ${POUBELLES} »`).click();
    const field = view().$('input[placeholder="Titre de la sous-tâche, puis Entrée"]');
    await field.waitForDisplayed();
    await field.setValue("Bac jaune");
    await browser.keys("Enter");
    await check("Bac jaune").waitForDisplayed({ timeout: 10000 });
    await view().$("button=Fermer").click();
    await check("Bac jaune").click();
    await uncheck("Bac jaune").waitForDisplayed({ timeout: 10000 });
    await expect(view()).toHaveText(expect.stringContaining("1 sur 1"));
    await check(POUBELLES).click();
    await waitFor(
      async () => (await row(POUBELLES).getText()).includes("Échéance : 6 juin 2030"),
      "tâche répétée aux sous-tâches avancée au lendemain",
    );
    await expect(dialog(`Marquer « ${POUBELLES} » comme faite ?`)).not.toBeExisting();
    await check("Bac jaune").waitForDisplayed({ timeout: 10000 });
    await expect(view()).toHaveText(expect.stringContaining("0 sur 1"));
    // La fois faite, sans sous-tâches, est rangée puis supprimée.
    await view().$("button*=Afficher les tâches faites").click();
    await uncheck(POUBELLES).waitForDisplayed({ timeout: 10000 });
    await $(
      `//li[.//input[@aria-label="Remettre « ${POUBELLES} » à faire"]]//button[@aria-label="Supprimer « ${POUBELLES} »"]`,
    ).click();
    await uncheck(POUBELLES).waitForExist({ reverse: true, timeout: 10000 });
    await doneToggle().waitForExist({ reverse: true, timeout: 10000 });
    // Une sous-tâche n'a pas de ligne à elle : sa case disparaît.
    await button(`Supprimer « Bac jaune »`).click();
    await check("Bac jaune").waitForExist({ reverse: true, timeout: 10000 });

    // Arrêter la répétition.
    await button(`Modifier « ${POUBELLES} »`).click();
    await form.waitForDisplayed();
    await repeat.selectByAttribute("value", "never");
    await form.$("button=Enregistrer").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect(row(POUBELLES)).not.toHaveText(expect.stringContaining("Se répète"));
    await deleteTask(POUBELLES);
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

  it("crée une tâche depuis un mail (« Plus… »), puis rouvre le mail", async () => {
    await $("nav").$("button*=Boîte de réception unifiée").click();
    const conversation = $(`span=Re: ${RELECTURE}`);
    await conversation.waitForDisplayed({ timeout: 90000 });
    await conversation.click();
    const reader = $('article[aria-label="Conversation"]');
    await expect(reader.$(`h1=Re: ${RELECTURE}`)).toBeDisplayed({ wait: 30000 });

    await barAction(reader.$('[role="toolbar"]'), "Créer une tâche");
    const creation = dialog("Nouvelle tâche");
    await creation.waitForDisplayed({ timeout: 10000 });
    await expect(view()).toBeDisplayed();
    // Titre : le sujet sans « Re : » ; notes : l'expéditeur, puis la
    // citation.
    await expect(creation.$('input[type="text"]')).toHaveValue(RELECTURE);
    const notes = creation.$("textarea");
    await expect(notes).toHaveValue(expect.stringContaining("Inès Moreau"));
    await expect(notes).toHaveValue(
      expect.stringContaining("> Peux-tu relire le devis avant vendredi ?"),
    );
    await creation.$("button=Enregistrer").click();
    // Fiche refermée ; un refus s'afficherait dans la fiche, cité ici.
    // Sélecteur d'un seul tenant : la fiche retirée de la page, il ne
    // trouve simplement rien.
    const refusal = $(
      '//*[@role="dialog"][@data-state="open"][.//*[@role="heading"][normalize-space()="Nouvelle tâche"]]//*[@role="alert"]',
    );
    await waitFor(
      async () => !(await creation.isDisplayed()) || (await refusal.isExisting()),
      "fiche « Nouvelle tâche » refermée",
      10000,
    );
    if (await refusal.isExisting()) {
      throw new Error(`tâche refusée : ${await refusal.getText()}`);
    }
    await row(RELECTURE).waitForDisplayed({ timeout: 10000 });

    await button(`Modifier « ${RELECTURE} »`).click();
    const form = dialog("Tâche");
    await form.waitForDisplayed();
    await form.$("button=Ouvrir le mail d'origine").click();
    await form.waitForDisplayed({ reverse: true, timeout: 10000 });
    await waitFor(async () => !(await view().isExisting()), "courrier affiché");
    await expect(reader.$(`h1=Re: ${RELECTURE}`)).toBeDisplayed({ wait: 30000 });

    // La même commande au clic droit sur la conversation ; Annuler ne crée
    // rien.
    await openContextMenu($(`//*[@role="option"][.//*[normalize-space()="Re: ${RELECTURE}"]]`));
    await menuItem("Créer une tâche").click();
    const again = dialog("Nouvelle tâche");
    await again.waitForDisplayed({ timeout: 10000 });
    await expect(again.$('input[type="text"]')).toHaveValue(RELECTURE);
    await again.$("button=Annuler").click();
    await again.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect(
      view().$$(
        `//span[contains(concat(" ", @class, " "), " text ")][normalize-space()="${RELECTURE}"]`,
      ),
    ).toBeElementsArrayOfSize(1);

    // Nettoyage : la tâche créée est supprimée.
    await deleteTask(RELECTURE);
    await $("nav").$("button=Courrier").click();
    await waitFor(async () => !(await view().isExisting()), "courrier affiché");
  });
});
