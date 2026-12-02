// Messages supprimés côté serveur par un autre client, pendant que
// l'application tourne : `\Deleted` puis `EXPUNGE` (sans UID, plusieurs
// messages d'un coup), comme le fait un autre logiciel de messagerie.
// - liste affichée : les messages en disparaissent ;
// - conversation ouverte : elle se referme, la liste ne la montre plus.
// Messages datés du jour, en tête de la liste ; le scénario les retire
// lui-même du serveur.
import { $, browser, expect } from "@wdio/globals";
import { addTestAccount, address, appendMessages, imapCommands, resetToMail } from "./helpers.mjs";

const message = (tag, subject, n) => `From: Bruno <bruno@norelly.test>
To: ${address}
Subject: ${subject}
Date: ${new Date(Date.now() - n * 60000).toUTCString()}
Message-ID: <retrait-${tag}-${n}@norelly.test>
MIME-Version: 1.0
Content-Type: text/plain; charset=utf-8

Message ${n}, retiré par un autre client.
`;

const row = (subject) => $(`//*[@role="option"][.//span[normalize-space()="${subject}"]]`);

/** Supprime côté serveur, d'une autre session, les messages `tag`. */
async function expungeOnServer(tag) {
  const out = await imapCommands([
    "SELECT INBOX",
    `SEARCH RETURN (SAVE) HEADER Message-ID retrait-${tag}-`,
    "STORE $ +FLAGS.SILENT (\\Deleted)",
    "EXPUNGE",
  ]);
  expect(out).toMatch(/^c3 OK/m);
}

/** Attend qu'aucune ligne de `subjects` ne reste dans la liste. */
async function waitRowsGone(subjects, what) {
  await browser.waitUntil(
    async () => {
      for (const subject of subjects) if (await row(subject).isExisting()) return false;
      return true;
    },
    { timeout: 30000, interval: 250, timeoutMsg: `${what} toujours dans la liste après 30 s` },
  );
}

describe("suppression côté serveur", () => {
  before(async () => {
    await resetToMail();
    await addTestAccount();
  });

  after(async () => {
    await resetToMail();
  });

  it("retire de la liste les messages supprimés par un autre client", async () => {
    const subjects = ["Retrait liste un", "Retrait liste deux"];
    await appendMessages(subjects.map((s, i) => message("liste", s, i + 1)));
    for (const subject of subjects) await row(subject).waitForDisplayed({ timeout: 90000 });

    const started = Date.now();
    await expungeOnServer("liste");
    await waitRowsGone(subjects, "messages supprimés côté serveur");
    console.log(`[suppression-serveur] liste à jour en ${Date.now() - started} ms`);
  });

  it("referme la conversation ouverte supprimée par un autre client", async () => {
    const subject = "Retrait ouvert";
    await appendMessages([message("ouvert", subject, 3)]);
    await row(subject).waitForDisplayed({ timeout: 90000 });
    await row(subject).click();
    const title = $(`h1=${subject}`);
    await title.waitForDisplayed({ timeout: 30000 });

    await expungeOnServer("ouvert");
    await title.waitForExist({
      reverse: true,
      timeout: 30000,
      timeoutMsg: "conversation supprimée côté serveur toujours affichée après 30 s",
    });
    await waitRowsGone([subject], "conversation supprimée côté serveur");
  });
});
