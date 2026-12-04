// Disponibilités d'une réunion, de bout en bout, à la souris (locale fr
// imposée) :
// - « Nouvel événement », un invité saisi dans « Participants » : le
//   bouton « Trouver un créneau » apparaît ; un clic montre le bandeau du
//   jour (« Vous », puis l'invité), l'avis sur la provenance (agenda en
//   ligne du compte de test non relié : disponibilités de l'invité
//   inconnues) et les créneaux libres proposés ;
// - un clic sur un créneau proposé règle l'heure de début de la réunion ;
// - « Envoyer mes disponibilités… », dans « Plus… » sous la liste des
//   agendas, ouvre un
//   nouveau message « Mes disponibilités » prérempli de ses moments
//   libres.
//
// Les créneaux sont cherchés sur les sept jours qui suivent le début de la
// réunion (aujourd'hui) : ils contiennent toujours des jours ouvrés libres.
import { $, browser, expect } from "@wdio/globals";
import { addTestAccount, calendarListAction, clickUncovered, resetToMail } from "./helpers.mjs";

const GUEST = "invite.dispo@norelly.test";

const button = (name) =>
  $(
    `//button[@aria-label="${name}" or normalize-space()="${name}"][not(ancestor::*[@aria-hidden="true"])]`,
  );

/** Dialogue ouvert titré `name` (un dialogue qui se referme reste un
 * instant dans la page, `data-state="closed"`). */
const dialog = (name) =>
  $(`//*[@role="dialog"][@data-state="open"][.//*[@role="heading"][normalize-space()="${name}"]]`);

after(resetToMail);

describe("disponibilités d'une réunion", () => {
  before(async () => {
    await addTestAccount();
    await $("nav").$("button=Agenda").click();
    await $('nav input[aria-label="Afficher « Sur cet ordinateur »"]').waitForDisplayed({
      timeout: 15000,
    });
  });

  it("trouve un créneau libre et le choisit", async () => {
    await button("Nouvel événement").click();
    const creation = dialog("Nouvel événement");
    await creation.waitForDisplayed();
    await creation.$('input[placeholder="Ajouter un titre"]').setValue("Point dispo e2e");
    await expect(creation.$("button=Trouver un créneau")).not.toBeExisting();

    await creation.$('input[aria-label="Participants"]').setValue(GUEST);
    await browser.keys("Enter");
    await expect(creation).toHaveText(expect.stringContaining(GUEST));

    await clickUncovered(creation.$("button*=Trouver un créneau"));
    const panel = creation.$('section[aria-label^="Disponibilités le"]');
    await panel.waitForDisplayed({ timeout: 15000 });
    await expect(panel.$("span=Vous")).toBeDisplayed();
    await expect(panel).toHaveText(expect.stringContaining("inconnues"));
    await expect(panel).toHaveText(
      expect.stringContaining("L'agenda en ligne de ce compte n'est pas relié"),
    );
    await expect(panel).toHaveText(expect.stringContaining("Créneaux libres proposés"));

    // Plusieurs créneaux sont proposés : le premier est choisi.
    const suggestion = panel.$(".suggestions li:first-child button");
    await suggestion.waitForDisplayed({ timeout: 15000 });
    // Libellé « jour, H:MM – H:MM » : le créneau commence à l'heure ou à la
    // demie ; le champ d'heure l'affiche sur deux chiffres.
    const label = await suggestion.getText();
    const slotStart = /, (\d{1,2}:(?:00|30)) –/.exec(label)?.[1]?.padStart(5, "0");
    expect(slotStart).toBeDefined();
    const startTime = creation.$('input[aria-label="Heure de début"]');
    const before = await startTime.getValue();
    await suggestion.click();
    await browser.waitUntil(async () => (await startTime.getValue()) === slotStart, {
      timeout: 5000,
      timeoutMsg: `heure de début réglée sur le créneau « ${label} » (avant : ${before})`,
    });

    await browser.keys("Escape");
    await creation.waitForDisplayed({ reverse: true });
  });

  it("« Envoyer mes disponibilités… » ouvre un message prérempli", async () => {
    await calendarListAction("Envoyer mes disponibilités…");
    const compose = $('[role="dialog"]');
    await compose.waitForDisplayed({ timeout: 20000 });
    await expect(compose.$("#compose-subject")).toHaveValue("Mes disponibilités");
    const body = compose.$('[aria-label="Corps du message"]');
    await expect(body).toHaveText(
      expect.stringContaining("Voici les moments où je suis disponible"),
    );
    await browser.keys("Escape");
  });
});
