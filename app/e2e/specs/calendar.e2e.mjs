// Agenda de bout en bout, à la souris (locale fr imposée) :
// - « Agenda » de la bascule en haut du panneau de gauche ouvre la
//   semaine en cours : sept jours, aujourd'hui repéré, ligne de l'heure
//   actuelle, bandeau de la journée entière ;
// - l'agenda principal « Sur cet ordinateur » est créé au démarrage et le
//   compte ajouté reçoit le sien ;
// - « Semaine suivante », « Semaine précédente » et « Aujourd'hui » ;
// - le mini-calendrier change de mois et saute à une date ;
// - « Jour » affiche un seul jour, « Jour suivant » avance d'un jour ;
// - « Nouvel agenda » crée un agenda rattaché au compte, sa case le masque
//   et le réaffiche, son menu « ⋯ » le renomme puis le supprime après
//   une confirmation qui dit combien d'événements disparaissent ; un
//   agenda principal n'a pas « Supprimer » ;
// - « Mois » affiche six semaines, « Mois suivant » avance d'un mois, le
//   numéro d'un jour ouvre la vue jour ;
// - « Planning » liste les prochains événements (aucun ici) ; « 3 » et
//   « 4 » ouvrent le mois et le planning ; la vue choisie est retenue ;
// - rappels : le rappel par défaut, un second ajouté, visibles sur la
//   fiche, un retiré ; le bouton « Rappels » ouvre le panneau des rappels ;
// - « Nouvel événement » : dialogue complet, fiche (texte échappé, lien
//   de visio), modification, suppression confirmée ; clic sur un créneau :
//   création rapide, titre seul, Entrée ;
// - le champ « Rechercher dans l'agenda » de la barre trouve un événement
//   (casse, accents, début de mot), dit quand rien n'est trouvé, se
//   referme par Échap ; « / » y place le curseur ; un clic sur un
//   résultat ouvre son jour ;
// - événement répété « Chaque jour » : la fiche dit la répétition ; une
//   occurrence modifiée seule (« Cet événement »), une autre supprimée
//   avec les suivantes, puis toute la série (« Tous les événements ») ;
// - un événement glissé à la souris : Échap avant de relâcher le laisse en
//   place ; relâché une heure plus bas, il est déplacé, durée gardée ; son
//   bord bas tiré d'une heure allonge sa fin ; un clic ouvre toujours sa
//   fiche ;
// - raccourcis en accélérateurs : « 2 » revient à la semaine, Ctrl+1 au
//   courrier ;
// - « Courrier » revient aux dossiers ;
// - « Plus… » → « Créer un événement » sur un mail ouvert : dialogue
//   prérempli (sujet sans « Re : », citation), puis « Ouvrir le mail
//   d'origine » dans la fiche revient au courrier sur ce mail ; même
//   commande au clic droit sur la conversation.
//
// Indépendance de l'heure : un nouvel événement reçoit le rappel par
// défaut (10 minutes avant). Créé aujourd'hui à l'heure pleine suivante,
// son rappel serait dû aussitôt passé « h 50 », et le panneau des rappels
// s'ouvrirait par-dessus le scénario. Les événements sont donc créés un
// jour à venir (semaine suivante, lendemain), sauf celui tiré d'un mail,
// qui naît aujourd'hui et dont le rappel est retiré avant l'enregistrement.
import { $, $$, browser, expect } from "@wdio/globals";
import {
  address,
  addTestAccount,
  appendMessages,
  barAction,
  clickUncovered,
  openContextMenu,
  openMenu,
  removeTestAccount,
} from "./helpers.mjs";

const LUNCH = "Déjeuner de l'équipe agenda";

/** Mail qui propose un rendez-vous, à transformer en événement. */
const lunchMail = `From: Inès Moreau <ines@norelly.test>
To: ${address}
Subject: Re: TR: ${LUNCH}
Date: Mon, 2 Nov 2026 08:00:00 +0000
Message-ID: <agenda-dejeuner@norelly.test>
MIME-Version: 1.0
Content-Type: text/plain; charset=utf-8

On se retrouve jeudi midi à la cantine ?
`;

/** Bouton visible dont le libellé (texte ou `aria-label`) est `name`. */
const button = (name) =>
  $(
    `//button[@aria-label="${name}" or normalize-space()="${name}"][not(ancestor::*[@aria-hidden="true"])]`,
  );

/**
 * Dialogue ouvert titré `name`. Un dialogue qui se referme reste un
 * instant dans la page (animation de sortie, `data-state="closed"`) : il
 * n'est pas visé quand un autre s'ouvre à sa place (fiche, puis
 * modification).
 */
const dialog = (name) =>
  $(`//*[@role="dialog"][@data-state="open"][.//*[@role="heading"][normalize-space()="${name}"]]`);

/**
 * Texte d'un élément tel qu'il est écrit dans la page. Le pilote de
 * WebKit rend vide le texte d'un élément qui peut être tronqué par des
 * points de suspension (`text-overflow: ellipsis`), comme le titre de la
 * période ou l'en-tête d'un compte dans la liste des agendas, même
 * entièrement affiché.
 */
const text = async (element) =>
  ((await element.getProperty("textContent")) ?? "").replace(/\s+/g, " ").trim();

const toolbar = () => $('[role="toolbar"][aria-label="Navigation dans l\'agenda"]');
/** Titre de la période affichée. */
const title = () => text(toolbar().$("h1"));
const dayColumns = () => $$('ul[aria-label^="Événements du "]');
const todayHeader = () => $('main [aria-current="date"]');
const monthDays = () => $$('main button[aria-label^="Ouvrir le "]');
/** Créneau libre du `index`-ième jour affiché (cliqué en son milieu :
 * vers midi). */
const slot = (index) =>
  $(
    `(//ul[starts-with(@aria-label, "Événements du ")])[${index + 1}]//button[starts-with(@aria-label, "Créer un événement le ")]`,
  );
/** Événement affiché dont le titre est `name`. */
const openEvent = (name) => $(`button[aria-label^="Ouvrir l'événement : ${name}, "]`);

async function waitFor(check, message, timeout = 20000) {
  await browser.waitUntil(check, { timeout, interval: 300, timeoutMsg: message });
}

/** Ouvre la fiche de l'événement `name` et le supprime après confirmation. */
async function deleteEvent(name) {
  const event = openEvent(name);
  await event.click();
  const details = dialog(name);
  await details.waitForDisplayed();
  await details.$("button*=Supprimer").click();
  await details.$("button=Oui, supprimer").click();
  await details.waitForDisplayed({ reverse: true, timeout: 10000 });
  await event.waitForExist({ reverse: true, timeout: 10000 });
}

/** Création rapide d'un événement titré `name` sur le créneau `target`. */
async function quickCreate(target, name) {
  await target.click();
  const quick = dialog("Nouvel événement");
  await quick.waitForDisplayed();
  await quick.$('input[placeholder="Ajouter un titre"]').setValue(name);
  await browser.keys("Enter");
  await quick.waitForDisplayed({ reverse: true, timeout: 10000 });
  await openEvent(name).waitForDisplayed({ timeout: 10000 });
}

describe("agenda", () => {
  before(async () => {
    await appendMessages([lunchMail]);
    await addTestAccount();
  });

  // Un scénario interrompu peut laisser un dialogue ouvert ou l'agenda
  // affiché : ils sont refermés pour que le compte soit supprimé quand
  // même. Sinon, le scénario suivant ajouterait le même compte, refusé, et
  // échouerait à son tour.
  after(async () => {
    const openDialogs = () => $$('[role="dialog"][data-state="open"]');
    for (let i = 0; i < 5 && (await openDialogs()).length > 0; i++) {
      await browser.keys("Escape");
      await browser.pause(300);
    }
    if (await toolbar().isExisting()) {
      await $("nav").$("button=Courrier").click();
      await waitFor(async () => !(await toolbar().isExisting()), "courrier affiché");
    }
    await removeTestAccount();
  });

  it("ouvre la semaine en cours depuis le panneau de gauche", async () => {
    await $("nav").$("button=Agenda").click();
    await toolbar().waitForDisplayed({ timeout: 20000 });
    await waitFor(async () => (await dayColumns()).length === 7, "sept jours affichés");
    await expect(todayHeader()).toBeDisplayed();
    await expect($('li[aria-label^="Maintenant"]')).toBeExisting();
    await expect($('[aria-label="Événements sur la journée entière"]')).toBeDisplayed();
    // Agendas principaux : cet ordinateur, puis le compte (en-tête de son
    // adresse, son agenda « Agenda »).
    const primary = (owner, name) =>
      $(
        `//nav//h3[normalize-space()="${owner}"]/following-sibling::ul[1]//span[normalize-space()="${name}"]`,
      );
    await primary("Sur cet ordinateur", "Sur cet ordinateur").waitForExist({ timeout: 20000 });
    await primary(address, "Agenda").waitForExist({ timeout: 20000 });
    // La bascule montre l'agenda comme affiché.
    await expect($('nav button[aria-pressed="true"]')).toHaveText("Agenda");
  });

  it("avance, recule et revient à aujourd'hui", async () => {
    const current = await title();
    expect(current).not.toBe("");
    await button("Semaine suivante").click();
    await waitFor(async () => (await title()) !== current, "semaine suivante");
    await expect(todayHeader()).not.toBeExisting();
    await button("Semaine précédente").click();
    await waitFor(async () => (await title()) === current, "semaine précédente");
    await button("Semaine suivante").click();
    await button("Semaine suivante").click();
    await waitFor(async () => (await title()) !== current, "deux semaines plus loin");
    await button("Aujourd'hui").click();
    await waitFor(async () => (await title()) === current, "retour à aujourd'hui");
    await expect(todayHeader()).toBeDisplayed();
  });

  it("le mini-calendrier saute à une date", async () => {
    const current = await title();
    await button("Mois suivant").click();
    const day = $('nav button[aria-label^="Aller au "][aria-label*=" 15 "]');
    const label = (await day.getAttribute("aria-label")) ?? "";
    // « Aller au vendredi 15 janvier 2027 » : le jour sans l'année.
    const shown = label.replace(/^Aller au /, "").replace(/ \d{4}$/, "");
    await day.click();
    await waitFor(async () => (await title()) !== current, "période du 15 affichée");
    await expect(todayHeader()).not.toBeExisting();
    await expect($(`ul[aria-label="Événements du ${shown}"]`)).toBeExisting();
    await button("Aujourd'hui").click();
    await expect(todayHeader()).toBeDisplayed();
  });

  it("vue jour, puis jour suivant", async () => {
    await button("Jour").click();
    await waitFor(async () => (await dayColumns()).length === 1, "un seul jour");
    await expect($('//button[@aria-pressed="true"][normalize-space()="Jour"]')).toBeDisplayed();
    const today = await title();
    await button("Jour suivant").click();
    await waitFor(async () => (await title()) !== today, "jour suivant");
    await button("Aujourd'hui").click();
    await waitFor(async () => (await title()) === today, "retour au jour");
  });

  it("crée, masque, renomme puis supprime un agenda, à la souris", async () => {
    await button("Nouvel agenda").click();
    const creation = dialog("Nouvel agenda");
    await creation.waitForDisplayed();
    await creation.$("//label[span='Nom']//input").setValue("Sport");
    await creation.$("//label[span='Rattaché à']//select").selectByVisibleText(address);
    await creation.$('input[type="radio"][aria-label="Vert"]').click();
    await creation.$("button=Créer l'agenda").click();
    await creation.waitForDisplayed({ reverse: true });
    const sport = $('nav input[type="checkbox"][aria-label="Afficher « Sport »"]');
    await sport.waitForDisplayed();
    await expect(sport).toBeSelected();
    // Rangé sous le compte : après l'en-tête de l'adresse.
    expect(await text(sport.$("./ancestor::ul/preceding-sibling::h3[1]"))).toBe(address);

    // Masquer puis réafficher.
    await sport.click();
    await waitFor(async () => !(await sport.isSelected()), "agenda masqué");
    await sport.click();
    await waitFor(async () => sport.isSelected(), "agenda réaffiché");

    // Renommer par son menu « ⋯ ».
    await openMenu(button("Actions de l'agenda « Sport »"));
    await $('[role="menuitem"]*=Renommer').click();
    const edit = dialog("Modifier l'agenda");
    await edit.waitForDisplayed();
    await edit.$("//label[span='Nom']//input").setValue("Course à pied");
    await edit.$("button=Enregistrer").click();
    await edit.waitForDisplayed({ reverse: true });
    const renamed = $('nav input[aria-label="Afficher « Course à pied »"]');
    await renamed.waitForDisplayed();

    // Un agenda principal ne propose pas « Supprimer ».
    await openMenu(button("Actions de l'agenda « Sur cet ordinateur »"));
    await $('[role="menuitem"]*=Renommer').waitForDisplayed();
    await expect($('[role="menuitem"]*=Supprimer')).not.toBeExisting();
    await browser.keys("Escape");
    await $('[role="menuitem"]*=Renommer').waitForExist({ reverse: true });

    // Supprimer : la confirmation dit combien d'événements disparaissent.
    await openMenu(button("Actions de l'agenda « Course à pied »"));
    await $('[role="menuitem"]*=Supprimer').click();
    const removal = dialog("Supprimer l'agenda « Course à pied » ?");
    await removal.waitForDisplayed();
    await expect(removal).toHaveText(
      expect.stringContaining("Cet agenda ne contient aucun événement."),
    );
    await removal.$("button=Supprimer l'agenda").click();
    await removal.waitForDisplayed({ reverse: true });
    await waitFor(async () => !(await renamed.isExisting()), "agenda supprimé");
  });

  it("vue mois : six semaines, un jour s'ouvre d'un clic", async () => {
    await button("Mois").click();
    await waitFor(async () => (await monthDays()).length === 42, "six semaines affichées");
    await expect($('//button[@aria-pressed="true"][normalize-space()="Mois"]')).toBeDisplayed();
    const month = await title();
    await toolbar().$('button[aria-label="Mois suivant"]').click();
    await waitFor(async () => (await title()) !== month, "mois suivant");
    await button("Aujourd'hui").click();
    await waitFor(async () => (await title()) === month, "retour au mois en cours");
    // Le numéro d'aujourd'hui ouvre ce jour dans la vue jour.
    await $('main button[aria-current="date"]').click();
    await waitFor(async () => (await dayColumns()).length === 1, "jour ouvert depuis le mois");
    await expect($('//button[@aria-pressed="true"][normalize-space()="Jour"]')).toBeDisplayed();
  });

  it("planning : prochains événements, puis raccourcis 3 et 4", async () => {
    await button("Planning").click();
    await waitFor(async () => (await title()).startsWith("À partir du "), "planning affiché");
    await expect($("p=Aucun événement à venir.")).toBeDisplayed();
    await browser.keys("3");
    await waitFor(async () => (await monthDays()).length === 42, "mois par le raccourci 3");
    await browser.keys("4");
    await waitFor(
      async () => (await title()).startsWith("À partir du "),
      "planning par le raccourci 4",
    );
    // La vue choisie est retenue en revenant à l'agenda.
    await $("nav").$("button=Courrier").click();
    await waitFor(async () => !(await toolbar().isExisting()), "courrier affiché");
    await $("nav").$("button=Agenda").click();
    await waitFor(async () => (await title()).startsWith("À partir du "), "planning retenu");
  });

  it("crée un événement par « Nouvel événement », l'ouvre, le modifie, le supprime", async () => {
    // La grille des heures (le planning est retenu par le test précédent),
    // la semaine suivante : l'événement naît le lundi à 9 h.
    await button("Semaine").click();
    await waitFor(async () => (await dayColumns()).length === 7, "semaine affichée");
    await button("Semaine suivante").click();
    await expect(todayHeader()).not.toBeExisting();
    await $("nav").$("button*=Nouvel événement").click();
    const creation = dialog("Nouvel événement");
    await creation.waitForDisplayed();
    await creation.$('input[placeholder="Ajouter un titre"]').setValue("Point budget");
    await creation.$('//label[span[normalize-space()="Lieu"]]//input').setValue("Salle 2");
    await creation
      .$('//label[span[normalize-space()="Lien de visio"]]//input')
      .setValue("https://visio.norelly.test/budget");
    await creation
      .$('//label[span[normalize-space()="Description"]]//textarea')
      .setValue("<b>Ordre</b> du jour");
    await creation.$("button=Enregistrer").click();
    await creation.waitForDisplayed({ reverse: true });

    const event = openEvent("Point budget");
    await event.waitForDisplayed({ timeout: 10000 });
    // Le dialogue refermé reste un instant dans la page, son voile aussi.
    await clickUncovered(event);
    const details = dialog("Point budget");
    await details.waitForDisplayed();
    await expect(details).toHaveText(expect.stringContaining("Salle 2"));
    // Description affichée en texte : la balise reste visible telle quelle.
    await expect(details).toHaveText(expect.stringContaining("<b>Ordre</b> du jour"));
    await expect(details.$("button*=Rejoindre la visio")).toBeDisplayed();

    await details.$("button*=Modifier").click();
    const edit = dialog("Modifier l'événement");
    await edit.waitForDisplayed();
    await edit.$('input[placeholder="Ajouter un titre"]').setValue("Point budget avancé");
    await edit.$('.//label[span[normalize-space()="Libre"]]').click();
    await edit.$("button=Enregistrer").click();
    await edit.waitForDisplayed({ reverse: true });
    await openEvent("Point budget avancé").waitForDisplayed({ timeout: 10000 });
    await expect(event).not.toBeExisting();

    await deleteEvent("Point budget avancé");
  });

  it("crée un événement d'un clic sur un créneau (titre seul, Entrée)", async () => {
    // Toujours la semaine suivante : le mercredi, vers midi.
    await expect(todayHeader()).not.toBeExisting();
    await quickCreate(slot(2), "Café");
    await deleteEvent("Café");
  });

  it("cherche un événement dans la barre et ouvre son jour d'un clic", async () => {
    // Un événement de la semaine suivante (le jeudi).
    await expect(todayHeader()).not.toBeExisting();
    await quickCreate(slot(3), "Dentiste Dupont");

    // Champ visible dans la barre : accents et casse indifférents,
    // début de mot suffisant.
    const field = toolbar().$('input[aria-label="Rechercher dans l\'agenda"]');
    await field.click();
    await field.setValue("DENT");
    const results = $('section[aria-label="Événements trouvés"]');
    const found = results.$('button[aria-label^="Dentiste Dupont, "]');
    await found.waitForDisplayed({ timeout: 10000 });
    await expect(found.$('.//*[normalize-space()="Sur cet ordinateur"]')).toBeExisting();
    await field.setValue("introuvable");
    await expect($("p=Aucun événement trouvé.")).toBeDisplayed();
    // « Échap » referme la recherche, la semaine revient.
    await browser.keys("Escape");
    await waitFor(async () => (await dayColumns()).length === 7, "recherche refermée");

    // « / » place le curseur dans le champ ; un clic ouvre le jour, même
    // depuis une autre semaine.
    await toolbar().$('button[aria-label="Semaine précédente"]').click();
    await todayHeader().waitForDisplayed();
    await browser.keys("/");
    await browser.keys(["d", "e", "n", "t"]);
    await found.waitForDisplayed({ timeout: 10000 });
    await found.click();
    await waitFor(async () => (await dayColumns()).length === 1, "jour de l'événement ouvert");
    await expect($('//button[@aria-pressed="true"][normalize-space()="Jour"]')).toBeDisplayed();
    await expect(results).not.toBeExisting();
    await openEvent("Dentiste Dupont").waitForDisplayed({ timeout: 10000 });
    await deleteEvent("Dentiste Dupont");
    await button("Semaine").click();
    await button("Aujourd'hui").click();
    await todayHeader().waitForDisplayed();
  });

  it("crée un événement répété, modifie « cet événement », supprime « les suivants »", async () => {
    const occurrence = openEvent("Réunion quotidienne");
    const exception = openEvent("Réunion déplacée");
    /** Dialogue de portée ouvert par-dessus la fiche ou le dialogue. */
    const scope = (name) => dialog(name);

    // Le premier jour de la série : demain (vue jour, 9 h).
    await button("Jour").click();
    await waitFor(async () => (await dayColumns()).length === 1, "un seul jour affiché");
    await button("Aujourd'hui").click();
    await button("Jour suivant").click();
    await waitFor(async () => !(await todayHeader().isExisting()), "demain affiché");
    await $("nav").$("button*=Nouvel événement").click();
    const creation = dialog("Nouvel événement");
    await creation.waitForDisplayed();
    await creation.$('input[placeholder="Ajouter un titre"]').setValue("Réunion quotidienne");
    await creation
      .$('//label[span[normalize-space()="Répéter"]]//select')
      .selectByVisibleText("Chaque jour");
    await creation.$("button=Enregistrer").click();
    await creation.waitForDisplayed({ reverse: true });
    await occurrence.waitForDisplayed({ timeout: 10000 });

    // Le lendemain : la deuxième occurrence, modifiée seule.
    await button("Jour suivant").click();
    await occurrence.waitForDisplayed({ timeout: 10000 });
    await occurrence.click();
    const details = dialog("Réunion quotidienne");
    await details.waitForDisplayed();
    await expect(details).toHaveText(expect.stringContaining("Chaque jour"));
    await details.$("button*=Modifier").click();
    const edit = dialog("Modifier l'événement");
    await edit.waitForDisplayed();
    await edit.$('input[placeholder="Ajouter un titre"]').setValue("Réunion déplacée");
    await edit.$("button=Enregistrer").click();
    const editScope = scope("Modifier un événement répété");
    await editScope.waitForDisplayed();
    await expect(editScope.$('input[value="this"]')).toBeSelected();
    await editScope.$("button=Enregistrer").click();
    await exception.waitForDisplayed({ timeout: 10000 });
    await expect(occurrence).not.toBeExisting();

    // Le surlendemain : supprimer celui-ci et les suivants.
    await button("Jour suivant").click();
    await occurrence.waitForDisplayed({ timeout: 10000 });
    await occurrence.click();
    const third = dialog("Réunion quotidienne");
    await third.waitForDisplayed();
    await third.$("button*=Supprimer").click();
    const deleteScope = scope("Supprimer un événement répété");
    await deleteScope.waitForDisplayed();
    await deleteScope
      .$('.//label[span[normalize-space()="Cet événement et les suivants"]]')
      .click();
    await deleteScope.$("button=Supprimer").click();
    await occurrence.waitForExist({ reverse: true, timeout: 10000 });
    const deleted = await title();
    await button("Jour suivant").click();
    await waitFor(async () => (await title()) !== deleted, "jour suivant affiché");
    await expect(occurrence).not.toBeExisting();

    // L'exception de la veille reste ; puis toute la série disparaît.
    await button("Jour précédent").click();
    await button("Jour précédent").click();
    await exception.waitForDisplayed({ timeout: 10000 });
    await button("Jour précédent").click();
    await occurrence.waitForDisplayed({ timeout: 10000 });
    await occurrence.click();
    const first = dialog("Réunion quotidienne");
    await first.waitForDisplayed();
    await first.$("button*=Supprimer").click();
    const allScope = scope("Supprimer un événement répété");
    await allScope.waitForDisplayed();
    await allScope.$('.//label[span[normalize-space()="Tous les événements"]]').click();
    await allScope.$("button=Supprimer").click();
    await occurrence.waitForExist({ reverse: true, timeout: 10000 });
    await button("Jour suivant").click();
    await waitFor(async () => !(await exception.isExisting()), "exception supprimée");
    await button("Semaine").click();
    await button("Aujourd'hui").click();
    await todayHeader().waitForDisplayed();
  });

  it("ajoute un rappel à un événement, le voit sur la fiche, ouvre les rappels", async () => {
    // La semaine suivante : l'événement naît le lundi à 9 h.
    await button("Semaine suivante").click();
    await waitFor(async () => !(await todayHeader().isExisting()), "semaine suivante");
    await $("nav").$("button*=Nouvel événement").click();
    const creation = dialog("Nouvel événement");
    await creation.waitForDisplayed();
    await creation.$('input[placeholder="Ajouter un titre"]').setValue("Kiné");
    // Rappel par défaut des réglages, puis un second ajouté à la souris.
    const first = creation.$('select[aria-label="Rappel 1"]');
    await expect(first).toHaveValue("r:-600:0");
    await creation.$("button*=Ajouter un rappel").click();
    const second = creation.$('select[aria-label="Rappel 2"]');
    await second.waitForDisplayed();
    await second.selectByVisibleText("1 jour avant");
    await creation.$("button=Enregistrer").click();
    await creation.waitForDisplayed({ reverse: true });

    const event = openEvent("Kiné");
    await event.waitForDisplayed({ timeout: 10000 });
    await event.click();
    const details = dialog("Kiné");
    await details.waitForDisplayed();
    await expect(details).toHaveText(
      expect.stringContaining("Rappels : 10 minutes avant, 1 jour avant"),
    );
    // Retirer un rappel depuis la modification.
    await details.$("button*=Modifier").click();
    const edit = dialog("Modifier l'événement");
    await edit.waitForDisplayed();
    await edit.$$('button[aria-label="Retirer ce rappel"]')[1].click();
    await edit.$("button=Enregistrer").click();
    await edit.waitForDisplayed({ reverse: true });
    await event.click();
    await expect(dialog("Kiné")).toHaveText(expect.stringContaining("Rappels : 10 minutes avant"));
    await expect(dialog("Kiné")).not.toHaveText(expect.stringContaining("1 jour avant"));
    await browser.keys("Escape");
    await dialog("Kiné").waitForDisplayed({ reverse: true });
    await deleteEvent("Kiné");

    // Bouton « Rappels » de la barre : le panneau des rappels, vide ici.
    await toolbar().$("button*=Rappels").click();
    const panel = dialog("Rappels");
    await panel.waitForDisplayed();
    await expect(panel).toHaveText(expect.stringContaining("Aucun rappel en attente."));
    await panel.$("button=Fermer").click();
    await panel.waitForDisplayed({ reverse: true });
    await button("Aujourd'hui").click();
  });

  it("glisse un événement une heure plus tard, tire son bord bas, Échap annule", async () => {
    const event = () => openEvent("Rendez-vous glissé");
    /** Début et fin affichés par l'événement, en minutes depuis minuit. */
    const range = async () => {
      const label = (await event().getAttribute("aria-label")) ?? "";
      const [, h1, m1, h2, m2] = /(\d{1,2}):(\d{2}) – (\d{1,2}):(\d{2})/.exec(label) ?? [];
      return [Number(h1) * 60 + Number(m1), Number(h2) * 60 + Number(m2)];
    };
    const mouse = () =>
      browser.action("pointer", { id: "souris", parameters: { pointerType: "mouse" } });

    // Un jour qui n'est pas aujourd'hui : la grille s'ouvre le matin.
    await button("Jour").click();
    await waitFor(async () => (await dayColumns()).length === 1, "un seul jour affiché");
    await button("Aujourd'hui").click();
    await button("Jour suivant").click();
    await waitFor(async () => !(await todayHeader().isExisting()), "demain affiché");
    await quickCreate(slot(0), "Rendez-vous glissé");
    const [start, end] = await range();
    const hour = (await (await dayColumns())[0].getSize("height")) / 24;

    // Glissé de deux heures, puis Échap avant de relâcher : rien ne change.
    await mouse()
      .move({ origin: event() })
      .down({ button: 0 })
      .move({ origin: event(), y: Math.round(hour), duration: 100 })
      .move({ origin: event(), y: Math.round(hour * 2), duration: 200 })
      .perform(true);
    await $(".drag-ghost").waitForDisplayed({ timeout: 10000 });
    await browser.keys("Escape");
    await expect($(".drag-ghost")).not.toBeExisting();
    await mouse().up({ button: 0 }).perform();
    expect(await range()).toEqual([start, end]);

    // Glissé d'une heure et relâché : déplacé, durée gardée.
    await mouse()
      .move({ origin: event() })
      .down({ button: 0 })
      .move({ origin: event(), y: Math.round(hour / 2), duration: 100 })
      .move({ origin: event(), y: Math.round(hour), duration: 200 })
      .up({ button: 0 })
      .perform();
    await waitFor(async () => (await range())[0] === start + 60, "événement déplacé");
    expect(await range()).toEqual([start + 60, end + 60]);

    // Bord bas tiré d'une heure : la fin change, le début reste.
    const handle = event().parentElement().$(".resize-handle");
    await event().moveTo();
    await mouse()
      .move({ origin: handle })
      .down({ button: 0 })
      .move({ origin: handle, y: Math.round(hour / 2), duration: 100 })
      .move({ origin: handle, y: Math.round(hour), duration: 200 })
      .up({ button: 0 })
      .perform();
    await waitFor(async () => (await range())[1] === end + 120, "événement allongé");
    expect(await range()).toEqual([start + 60, end + 120]);

    // Un simple clic ouvre toujours la fiche.
    await deleteEvent("Rendez-vous glissé");
    await button("Aujourd'hui").click();
  });

  it("raccourcis en accélérateurs, puis retour au courrier", async () => {
    // Vue jour affichée ; focus sur un bouton de la barre (pas un champ).
    await waitFor(async () => (await dayColumns()).length === 1, "vue jour affichée");
    await browser.keys("2");
    await waitFor(async () => (await dayColumns()).length === 7, "semaine par le raccourci 2");
    await browser.keys(["Control", "1"]);
    await waitFor(async () => !(await toolbar().isExisting()), "courrier affiché");
    await $("nav").$("button=Agenda").click();
    await toolbar().waitForDisplayed();
    await $("nav").$("button=Courrier").click();
    await waitFor(async () => !(await toolbar().isExisting()), "courrier affiché à la souris");
    await expect($("nav").$("button*=Boîte de réception unifiée")).toBeDisplayed();
  });

  it("crée un événement depuis un mail (« Plus… »), puis rouvre le mail", async () => {
    await $("nav").$("button*=Boîte de réception unifiée").click();
    const row = $(`span=Re: TR: ${LUNCH}`);
    await row.waitForDisplayed({ timeout: 90000 });
    await row.click();
    const reader = $('article[aria-label="Conversation"]');
    await expect(reader.$(`h1=Re: TR: ${LUNCH}`)).toBeDisplayed({ wait: 30000 });
    // Le corps du mail est affiché dans son cadre isolé.
    const frame = await reader.$('iframe[title="Contenu du message"]');
    await frame.waitForDisplayed({ timeout: 30000 });
    // Référence d'élément W3C (WebKitWebDriver refuse l'objet WebdriverIO).
    await browser.switchToFrame({ "element-6066-11e4-a52e-4f735466cecf": frame.elementId });
    await expect($("body")).toHaveText(expect.stringContaining("jeudi midi"), { wait: 30000 });
    await browser.switchToParentFrame();

    await barAction(reader.$('[role="toolbar"]'), "Créer un événement");
    const creation = dialog("Nouvel événement");
    await creation.waitForDisplayed({ timeout: 10000 });
    await expect(toolbar()).toBeDisplayed();
    // Titre : le sujet sans « Re : » ni « TR : » ; description : la citation.
    await expect(creation.$('input[placeholder="Ajouter un titre"]')).toHaveValue(LUNCH);
    const description = creation.$('//label[span[normalize-space()="Description"]]//textarea');
    await expect(description).toHaveValue(expect.stringContaining("Inès Moreau"));
    await expect(description).toHaveValue(
      expect.stringContaining("> On se retrouve jeudi midi à la cantine ?"),
    );
    // Créé aujourd'hui : sans rappel, pour qu'aucun ne sonne pendant le
    // scénario (voir en tête).
    await creation.$('button[aria-label="Retirer ce rappel"]').click();
    await expect(creation.$('button[aria-label="Retirer ce rappel"]')).not.toBeExisting();
    await creation.$("button=Enregistrer").click();
    await creation.waitForDisplayed({ reverse: true });

    const event = openEvent(LUNCH);
    await event.waitForDisplayed({ timeout: 10000 });
    await event.click();
    const details = dialog(LUNCH);
    await details.waitForDisplayed();
    await details.$("button=Ouvrir le mail d'origine").click();
    await details.waitForDisplayed({ reverse: true });
    await waitFor(async () => !(await toolbar().isExisting()), "courrier affiché");
    await expect(reader.$(`h1=Re: TR: ${LUNCH}`)).toBeDisplayed({ wait: 30000 });

    // La même commande au clic droit sur la conversation ; Annuler ne crée
    // rien.
    await openContextMenu($(`//*[@role="option"][.//*[normalize-space()="Re: TR: ${LUNCH}"]]`));
    await $(
      `//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="Créer un événement"]]`,
    ).click();
    const again = dialog("Nouvel événement");
    await again.waitForDisplayed({ timeout: 10000 });
    await expect(again.$('input[placeholder="Ajouter un titre"]')).toHaveValue(LUNCH);
    await again.$("button=Annuler").click();
    await again.waitForDisplayed({ reverse: true });
    await expect(
      $$(`button[aria-label^="Ouvrir l'événement : ${LUNCH}, "]`),
    ).toBeElementsArrayOfSize(1);

    // Nettoyage : l'événement créé est supprimé.
    await deleteEvent(LUNCH);
    await $("nav").$("button=Courrier").click();
  });
});
