// Outils partagés des scénarios end-to-end : ajout de compte par
// l'interface, dépôt de messages sur Dovecot (APPEND), compteur du
// serveur canari, choix d'un fichier dans le sélecteur natif.
import { execFile } from "node:child_process";
import tls from "node:tls";
import { promisify } from "node:util";
import { $, $$, browser, expect } from "@wdio/globals";

export const password = process.env.NORELLY_E2E_PASSWORD ?? "";
export const address = "norelly@norelly.test";
const canary = process.env.NORELLY_E2E_CANARY ?? "http://canary.norelly.test:8080";

/** Ajoute le compte de test (saisie manuelle, confiance dans les certificats si demandée). */
export async function addTestAccount() {
  // Bouton du panneau de navigation, toujours visible (l'accueil sans
  // compte en propose un second).
  await $("nav").$("button=Ajouter un compte").click();
  await $("#account-address").setValue(address);
  await $("#account-password").setValue(password);
  await $("button=Continuer").click();
  const imapHost = $("#imap-host");
  await imapHost.waitForDisplayed({ timeout: 90000 });
  await $("#imap-port").setValue("31993");
  await $("#imap-username").setValue("norelly");
  await $("#smtp-port").setValue("1025");
  await $("#smtp-username").setValue("norelly");
  await $("button=Tester et ajouter").click();
  // Certificats autosignés : confiance explicite si l'exception n'existe pas déjà.
  // L'entrée du compte est cherchée dans la liste des comptes : l'adresse
  // peut aussi s'afficher ailleurs (expéditeur ou participant d'un message
  // déjà synchronisé). Sélecteur d'un seul tenant : sans compte, la liste
  // n'existe pas encore et l'entrée est simplement absente.
  const entry = $(`//nav//ul[@aria-label="Comptes"]//span[normalize-space()="${address}"]`);
  for (let i = 0; i < 2; i++) {
    const trust = $("button=Faire confiance à ce serveur");
    await browser.waitUntil(
      async () => (await trust.isDisplayed()) || (await entry.isDisplayed()),
      {
        timeout: 60000,
      },
    );
    if (await entry.isDisplayed()) break;
    await trust.click();
  }
  await entry.waitForDisplayed({ timeout: 60000 });
  await expect($("#imap-host")).not.toBeDisplayed();
  // Le dialogue se referme une fois le compte ajouté. Resté ouvert (« Un
  // compte existe déjà », compte laissé par un scénario précédent
  // interrompu), son voile intercepterait tous les clics suivants : l'échec
  // est signalé ici, à sa cause.
  await $(
    '//*[@role="dialog"][@data-state="open"][.//*[normalize-space()="Ajouter un compte"]]',
  ).waitForExist({
    reverse: true,
    timeout: 60000,
    timeoutMsg: "dialogue « Ajouter un compte » resté ouvert : compte de test déjà présent ?",
  });
}

/**
 * Ouvre un menu déroulant (« Plus… », menu d'un compte). Les menus
 * s'ouvrent sur `pointerdown`, que la souris émet ; WebKitWebDriver ne
 * synthétise que `mousedown`, `mouseup` et `click` : le `pointerdown` est
 * donc envoyé tel que la souris le produit.
 */
export async function openMenu(trigger) {
  const element = await trigger;
  await element.waitForDisplayed({ timeout: 10000 });
  await browser.execute((el) => {
    el.dispatchEvent(
      new PointerEvent("pointerdown", { bubbles: true, button: 0, pointerType: "mouse" }),
    );
  }, element);
}

/**
 * Clic droit sur un élément : seul l'événement `contextmenu` est envoyé,
 * au centre de l'élément, comme le produit la souris (le clic droit de
 * WebKitWebDriver émet aussi un clic, qui ouvrirait la conversation).
 */
export async function openContextMenu(target) {
  const element = await target;
  await element.waitForDisplayed({ timeout: 10000 });
  await browser.execute((el) => {
    const r = el.getBoundingClientRect();
    el.dispatchEvent(
      new MouseEvent("contextmenu", {
        bubbles: true,
        cancelable: true,
        button: 2,
        clientX: r.left + r.width / 2,
        clientY: r.top + r.height / 2,
      }),
    );
  }, element);
}

/** « Plus… » sous la liste des agendas, puis l'entrée `entry` (importer,
 * synchroniser maintenant, envoyer ses disponibilités). */
export async function calendarListAction(entry) {
  await openMenu($('section[aria-labelledby="calendar-list-title"]').$("button=Plus…"));
  const item = $(`//*[@role="menuitem"][.//span[normalize-space()="${entry}"]]`);
  await item.waitForDisplayed({ timeout: 10000 });
  await item.click();
}

/** Ouvre le menu « ⋯ » d'un compte et choisit une entrée ; `menu` : nom
 * du bouton du menu (français par défaut, celui des scénarios). */
export async function accountMenu(account, entry, menu = `Actions du compte ${account}`) {
  await openMenu($(`aria/${menu}`));
  const item = $(`//*[@role="menuitem"][normalize-space()="${entry}"]`);
  await item.waitForDisplayed({ timeout: 10000 });
  await item.click();
}

/** Supprime le compte de test. */
export async function removeTestAccount() {
  await accountMenu(address, "Supprimer ce compte…");
  const confirm = $("button=Supprimer le compte");
  await confirm.waitForDisplayed();
  await confirm.click();
  await $("p=Aucun compte pour l'instant.").waitForDisplayed({ timeout: 20000 });
}

/**
 * Remet l'application dans l'état où un scénario la trouve, même après un
 * scénario interrompu : dialogues ouverts refermés (sinon leur voile
 * intercepte tous les clics suivants), courrier affiché, compte de test
 * supprimé s'il existe. Les données gardées d'un fichier de scénarios à
 * l'autre (même profil) ne doivent pas contenir ce compte : le fichier
 * suivant l'ajoute à nouveau.
 */
export async function resetToMail() {
  const openDialogs = () => $$('[role="dialog"][data-state="open"]');
  for (let i = 0; i < 5 && (await openDialogs()).length > 0; i++) {
    await browser.keys("Escape");
    await browser.pause(300);
  }
  await showMail();
  if (await $(`aria/Actions du compte ${address}`).isExisting()) await removeTestAccount();
}

/**
 * Supprime les listes de tâches `names` (menu « ⋯ » de la liste, puis
 * confirmation) ; une liste absente est ignorée. Délier l'agenda en ligne
 * garde ses listes ici, dans le profil commun aux fichiers de scénarios :
 * le fichier suivant qui relie les mêmes listes les recevrait sous un
 * autre nom (« Tâches 2 »), à côté des anciennes.
 */
export async function deleteTaskLists(names) {
  await $("nav").$("button=Tâches").click();
  await $('section[aria-label^="Tâches de la liste "]').waitForDisplayed({ timeout: 20000 });
  for (const name of names) {
    const actions = $(`//button[@aria-label="Actions de la liste ${name}"]`);
    if (!(await actions.isExisting())) continue;
    await openMenu(actions);
    const item = $(
      '//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="Supprimer la liste…"]]',
    );
    await item.waitForDisplayed({ timeout: 10000 });
    await item.click();
    const confirm = $(
      `//*[@role="dialog"][@data-state="open"][.//*[@role="heading"][normalize-space()="Supprimer la liste « ${name} » ?"]]`,
    );
    await confirm.waitForDisplayed({ timeout: 10000 });
    await confirm.$("button=Supprimer la liste").click();
    await actions.waitForExist({ reverse: true, timeout: 10000 });
  }
}

/**
 * Affiche le courrier, quelle que soit la vue affichée (agenda, tâches,
 * carnet) : le menu « ⋯ » d'un compte n'est que dans celle-ci.
 */
export async function showMail() {
  const mail = $('//nav//button[normalize-space()="Courrier"]');
  if ((await mail.getAttribute("aria-pressed")) === "true") return;
  await mail.click();
  await browser.waitUntil(async () => (await mail.getAttribute("aria-pressed")) === "true", {
    timeout: 10000,
    timeoutMsg: "attendu : le courrier affiché",
  });
}

/**
 * Choisit l'option de valeur `value` dans la liste `select` du dialogue
 * `dialog`, puis clique sur le titre du dialogue pour quitter la liste.
 * Sous le pilote de WebKitGTK, la liste choisie garde la main et la mise
 * en page du dialogue n'est à jour qu'une fois la liste quittée : si le
 * choix ajoute des champs (« Un nouvel agenda… »), le bouton visé ensuite
 * se déplace entre l'appui et le relâchement, et le clic est perdu.
 */
export async function chooseOption(dialog, select, value) {
  await select.selectByAttribute("value", value);
  await dialog.$(".modal-title").click();
}

/** Liste « Importer dans » de la fenêtre d'import d'un agenda (un nouvel
 * agenda ajoute la liste « Rattaché à » quand un compte existe). */
export const importDestination = (dialog) =>
  dialog.$('//label[span[normalize-space()="Importer dans"]]//select');

/**
 * Retire l'agenda `name` s'il existe, par son menu « ⋯ » : « Supprimer… »,
 * ou « Se désabonner… » pour un agenda abonné, puis confirmation. Sert au
 * nettoyage d'un scénario, même interrompu : les agendas « Sur cet
 * ordinateur » sont gardés d'un fichier de scénarios à l'autre (même
 * profil). Dialogues ouverts refermés d'abord, agenda affiché au besoin ;
 * l'agenda reste affiché ensuite.
 */
export async function removeCalendarIfPresent(name) {
  const openDialogs = () => $$('[role="dialog"][data-state="open"]');
  for (let i = 0; i < 5 && (await openDialogs()).length > 0; i++) {
    await browser.keys("Escape");
    await browser.pause(300);
  }
  const list = $("#calendar-list-title");
  if (!(await list.isExisting())) {
    await $("nav").$("button=Agenda").click();
    await list.waitForDisplayed({ timeout: 10000 });
  }
  const trigger = $(`button[aria-label="Actions de l'agenda « ${name} »"]`);
  if (!(await trigger.isExisting())) return;
  await openMenu(trigger);
  await $(
    '//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="Supprimer…" or normalize-space()="Se désabonner…"]]',
  ).click();
  const confirm = $(
    '//*[@role="dialog"][@data-state="open"]//button[normalize-space()="Supprimer l\'agenda" or normalize-space()="Se désabonner"]',
  );
  await confirm.waitForDisplayed({ timeout: 10000 });
  await confirm.click();
  await trigger.waitForExist({ reverse: true, timeout: 10000 });
}

/** Supprime de la boîte de réception du serveur, d'une autre session, les
 * messages dont le Message-ID contient `fragment` (nettoyage d'un
 * scénario : les messages déposés pèsent sur la liste des suivants). */
export async function expungeMessages(fragment) {
  const out = await imapCommands([
    "SELECT INBOX",
    `SEARCH RETURN (SAVE) HEADER Message-ID ${fragment}`,
    "STORE $ +FLAGS.SILENT (\\Deleted)",
    "EXPUNGE",
  ]);
  // Aucun message trouvé : STORE et EXPUNGE n'ont rien à faire, leur
  // réponse importe peu ; seule la recherche doit avoir abouti.
  if (!/^c1 OK/m.test(out)) throw new Error(`messages ${fragment} non cherchés : ${out}`);
}

/**
 * Clique sur `target` une fois que rien n'en couvre le centre (un
 * dialogue qui se referme reste un instant dans la page, avec son voile).
 * L'élément est d'abord amené au milieu de sa zone de défilement, hors des
 * en-têtes fixes. Si un autre élément le couvre toujours, l'erreur le
 * nomme.
 */
export async function clickUncovered(target) {
  const element = await target;
  await element.waitForDisplayed({ timeout: 10000 });
  let cover = "";
  try {
    await browser.waitUntil(
      async () => {
        cover = await browser.execute((el) => {
          el.scrollIntoView({ block: "center", inline: "nearest" });
          const r = el.getBoundingClientRect();
          const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
          return top === null || el.contains(top) ? "" : top.outerHTML.slice(0, 300);
        }, element);
        return cover === "";
      },
      { timeout: 10000, interval: 200 },
    );
  } catch {
    throw new Error(`élément couvert par : ${cover}`);
  }
  await element.click();
}

/** Dépose des messages bruts dans la boîte de réception d'un utilisateur
 * Dovecot (IMAP APPEND, TLS). Dovecot accepte tout utilisateur muni du mot
 * de passe de test : chaque utilisateur a sa propre boîte. */
export async function appendMessages(messages, user = "norelly") {
  const socket = tls.connect({
    host: "imap.norelly.test",
    port: 31993,
    servername: "imap.norelly.test",
    // Certificat autosigné du réseau de test.
    rejectUnauthorized: false,
  });
  let buffer = "";
  socket.setEncoding("utf8");
  socket.on("data", (d) => (buffer += d));
  const waitFor = async (pattern) => {
    const deadline = Date.now() + 20000;
    while (!pattern.test(buffer)) {
      if (Date.now() > deadline) throw new Error(`IMAP : ${pattern} non reçu : ${buffer}`);
      await new Promise((r) => setTimeout(r, 50));
    }
    const out = buffer;
    buffer = "";
    return out;
  };
  await waitFor(/^\* OK/m);
  socket.write(`a LOGIN ${user} "${password}"\r\n`);
  await waitFor(/^a OK/m);
  for (const [i, raw] of messages.entries()) {
    const bytes = Buffer.from(raw.replace(/\r?\n/g, "\r\n"), "utf8");
    socket.write(`m${i} APPEND INBOX {${bytes.length}}\r\n`);
    await waitFor(/^\+/m);
    socket.write(Buffer.concat([bytes, Buffer.from("\r\n")]));
    await waitFor(new RegExp(`^m${i} OK`, "m"));
  }
  socket.write("z LOGOUT\r\n");
  socket.end();
}

/** Requêtes reçues par le serveur canari. */
export async function canaryHits() {
  const response = await fetch(`${canary}/compte`);
  const body = await response.json();
  return body.hits;
}

/** Commandes IMAP brèves, à la suite, sur une session authentifiée
 * (étiquetées c0, c1…) ; renvoie toute la réponse, une fois la dernière
 * terminée. Boîte de `user` (par défaut celle des scénarios). */
export async function imapCommands(commands, user = "norelly") {
  const socket = tls.connect({
    host: "imap.norelly.test",
    port: 31993,
    servername: "imap.norelly.test",
    rejectUnauthorized: false,
  });
  let buffer = "";
  socket.setEncoding("utf8");
  socket.on("data", (d) => (buffer += d));
  const waitFor = async (pattern) => {
    const deadline = Date.now() + 20000;
    while (!pattern.test(buffer)) {
      if (Date.now() > deadline) throw new Error(`IMAP : ${pattern} non reçu : ${buffer}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  await waitFor(/^\* OK/m);
  socket.write(`a LOGIN ${user} "${password}"\r\n`);
  await waitFor(/^a (OK|NO|BAD)/m);
  for (const [i, command] of commands.entries()) {
    socket.write(`c${i} ${command}\r\n`);
    await waitFor(new RegExp(`^c${i} (OK|NO|BAD)`, "m"));
  }
  const out = buffer;
  socket.write("z LOGOUT\r\n");
  socket.end();
  return out;
}

/** Commande IMAP brève sur une session authentifiée ; renvoie la réponse. */
export async function imapCommand(command) {
  const socket = tls.connect({
    host: "imap.norelly.test",
    port: 31993,
    servername: "imap.norelly.test",
    rejectUnauthorized: false,
  });
  let buffer = "";
  socket.setEncoding("utf8");
  socket.on("data", (d) => (buffer += d));
  const waitFor = async (pattern) => {
    const deadline = Date.now() + 20000;
    while (!pattern.test(buffer)) {
      if (Date.now() > deadline) throw new Error(`IMAP : ${pattern} non reçu : ${buffer}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  await waitFor(/^\* OK/m);
  socket.write(`a LOGIN norelly "${password}"\r\nb ${command}\r\n`);
  await waitFor(/^b (OK|NO|BAD)/m);
  const out = buffer;
  socket.write("z LOGOUT\r\n");
  socket.end();
  return out;
}

/** Nombre de messages d'une boîte du serveur IMAP (STATUS). */
export async function imapMessages(mailbox) {
  const reply = await imapCommand(`STATUS "${mailbox}" (MESSAGES)`);
  const match = /MESSAGES (\d+)/.exec(reply);
  return match ? Number(match[1]) : 0;
}

const mailpit = "http://smtp.norelly.test:8025";

/** Messages reçus par Mailpit (résumés, du plus récent au plus ancien). */
export async function mailpitMessages() {
  const response = await fetch(`${mailpit}/api/v1/messages`);
  const body = await response.json();
  return body.messages ?? [];
}

/** Message reçu par Mailpit (corps texte et HTML décodés). */
export async function mailpitMessage(id) {
  const response = await fetch(`${mailpit}/api/v1/message/${id}`);
  return response.json();
}

/** Message reçu par Mailpit, brut (en-têtes et parties MIME). */
export async function mailpitRaw(id) {
  const response = await fetch(`${mailpit}/api/v1/message/${id}/raw`);
  return response.text();
}

/** Partie `partId` d'un message reçu par Mailpit, décodée (base64,
 * quoted-printable). */
export async function mailpitPart(id, partId) {
  const response = await fetch(`${mailpit}/api/v1/message/${id}/part/${partId}`);
  return response.text();
}

/** En-têtes transmis d'un message reçu par Mailpit (nom → valeurs). */
export async function mailpitHeaders(id) {
  const response = await fetch(`${mailpit}/api/v1/message/${id}/headers`);
  return response.json();
}

const xdotool = (...args) => promisify(execFile)("xdotool", args, { timeout: 30000 });

/**
 * Choisit `file` (chemin absolu) dans le sélecteur de fichiers du système
 * (GTK) titré `title`, que WebDriver ne voit pas : xdotool donne le focus
 * à sa fenêtre, ouvre la saisie d'un emplacement (Ctrl+L), tape le chemin
 * et valide, comme le ferait l'utilisateur au clavier.
 */
export async function pickFile(title, file) {
  // La fenêtre peut être trouvée avant d'être affichée (focus refusé) :
  // fenêtres visibles seulement, quelques essais.
  for (let attempt = 1; ; attempt += 1) {
    try {
      await xdotool("search", "--sync", "--onlyvisible", "--name", title, "windowfocus", "--sync");
      break;
    } catch (e) {
      if (attempt >= 10) throw e;
      await browser.pause(500);
    }
  }
  await browser.pause(500);
  await xdotool("key", "--clearmodifiers", "ctrl+l");
  await browser.pause(300);
  await xdotool("type", "--delay", "20", file);
  await browser.pause(300);
  await xdotool("key", "Return");
}

/**
 * Enregistre sous `file` (chemin absolu) dans le sélecteur d'enregistrement
 * du système (GTK) titré `title` : xdotool lui donne le focus, remplace le
 * nom proposé par le chemin complet et valide.
 */
export async function saveFile(title, file) {
  for (let attempt = 1; ; attempt += 1) {
    try {
      await xdotool("search", "--sync", "--onlyvisible", "--name", title, "windowfocus", "--sync");
      break;
    } catch (e) {
      if (attempt >= 10) throw e;
      await browser.pause(500);
    }
  }
  await browser.pause(500);
  await xdotool("key", "--clearmodifiers", "ctrl+a");
  await browser.pause(200);
  await xdotool("type", "--delay", "20", file);
  await browser.pause(300);
  await xdotool("key", "Return");
}

/**
 * Coche (`marked` vrai) ou décoche la case du contact `name` dans la liste
 * du carnet, puis attend que la case et le compteur des contacts cochés
 * (`count`, absent : aucun contact coché) le montrent.
 *
 * Juste après la fermeture d'une fenêtre, WebKitWebDriver peut répondre
 * « élément périmé » à un clic pourtant transmis à la page : la case a
 * changé d'état. Recliquer à l'aveugle la remettrait dans l'état d'avant ;
 * c'est donc l'état de la case, relu dans la page, qui décide d'un second
 * clic.
 */
export async function markContact(name, marked, count) {
  // Sélecteur d'un seul tenant : relu en entier si la ligne est redessinée.
  const box = $(
    `//*[@role="option"][.//*[normalize-space()="${name}"]]//input[@type="checkbox"]`,
  );
  for (let attempt = 1; attempt <= 2 && (await box.isSelected()) !== marked; attempt += 1) {
    await box.waitForClickable({ timeout: 10000 });
    try {
      await box.click();
      break;
    } catch (e) {
      const stale = /stale element|was not found/i.test(String(e?.message));
      if (!stale || attempt >= 2) throw e;
    }
  }
  await browser.waitUntil(async () => (await box.isSelected()) === marked, {
    timeout: 10000,
    timeoutMsg: `case de « ${name} » attendue ${marked ? "cochée" : "décochée"}`,
  });
  const counter = $('section[aria-label="Contacts sélectionnés"] span[role="status"]');
  if (count === undefined) {
    await counter.waitForExist({ reverse: true, timeout: 10000 });
  } else {
    await expect(counter).toHaveText(`${count} contact(s) sélectionné(s)`);
  }
}

/**
 * Clique sur l'action `label` d'une barre d'actions (`bar`), ou sur son
 * entrée de « Plus… » si la barre l'y a rangée faute de place.
 */
export async function barAction(bar, label) {
  const direct = bar.$(
    `.//button[normalize-space()="${label}"][not(ancestor::*[@aria-hidden="true"])]`,
  );
  if (await direct.isDisplayed().catch(() => false)) {
    await direct.click();
    return;
  }
  await openMenu(
    bar.$('.//button[normalize-space()="Plus…"][not(ancestor::*[@aria-hidden="true"])]'),
  );
  await $(
    `//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="${label}"]]`,
  ).click();
}
