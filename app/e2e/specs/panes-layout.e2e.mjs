// Disposition des panneaux, contre Dovecot :
// - le haut du panneau de gauche (titre, bascule Courrier / Agenda / Tâches,
//   « Nouveau message ») reste visible quand on fait défiler les dossiers ;
// - les actions de survol d'une ligne de la liste restent à l'écart du bord
//   droit, où une barre de défilement superposée au contenu (Linux) les
//   couvrirait.
import { $, browser, expect } from "@wdio/globals";
import {
  addTestAccount,
  address,
  appendMessages,
  expungeMessages,
  removeTestAccount,
} from "./helpers.mjs";

const SUBJECT = "Disposition des panneaux";
/** Distance minimale au bord droit de la liste : largeur d'une barre de
 * défilement superposée de GTK, survolée, avec sa marge. */
const SCROLLBAR = 16;

const message = `From: Chloé <chloe@norelly.test>
To: ${address}
Subject: ${SUBJECT}
Date: Tue, 29 Sep 2026 08:00:00 +0000
Message-ID: <disposition-panneaux@norelly.test>
MIME-Version: 1.0
Content-Type: text/plain; charset=utf-8

Un message pour avoir une ligne à survoler.
`;

describe("disposition des panneaux", () => {
  let size;

  before(async () => {
    size = await browser.getWindowSize();
    await appendMessages([message]);
    await addTestAccount();
  });

  after(async () => {
    await browser.setWindowSize(size.width, size.height);
    await removeTestAccount();
    await expungeMessages("disposition-panneaux");
  });

  it("garde le haut du panneau de gauche visible pendant le défilement", async () => {
    // Fenêtre basse : la liste des comptes et dossiers déborde.
    await browser.setWindowSize(size.width, 480);
    const write = await $("nav").$("button=Nouveau message");
    await write.waitForDisplayed({ timeout: 30000 });

    const state = await browser.execute((button) => {
      const pane = button.closest("nav");
      if (pane === null) return null;
      const scrollable = pane.scrollHeight > pane.clientHeight;
      pane.scrollTop = pane.scrollHeight;
      const scrolled = pane.scrollTop > 0;
      const r = button.getBoundingClientRect();
      const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      const brand = pane.querySelector(".brand")?.getBoundingClientRect();
      return {
        scrollable,
        scrolled,
        visible: top !== null && button.contains(top),
        brandInside: brand !== undefined && brand.top >= pane.getBoundingClientRect().top,
      };
    }, write);

    expect(state).toEqual({ scrollable: true, scrolled: true, visible: true, brandInside: true });
  });

  it("amène un dossier en vue sans le cacher sous le haut ni le pied du panneau", async () => {
    // Fenêtre basse : le défilement est nécessaire.
    await browser.setWindowSize(size.width, 480);
    const write = await $("nav").$("button=Nouveau message");
    await write.waitForDisplayed({ timeout: 30000 });
    const covered = await browser.execute((button) => {
      const pane = button.closest("nav");
      if (pane === null) return ["panneau introuvable"];
      const items = [...pane.querySelectorAll("ul button")];
      const hidden = [];
      // Comme un clic WebDriver ou la touche Tab : l'élément est amené au
      // bord haut, puis au bord bas, du panneau.
      for (const block of ["start", "end"]) {
        for (const item of items) {
          item.scrollIntoView({ block });
          const r = item.getBoundingClientRect();
          const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
          if (top === null || !item.contains(top)) hidden.push(`${block} : ${item.textContent}`);
        }
      }
      return hidden;
    }, write);
    expect(covered).toEqual([]);
  });

  it("laisse la place de la barre de défilement à droite des actions de survol", async () => {
    await browser.setWindowSize(size.width, size.height);
    const row = $(`//*[@role="option"][.//span[normalize-space()="${SUBJECT}"]]`);
    await row.waitForDisplayed({ timeout: 90000 });
    await row.moveTo();
    const actions = await row.$(".row-actions");
    await actions.waitForDisplayed({ timeout: 10000 });

    const gap = await browser.execute((el) => {
      const list = el.closest('[role="listbox"]');
      if (list === null) return -1;
      return list.getBoundingClientRect().right - el.getBoundingClientRect().right;
    }, actions);

    expect(gap).toBeGreaterThanOrEqual(SCROLLBAR);
    // La date, recouverte par les actions, ne dépasse pas à leur droite.
    await expect(row.$(".date")).toHaveStyle({ visibility: "hidden" });
  });
});
