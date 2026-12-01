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
import { $, $$, browser, expect } from "@wdio/globals";
import {
  address,
  addTestAccount,
  appendMessages,
  barAction,
  openContextMenu,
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

const toolbar = () => $('[role="toolbar"][aria-label="Navigation dans l\'agenda"]');
const title = () => toolbar().$("h1");
const dayColumns = () => $$('ul[aria-label^="Événements du "]');
const todayHeader = () => $('main [aria-current="date"]');
const monthDays = () => $$('main button[aria-label^="Ouvrir le "]');

async function waitFor(check, message, timeout = 20000) {
  await browser.waitUntil(check, { timeout, interval: 300, timeoutMsg: message });
}

describe("agenda", () => {
  before(async () => {
    await appendMessages([lunchMail]);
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

  it("crée, masque, renomme puis supprime un agenda, à la souris", async () => {
    await button("Nouvel agenda").click();
    const dialog = $('[role="dialog"]');
    await dialog.waitForDisplayed();
    await dialog.$("//label[span='Nom']//input").setValue("Sport");
    await dialog
      .$("//label[span='Rattaché à']//select")
      .selectByVisibleText("norelly@norelly.test");
    await dialog.$('input[type="radio"][aria-label="Vert"]').click();
    await dialog.$("button=Créer l'agenda").click();
    await dialog.waitForDisplayed({ reverse: true });
    const sport = $('nav input[type="checkbox"][aria-label="Afficher « Sport »"]');
    await sport.waitForDisplayed();
    await expect(sport).toBeSelected();
    // Rangé sous le compte : après l'en-tête de l'adresse.
    const owner = await sport.$("./ancestor::ul/preceding-sibling::h3[1]").getText();
    expect(owner).toBe("norelly@norelly.test");

    // Masquer puis réafficher.
    await sport.click();
    await waitFor(async () => !(await sport.isSelected()), "agenda masqué");
    await sport.click();
    await waitFor(async () => sport.isSelected(), "agenda réaffiché");

    // Renommer par son menu « ⋯ ».
    await button("Actions de l'agenda « Sport »").click();
    await $('[role="menuitem"]*=Renommer').click();
    await dialog.waitForDisplayed();
    await dialog.$("//label[span='Nom']//input").setValue("Course à pied");
    await dialog.$("button=Enregistrer").click();
    await dialog.waitForDisplayed({ reverse: true });
    const renamed = $('nav input[aria-label="Afficher « Course à pied »"]');
    await renamed.waitForDisplayed();

    // Un agenda principal ne propose pas « Supprimer ».
    await button("Actions de l'agenda « Sur cet ordinateur »").click();
    await $('[role="menuitem"]*=Renommer').waitForDisplayed();
    await expect($('[role="menuitem"]*=Supprimer')).not.toBeExisting();
    await browser.keys("Escape");

    // Supprimer : la confirmation dit combien d'événements disparaissent.
    await button("Actions de l'agenda « Course à pied »").click();
    await $('[role="menuitem"]*=Supprimer').click();
    await dialog.waitForDisplayed();
    await waitFor(
      async () => (await dialog.getText()).includes("Cet agenda ne contient aucun événement."),
      "nombre d'événements affiché",
    );
    await dialog.$("button=Supprimer l'agenda").click();
    await dialog.waitForDisplayed({ reverse: true });
    await waitFor(async () => !(await renamed.isExisting()), "agenda supprimé");
  });

  it("vue mois : six semaines, un jour s'ouvre d'un clic", async () => {
    await button("Mois").click();
    await waitFor(async () => (await monthDays()).length === 42, "six semaines affichées");
    await expect($('//button[@aria-pressed="true"][normalize-space()="Mois"]')).toBeDisplayed();
    const month = await title().getText();
    await toolbar().$('button[aria-label="Mois suivant"]').click();
    await waitFor(async () => (await title().getText()) !== month, "mois suivant");
    await button("Aujourd'hui").click();
    await waitFor(async () => (await title().getText()) === month, "retour au mois en cours");
    // Le numéro d'aujourd'hui ouvre ce jour dans la vue jour.
    await $('main button[aria-current="date"]').click();
    await waitFor(async () => (await dayColumns()).length === 1, "jour ouvert depuis le mois");
    await expect($('//button[@aria-pressed="true"][normalize-space()="Jour"]')).toBeDisplayed();
  });

  it("planning : prochains événements, puis raccourcis 3 et 4", async () => {
    await button("Planning").click();
    await waitFor(
      async () => (await title().getText()).startsWith("À partir du "),
      "planning affiché",
    );
    await expect($("p=Aucun événement à venir.")).toBeDisplayed();
    await browser.keys("3");
    await waitFor(async () => (await monthDays()).length === 42, "mois par le raccourci 3");
    await browser.keys("4");
    await waitFor(
      async () => (await title().getText()).startsWith("À partir du "),
      "planning par le raccourci 4",
    );
    // La vue choisie est retenue en revenant à l'agenda.
    await $("nav").$("button=Courrier").click();
    await waitFor(async () => !(await toolbar().isExisting()), "courrier affiché");
    await $("nav").$("button=Agenda").click();
    await waitFor(
      async () => (await title().getText()).startsWith("À partir du "),
      "planning retenu",
    );
  });

  it("crée un événement par « Nouvel événement », l'ouvre, le modifie, le supprime", async () => {
    // La grille des heures (le planning est retenu par le test précédent).
    await button("Semaine").click();
    await waitFor(async () => (await dayColumns()).length === 7, "semaine affichée");
    await $("nav").$("button*=Nouvel événement").click();
    const dialog = $('[role="dialog"]');
    await dialog.waitForDisplayed();
    await expect(dialog).toHaveText(expect.stringContaining("Nouvel événement"));
    await dialog.$('input[placeholder="Ajouter un titre"]').setValue("Point budget");
    await dialog.$('//label[span[normalize-space()="Lieu"]]//input').setValue("Salle 2");
    await dialog
      .$('//label[span[normalize-space()="Lien de visio"]]//input')
      .setValue("https://visio.norelly.test/budget");
    await dialog
      .$('//label[span[normalize-space()="Description"]]//textarea')
      .setValue("<b>Ordre</b> du jour");
    await dialog.$("button=Enregistrer").click();
    await dialog.waitForDisplayed({ reverse: true });

    const event = $('button[aria-label^="Ouvrir l\'événement : Point budget"]');
    await event.waitForDisplayed({ timeout: 10000 });
    await event.click();
    const details = $('[role="dialog"]');
    await details.waitForDisplayed();
    await expect(details).toHaveText(expect.stringContaining("Salle 2"));
    // Description affichée en texte : la balise reste visible telle quelle.
    await expect(details).toHaveText(expect.stringContaining("<b>Ordre</b> du jour"));
    await expect(details.$("button*=Rejoindre la visio")).toBeDisplayed();

    await details.$("button*=Modifier").click();
    const edit = $('[role="dialog"]');
    await expect(edit).toHaveText(expect.stringContaining("Modifier l'événement"));
    await edit.$('input[placeholder="Ajouter un titre"]').setValue("Point budget avancé");
    await edit.$("label*=Libre").click();
    await edit.$("button=Enregistrer").click();
    const moved = $('button[aria-label^="Ouvrir l\'événement : Point budget avancé"]');
    await moved.waitForDisplayed({ timeout: 10000 });

    await moved.click();
    await $('[role="dialog"]').$("button*=Supprimer").click();
    await $('[role="dialog"]').$("button=Oui, supprimer").click();
    await moved.waitForExist({ reverse: true, timeout: 10000 });
  });

  it("crée un événement d'un clic sur un créneau (titre seul, Entrée)", async () => {
    const slot = $('button[aria-label^="Créer un événement le "]');
    await slot.click();
    const quick = $('[role="dialog"]');
    await quick.waitForDisplayed();
    await quick.$('input[placeholder="Ajouter un titre"]').setValue("Café");
    await browser.keys("Enter");
    const event = $('button[aria-label^="Ouvrir l\'événement : Café"]');
    await event.waitForDisplayed({ timeout: 10000 });
    await event.click();
    await $('[role="dialog"]').$("button*=Supprimer").click();
    await $('[role="dialog"]').$("button=Oui, supprimer").click();
    await event.waitForExist({ reverse: true, timeout: 10000 });
  });

  it("cherche un événement dans la barre et ouvre son jour d'un clic", async () => {
    await button("Semaine").click();
    await waitFor(async () => (await dayColumns()).length === 7, "semaine affichée");
    await $('button[aria-label^="Créer un événement le "]').click();
    const quick = $('[role="dialog"]');
    await quick.waitForDisplayed();
    await quick.$('input[placeholder="Ajouter un titre"]').setValue("Dentiste Dupont");
    await browser.keys("Enter");
    const event = $('button[aria-label^="Ouvrir l\'événement : Dentiste Dupont"]');
    await event.waitForDisplayed({ timeout: 10000 });

    // Champ visible dans la barre : accents et casse indifférents,
    // début de mot suffisant.
    const field = toolbar().$('input[aria-label="Rechercher dans l\'agenda"]');
    await field.click();
    await field.setValue("DENT");
    const results = $('section[aria-label="Événements trouvés"]');
    const found = results.$('button[aria-label^="Dentiste Dupont, "]');
    await found.waitForDisplayed({ timeout: 10000 });
    await expect(results).toHaveText(expect.stringContaining("Sur cet ordinateur"));
    await field.setValue("introuvable");
    await expect($("p=Aucun événement trouvé.")).toBeDisplayed();
    // « Échap » referme la recherche, la semaine revient.
    await browser.keys("Escape");
    await waitFor(async () => (await dayColumns()).length === 7, "recherche refermée");

    // « / » place le curseur dans le champ ; un clic ouvre le jour.
    await toolbar().$('button[aria-label="Semaine suivante"]').click();
    await browser.keys("/");
    await browser.keys(["d", "e", "n", "t"]);
    await found.waitForDisplayed({ timeout: 10000 });
    await found.click();
    await waitFor(async () => (await dayColumns()).length === 1, "jour de l'événement ouvert");
    await expect($('//button[@aria-pressed="true"][normalize-space()="Jour"]')).toBeDisplayed();
    await expect(results).not.toBeExisting();
    await event.waitForDisplayed({ timeout: 10000 });
    await event.click();
    await $('[role="dialog"]').$("button*=Supprimer").click();
    await $('[role="dialog"]').$("button=Oui, supprimer").click();
    await event.waitForExist({ reverse: true, timeout: 10000 });
  });

  it("crée un événement répété, modifie « cet événement », supprime « les suivants »", async () => {
    const occurrence = $('button[aria-label^="Ouvrir l\'événement : Réunion quotidienne"]');
    const exception = $('button[aria-label^="Ouvrir l\'événement : Réunion déplacée"]');
    /** Dialogue de portée ouvert par-dessus la fiche ou le dialogue. */
    const scope = (title) => $(`//*[@role="dialog"][.//*[normalize-space()="${title}"]]`);

    await button("Jour").click();
    await waitFor(async () => (await dayColumns()).length === 1, "un seul jour affiché");
    // Le nouvel événement est créé aujourd'hui.
    await button("Aujourd'hui").click();
    await $("nav").$("button*=Nouvel événement").click();
    const dialog = $('[role="dialog"]');
    await dialog.waitForDisplayed();
    await dialog.$('input[placeholder="Ajouter un titre"]').setValue("Réunion quotidienne");
    await dialog
      .$('//label[span[normalize-space()="Répéter"]]//select')
      .selectByVisibleText("Chaque jour");
    await dialog.$("button=Enregistrer").click();
    await dialog.waitForDisplayed({ reverse: true });
    await occurrence.waitForDisplayed({ timeout: 10000 });

    // Le lendemain : la deuxième occurrence, modifiée seule.
    await button("Jour suivant").click();
    await occurrence.waitForDisplayed({ timeout: 10000 });
    await occurrence.click();
    const details = $('[role="dialog"]');
    await details.waitForDisplayed();
    await expect(details).toHaveText(expect.stringContaining("Chaque jour"));
    await details.$("button*=Modifier").click();
    const edit = $('[role="dialog"]');
    await expect(edit).toHaveText(expect.stringContaining("Modifier l'événement"));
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
    await $('[role="dialog"]').$("button*=Supprimer").click();
    const deleteScope = scope("Supprimer un événement répété");
    await deleteScope.waitForDisplayed();
    await deleteScope.$("label*=Cet événement et les suivants").click();
    await deleteScope.$("button=Supprimer").click();
    await occurrence.waitForExist({ reverse: true, timeout: 10000 });
    await button("Jour suivant").click();
    await expect(occurrence).not.toBeExisting();

    // L'exception de la veille reste ; puis toute la série disparaît.
    await button("Jour précédent").click();
    await button("Jour précédent").click();
    await exception.waitForDisplayed({ timeout: 10000 });
    await button("Aujourd'hui").click();
    await occurrence.waitForDisplayed({ timeout: 10000 });
    await occurrence.click();
    await $('[role="dialog"]').$("button*=Supprimer").click();
    const allScope = scope("Supprimer un événement répété");
    await allScope.waitForDisplayed();
    await allScope.$("label*=Tous les événements").click();
    await allScope.$("button=Supprimer").click();
    await occurrence.waitForExist({ reverse: true, timeout: 10000 });
    await button("Jour suivant").click();
    await expect(exception).not.toBeExisting();
    await button("Semaine").click();
  });

  it("ajoute un rappel à un événement, le voit sur la fiche, ouvre les rappels", async () => {
    await $("nav").$("button*=Nouvel événement").click();
    const dialog = $('[role="dialog"]');
    await dialog.waitForDisplayed();
    await dialog.$('input[placeholder="Ajouter un titre"]').setValue("Kiné");
    // Rappel par défaut des réglages, puis un second ajouté à la souris.
    const first = dialog.$('select[aria-label="Rappel 1"]');
    await expect(first).toHaveValue("r:-600:0");
    await dialog.$("button*=Ajouter un rappel").click();
    const second = dialog.$('select[aria-label="Rappel 2"]');
    await second.waitForDisplayed();
    await second.selectByVisibleText("1 jour avant");
    await dialog.$("button=Enregistrer").click();
    await dialog.waitForDisplayed({ reverse: true });

    const event = $('button[aria-label^="Ouvrir l\'événement : Kiné"]');
    await event.waitForDisplayed({ timeout: 10000 });
    await event.click();
    const details = $('[role="dialog"]');
    await details.waitForDisplayed();
    await expect(details).toHaveText(
      expect.stringContaining("Rappels : 10 minutes avant, 1 jour avant"),
    );
    // Retirer un rappel depuis la modification.
    await details.$("button*=Modifier").click();
    const edit = $('[role="dialog"]');
    await edit.$$('button[aria-label="Retirer ce rappel"]')[1].click();
    await edit.$("button=Enregistrer").click();
    await edit.waitForDisplayed({ reverse: true });
    await event.click();
    await expect($('[role="dialog"]')).toHaveText(
      expect.stringContaining("Rappels : 10 minutes avant"),
    );
    await $('[role="dialog"]').$("button*=Supprimer").click();
    await $('[role="dialog"]').$("button=Oui, supprimer").click();
    await event.waitForExist({ reverse: true, timeout: 10000 });

    // Bouton « Rappels » de la barre : le panneau des rappels, vide ici.
    await toolbar().$("button*=Rappels").click();
    const panel = $('[role="dialog"]');
    await panel.waitForDisplayed();
    await expect(panel).toHaveText(expect.stringContaining("Aucun rappel en attente."));
    await panel.$("button=Fermer").click();
    await panel.waitForDisplayed({ reverse: true });
  });

  it("glisse un événement une heure plus tard, tire son bord bas, Échap annule", async () => {
    const event = () => $('button[aria-label^="Ouvrir l\'événement : Rendez-vous glissé"]');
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
    await $('button[aria-label^="Créer un événement le "]').click();
    const quick = $('[role="dialog"]');
    await quick.waitForDisplayed();
    await quick.$('input[placeholder="Ajouter un titre"]').setValue("Rendez-vous glissé");
    await browser.keys("Enter");
    await event().waitForDisplayed({ timeout: 10000 });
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
    await event().click();
    await $('[role="dialog"]').$("button*=Supprimer").click();
    await $('[role="dialog"]').$("button=Oui, supprimer").click();
    await event().waitForExist({ reverse: true, timeout: 10000 });
    await button("Semaine").click();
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

  it("crée un événement depuis un mail (« Plus… »), puis rouvre le mail", async () => {
    await $("nav").$("button*=Boîte de réception unifiée").click();
    const row = $(`span=Re: TR: ${LUNCH}`);
    await row.waitForDisplayed({ timeout: 90000 });
    await row.click();
    const reader = $('article[aria-label="Conversation"]');
    await expect(reader.$(`h1=Re: TR: ${LUNCH}`)).toBeDisplayed({ wait: 30000 });
    await expect(reader).toHaveText(expect.stringContaining("jeudi midi"), { wait: 30000 });

    await barAction(reader.$('[role="toolbar"]'), "Créer un événement");
    const dialog = $('[role="dialog"]');
    await dialog.waitForDisplayed({ timeout: 10000 });
    await expect(toolbar()).toBeDisplayed();
    // Titre : le sujet sans « Re : » ni « TR : » ; description : la citation.
    await expect(dialog.$('input[placeholder="Ajouter un titre"]')).toHaveValue(LUNCH);
    const description = dialog.$('//label[span[normalize-space()="Description"]]//textarea');
    await expect(description).toHaveValue(expect.stringContaining("Inès Moreau"));
    await expect(description).toHaveValue(
      expect.stringContaining("> On se retrouve jeudi midi à la cantine ?"),
    );
    await dialog.$("button=Enregistrer").click();
    await dialog.waitForDisplayed({ reverse: true });

    const event = $(`button[aria-label^="Ouvrir l'événement : ${LUNCH}"]`);
    await event.waitForDisplayed({ timeout: 10000 });
    await event.click();
    const details = $('[role="dialog"]');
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
    const again = $('[role="dialog"]');
    await again.waitForDisplayed({ timeout: 10000 });
    await expect(again.$('input[placeholder="Ajouter un titre"]')).toHaveValue(LUNCH);
    await again.$("button=Annuler").click();
    await again.waitForDisplayed({ reverse: true });

    // Nettoyage : l'événement créé est supprimé.
    await event.click();
    await $('[role="dialog"]').$("button*=Supprimer").click();
    await $('[role="dialog"]').$("button=Oui, supprimer").click();
    await event.waitForExist({ reverse: true, timeout: 10000 });
    await $("nav").$("button=Courrier").click();
  });
});
