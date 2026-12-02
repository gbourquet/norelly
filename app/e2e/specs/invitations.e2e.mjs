// Invitations reçues par mail, de bout en bout, à la souris (locale fr
// imposée) :
// - une invitation (Google : texte, HTML et text/calendar en
//   alternatives) déposée dans la boîte de réception est montrée en tête
//   du message par une carte : titre, date et heure, lieu, organisateur,
//   participants et leur réponse, « Ajoutée à votre agenda, en attente de
//   votre réponse » ;
// - une seconde invitation, au même créneau, envoyée par quelqu'un qui
//   n'est pas son organisateur : douteuse, elle n'entre pas d'elle-même
//   dans l'agenda ; la carte l'avertit clairement, signale le conflit avec
//   la première et propose « Ajouter à l'agenda » ;
// - dans l'agenda, « Planning » liste la première invitation, hachurée et
//   nommée « (invitation en attente de réponse) », pas la seconde ; ajoutée
//   d'un clic depuis sa carte, la seconde y entre à son tour.
//
// Organiser une réunion, à la souris : « Nouvel événement », un invité
// saisi dans « Participants », le compte qui envoie les invitations
// montré ; à l'enregistrement, Mailpit reçoit l'invitation (texte
// lisible, partie `text/calendar; method=REQUEST`, fichier `invite.ics`).
//
// Suivre les réponses : la réponse (`METHOD:REPLY`) d'un participant,
// déposée dans la boîte de réception, apparaît sur la fiche de la réunion
// (« a accepté ») ; la supprimer pose « Prévenir les participants ? » et
// l'annulation (`method=CANCEL`) part par Mailpit.
//
// Les invitations tombent après-demain à 9 h UTC : le planning, qui part
// d'aujourd'hui, les montre quel que soit le jour du passage.
import { $, browser, expect } from "@wdio/globals";
import {
  address,
  addTestAccount,
  appendMessages,
  clickUncovered,
  mailpitHeaders,
  mailpitMessage,
  mailpitMessages,
  mailpitPart,
  mailpitRaw,
  resetToMail,
} from "./helpers.mjs";

const REVIEW = "Revue trimestrielle invitations";
const SPOOF = "Point budget urgent invitations";

/** Heure iCalendar UTC (`AAAAMMJJTHHMMSSZ`) dans `days` jours à `hour` h. */
function icalUtc(days, hour) {
  const d = new Date();
  d.setUTCDate(d.getUTCDate() + days);
  d.setUTCHours(hour, 0, 0, 0);
  return d
    .toISOString()
    .replace(/[-:]/g, "")
    .replace(/\.\d{3}/, "");
}

/** Invitation iCalendar (`METHOD:REQUEST`) de l'organisateur `organizer`. */
function ics(uid, title, organizer) {
  return `BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Norelly//e2e//FR
METHOD:REQUEST
BEGIN:VEVENT
UID:${uid}
DTSTAMP:${icalUtc(0, 8)}
DTSTART:${icalUtc(2, 9)}
DTEND:${icalUtc(2, 10)}
SUMMARY:${title}
LOCATION:Salle Jaune
ORGANIZER;CN=Alice Martin:mailto:${organizer}
ATTENDEE;CN=Alice Martin;ROLE=CHAIR;PARTSTAT=ACCEPTED:mailto:${organizer}
ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:${address}
END:VEVENT
END:VCALENDAR
`;
}

/** Mail d'invitation envoyé par `from`, au nom de l'organisateur `organizer`. */
function invitationMail(id, title, from, organizer) {
  return `From: ${from}
To: ${address}
Subject: Invitation : ${title}
Date: Mon, 2 Nov 2026 08:00:00 +0000
Message-ID: <${id}@norelly.test>
MIME-Version: 1.0
Content-Type: multipart/alternative; boundary="alt"

--alt
Content-Type: text/plain; charset=utf-8

Vous êtes invité : ${title}.
--alt
Content-Type: text/html; charset=utf-8

<p>Vous êtes invité : <b>${title}</b>.</p>
--alt
Content-Type: text/calendar; charset=utf-8; method=REQUEST

${ics(`${id}@norelly.test`, title, organizer)}
--alt--
`;
}

const toolbar = () => $('[role="toolbar"][aria-label="Navigation dans l\'agenda"]');

/**
 * Dialogue ouvert titré `name` (titre en `role="heading"`, pas en `h2`).
 * Un dialogue qui se referme reste un instant dans la page
 * (`data-state="closed"`) : il n'est pas visé.
 */
const dialog = (name) =>
  $(`//*[@role="dialog"][@data-state="open"][.//*[@role="heading"][normalize-space()="${name}"]]`);

/** Nouvel événement titré `title`, à l'heure proposée, avec l'invité ou
 * les invités `guests`, enregistré. Le rappel par défaut est retiré : l'événement naît
 * aujourd'hui, son rappel pourrait sonner pendant les scénarios suivants
 * et ouvrir le panneau des rappels par-dessus l'interface. */
async function createMeeting(title, guests, checks = async () => {}) {
  await $("nav").$("button=Agenda").click();
  await toolbar().waitForDisplayed({ timeout: 20000 });
  await $("nav").$("button*=Nouvel événement").click();
  const creation = dialog("Nouvel événement");
  await creation.waitForDisplayed();
  await creation.$('input[placeholder="Ajouter un titre"]').setValue(title);
  await checks(creation, "avant");
  for (const guest of [guests].flat()) {
    await creation.$('input[aria-label="Participants"]').setValue(guest);
    await browser.keys("Enter");
    await expect(creation).toHaveText(expect.stringContaining(guest));
  }
  await checks(creation, "après");
  await creation.$('button[aria-label="Retirer ce rappel"]').click();
  await expect(creation.$('button[aria-label="Retirer ce rappel"]')).not.toBeExisting();
  await creation.$("button=Enregistrer").click();
  await creation.waitForDisplayed({ reverse: true });
}

/** Ouvre, depuis la boîte de réception unifiée, le mail de sujet `subject`
 * et rend sa carte d'invitation. */
async function openInvitation(title) {
  await $("nav").$("button*=Boîte de réception unifiée").click();
  const row = $(`span=Invitation : ${title}`);
  await row.waitForDisplayed({ timeout: 90000 });
  await row.click();
  const card = $(`section[aria-label="Invitation : ${title}"]`);
  await card.waitForDisplayed({ timeout: 30000 });
  return card;
}

// Filet de sécurité du fichier : même si le nettoyage d'un describe a
// échoué, aucun compte de test ne reste pour les fichiers suivants (même
// profil).
after(resetToMail);

describe("invitations reçues", () => {
  before(async () => {
    await appendMessages([
      invitationMail("revue", REVIEW, "Alice Martin <alice@norelly.test>", "alice@norelly.test"),
      invitationMail("budget", SPOOF, "Mallory <mallory@norelly.test>", "alice@norelly.test"),
    ]);
    await addTestAccount();
  });

  // Même interrompu, le scénario laisse l'application propre : dialogues
  // refermés, courrier affiché, compte supprimé (le suivant l'ajoute).
  after(resetToMail);

  it("montre l'invitation en tête du message", async () => {
    const card = await openInvitation(REVIEW);
    await expect(card.$(`h3=${REVIEW}`)).toBeDisplayed();
    await expect(card).toHaveText(expect.stringContaining("Salle Jaune"));
    await expect(card).toHaveText(expect.stringContaining("Alice Martin"));
    await expect(card).toHaveText(expect.stringContaining("(vous)"));
    await expect(card).toHaveText(expect.stringContaining("pas encore répondu"));
    await expect(card).toHaveText(
      expect.stringContaining("Ajoutée à votre agenda, en attente de votre réponse."),
      { wait: 30000 },
    );
    // L'expéditeur est l'organisateur : aucun avertissement.
    await expect(card.$('[role="alert"]')).not.toBeExisting();
  });

  it("avertit quand l'expéditeur n'est pas l'organisateur, sans l'ajouter à l'agenda", async () => {
    const card = await openInvitation(SPOOF);
    const warning = card.$('[role="alert"]');
    await expect(warning).toBeDisplayed();
    await expect(warning).toHaveText(
      expect.stringContaining("n'a pas été envoyée par son organisateur (alice@norelly.test)"),
    );
    await expect(card).toHaveText(expect.stringContaining(`En même temps que « ${REVIEW} »`), {
      wait: 30000,
    });
    // Douteuse : hors de l'agenda tant que l'utilisateur ne l'y ajoute pas.
    await expect(card).toHaveText(
      expect.stringContaining("Cet événement n'est pas dans votre agenda."),
    );
    await expect(card.$("button*=Ajouter à l'agenda")).toBeDisplayed();
  });

  /** Invitation `title` listée par le planning, en attente de réponse. */
  const pending = (title) =>
    $(`//button[contains(@aria-label, "${title} (invitation en attente de réponse)")]`);

  async function showPlanning() {
    await $("nav").$("button=Agenda").click();
    await toolbar().waitForDisplayed({ timeout: 20000 });
    await $(`//button[@aria-label="Planning" or normalize-space()="Planning"]`).click();
  }

  async function backToMail() {
    await $("nav").$("button=Courrier").click();
    await toolbar().waitForExist({ reverse: true, timeout: 10000 });
  }

  it("place l'invitation dans l'agenda, hachurée, mais pas la douteuse", async () => {
    await showPlanning();
    await pending(REVIEW).waitForDisplayed({ timeout: 30000 });
    await expect(pending(REVIEW)).toHaveElementClass("pending");
    await expect($(`//button[contains(@aria-label, "${SPOOF}")]`)).not.toBeExisting();
    await backToMail();
  });

  it("« Ajouter à l'agenda » y place l'invitation douteuse", async () => {
    const card = await openInvitation(SPOOF);
    await card.$("button*=Ajouter à l'agenda").click();
    await expect(card).toHaveText(
      expect.stringContaining("Ajoutée à votre agenda, en attente de votre réponse."),
      { wait: 30000 },
    );
    await showPlanning();
    await pending(SPOOF).waitForDisplayed({ timeout: 30000 });
    await expect(pending(SPOOF)).toHaveElementClass("pending");
    await backToMail();
  });
});

const MEETING = "Réunion organisée invitations";

describe("organiser une réunion", () => {
  before(async () => {
    await addTestAccount();
  });

  // Même interrompu, le scénario laisse l'application propre : dialogues
  // refermés, courrier affiché, compte supprimé (le suivant l'ajoute).
  after(resetToMail);

  it("invite un participant : l'invitation part par Mailpit", async () => {
    const senderField = '//label[span[normalize-space()="Envoyer les invitations depuis"]]';
    await createMeeting(MEETING, "bob@norelly.test", async (creation, moment) => {
      if (moment === "avant") {
        // Le compte qui envoie n'apparaît qu'avec un premier invité.
        await expect(creation.$(senderField)).not.toBeExisting();
        return;
      }
      const sender = creation.$(`${senderField}//select`);
      await expect(sender).toBeDisplayed();
      await expect(sender).toHaveText(expect.stringContaining(address));
      await expect(creation).toHaveText(
        expect.stringContaining("Chaque nouveau participant recevra une invitation"),
      );
    });

    let sent;
    for (let i = 0; i < 60 && sent === undefined; i += 1) {
      sent = (await mailpitMessages()).find((m) => m.Subject.includes(MEETING));
      if (sent === undefined) await browser.pause(1000);
    }
    expect(sent).toBeDefined();
    expect(sent.Subject.startsWith(`Invitation : ${MEETING} (`)).toBe(true);
    expect(sent.From.Address).toBe(address);
    expect(sent.To.map((t) => t.Address)).toEqual(["bob@norelly.test"]);
    const message = await mailpitMessage(sent.ID);
    expect(message.Text).toContain(MEETING);
    const raw = await mailpitRaw(sent.ID);
    expect(raw).toContain("text/calendar; charset=utf-8; method=REQUEST");
    expect(raw).toContain('filename="invite.ics"');
  });
});

// Mises à jour et annulations reçues :
// - l'organisateur déplace la réunion et change de salle : la carte du
//   nouveau mail est marquée « Mise à jour », dit ce qui a changé avec la
//   valeur précédente, et l'agenda est déjà à jour ;
// - l'organisateur annule une autre réunion : la carte dit qu'elle est
//   marquée annulée et propose « Retirer de l'agenda » ; un clic l'enlève.
const MOVED = "Comité de suivi invitations";
const CANCELLED = "Atelier annulé invitations";

/** Message iTIP de méthode `method`, version `sequence`, de 9 h + `shift`
 * à 10 h + `shift` (UTC, après-demain), d'Alice, organisatrice. */
function followUp(id, uid, title, method, sequence, shift, location) {
  const organizer = "alice@norelly.test";
  return `From: Alice Martin <${organizer}>
To: ${address}
Subject: ${method === "CANCEL" ? "Annulé" : "Invitation"} : ${title} (${sequence})
Date: Mon, 2 Nov 2026 08:0${sequence}:00 +0000
Message-ID: <${id}@norelly.test>
MIME-Version: 1.0
Content-Type: multipart/alternative; boundary="alt"

--alt
Content-Type: text/plain; charset=utf-8

${title}.
--alt
Content-Type: text/calendar; charset=utf-8; method=${method}

BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Norelly//e2e//FR
METHOD:${method}
BEGIN:VEVENT
UID:${uid}@norelly.test
SEQUENCE:${sequence}
DTSTAMP:${icalUtc(0, 6 + sequence)}
DTSTART:${icalUtc(3, 9 + shift)}
DTEND:${icalUtc(3, 10 + shift)}
SUMMARY:${title}
LOCATION:${location}
${method === "CANCEL" ? "STATUS:CANCELLED\n" : ""}ORGANIZER;CN=Alice Martin:mailto:${organizer}
ATTENDEE;CN=Alice Martin;ROLE=CHAIR;PARTSTAT=ACCEPTED:mailto:${organizer}
ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:${address}
END:VEVENT
END:VCALENDAR
--alt--
`;
}

/** Ouvre le mail de sujet `subject` et rend sa carte (titre `title`). */
async function openFollowUp(subject, title) {
  await $("nav").$("button*=Boîte de réception unifiée").click();
  const row = $(`span=${subject}`);
  await row.waitForDisplayed({ timeout: 90000 });
  await row.click();
  const card = $(`section[aria-label="Invitation : ${title}"]`);
  await card.waitForDisplayed({ timeout: 30000 });
  return card;
}

describe("mises à jour et annulations reçues", () => {
  before(async () => {
    await appendMessages([
      followUp("suivi-0", "suivi", MOVED, "REQUEST", 0, 0, "Salle Jaune"),
      followUp("suivi-1", "suivi", MOVED, "REQUEST", 1, 2, "Salle Bleue"),
      followUp("atelier-0", "atelier", CANCELLED, "REQUEST", 0, 4, "Salle Verte"),
      followUp("atelier-1", "atelier", CANCELLED, "CANCEL", 1, 4, "Salle Verte"),
    ]);
    await addTestAccount();
  });

  // Même interrompu, le scénario laisse l'application propre : dialogues
  // refermés, courrier affiché, compte supprimé (le suivant l'ajoute).
  after(resetToMail);

  it("montre ce qui a changé et applique la mise à jour", async () => {
    const card = await openFollowUp(`Invitation : ${MOVED} (1)`, MOVED);
    await expect(card).toHaveText(expect.stringContaining("Mise à jour"), { wait: 30000 });
    await expect(card).toHaveText(expect.stringContaining("Horaire modifié (avant :"));
    await expect(card).toHaveText(expect.stringContaining("Lieu modifié (avant : Salle Jaune)"));
    await expect(card).toHaveText(expect.stringContaining("Votre agenda est à jour."));
    // L'invitation d'origine est dépassée.
    const old = await openFollowUp(`Invitation : ${MOVED} (0)`, MOVED);
    await expect(old).toHaveText(
      expect.stringContaining(
        "Une version plus récente de cet événement est déjà dans votre agenda.",
      ),
      { wait: 30000 },
    );
  });

  it("propose de retirer la réunion annulée, et la retire", async () => {
    const card = await openFollowUp(`Annulé : ${CANCELLED} (1)`, CANCELLED);
    await expect(card).toHaveText(expect.stringContaining("Marqué annulé dans votre agenda."), {
      wait: 30000,
    });
    const remove = card.$("button=Retirer de l'agenda");
    await expect(remove).toBeDisplayed();
    await remove.click();
    await expect(card).toHaveText(
      expect.stringContaining("Cet événement n'est pas dans votre agenda."),
      { wait: 30000 },
    );
    await expect(card.$("button=Retirer de l'agenda")).not.toBeExisting();
  });
});

// Proposition d'un autre horaire reçue par l'organisateur (le compte de
// test) : il organise la réunion à la souris (Bob et Carol invités), puis
// Carol et Bob proposent un autre horaire. La carte montre l'horaire
// proposé, l'horaire actuel et le mot du participant ; « Refuser » prévient
// Carol (DECLINECOUNTER), « Accepter la proposition » déplace la réunion et
// prévient tous les participants (REQUEST), vérifiés dans Mailpit.
const PROPOSED = "Atelier propositions horaire";

/** Proposition (`METHOD:COUNTER`) de `from` sur la réunion `uid` du
 * compte, dans trois jours de `start` h à `start` + 1 h (UTC), avec le mot
 * `comment` s'il n'est pas vide. */
function proposalMail(id, uid, from, subject, start, comment) {
  return `From: ${from}
To: ${address}
Subject: ${subject}
Date: Mon, 2 Nov 2026 08:00:00 +0000
Message-ID: <${id}@norelly.test>
MIME-Version: 1.0
Content-Type: multipart/alternative; boundary="alt"

--alt
Content-Type: text/plain; charset=utf-8

${subject}
--alt
Content-Type: text/calendar; charset=utf-8; method=COUNTER

BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Norelly//e2e//FR
METHOD:COUNTER
BEGIN:VEVENT
UID:${uid}
DTSTAMP:${icalUtc(0, 8)}
DTSTART:${icalUtc(3, start)}
DTEND:${icalUtc(3, start + 1)}
SUMMARY:${PROPOSED}
${comment ? `COMMENT:${comment}\n` : ""}ORGANIZER:mailto:${address}
ATTENDEE;PARTSTAT=TENTATIVE:mailto:${from}
END:VEVENT
END:VCALENDAR
--alt--
`;
}

async function waitForProposal(check, message, timeout = 60000) {
  await browser.waitUntil(check, { timeout, interval: 500, timeoutMsg: message });
}

/** Ouvre le mail de sujet `subject` et rend sa carte. */
async function openProposal(subject) {
  await $("nav").$("button*=Boîte de réception unifiée").click();
  const row = $(`span=${subject}`);
  await row.waitForDisplayed({ timeout: 90000 });
  await row.click();
  const card = $(`section[aria-label="Invitation : ${PROPOSED}"]`);
  await card.waitForDisplayed({ timeout: 30000 });
  return card;
}

describe("proposition d'un autre horaire reçue", () => {
  before(async () => {
    await addTestAccount();
    // La réunion du compte, organisée à la souris : son UID est lu dans
    // l'invitation partie, les propositions des participants y répondent.
    await createMeeting(PROPOSED, ["bob@norelly.test", "carol@norelly.test"]);
    await $("nav").$("button=Courrier").click();
    await toolbar().waitForExist({ reverse: true, timeout: 10000 });
    const invitation = await mailpitWaitFor(`Invitation : ${PROPOSED}`);
    const uid = /^UID:(.+?)\r?$/m.exec(await invitationFile(invitation.ID))?.[1];
    expect(uid).toBeDefined();
    await appendMessages([
      proposalMail("prop-carol", uid, "carol@norelly.test", "Carol propose un horaire", 15, ""),
      proposalMail(
        "prop-bob",
        uid,
        "bob@norelly.test",
        "Bob propose un horaire",
        14,
        "Plutôt l'après-midi, si possible",
      ),
    ]);
  });

  // Même interrompu, le scénario laisse l'application propre : dialogues
  // refermés, courrier affiché, compte supprimé (le suivant l'ajoute).
  after(resetToMail);

  it("refuse la proposition de Carol : elle est prévenue", async () => {
    const card = await openProposal("Carol propose un horaire");
    await expect(card).toHaveText(expect.stringContaining("Horaire proposé"));
    await expect(card).toHaveText(expect.stringContaining("Horaire actuel"));
    await expect(card.$('[role="alert"]')).not.toBeExisting();
    await card.$("button=Refuser").click();
    await expect(card).toHaveText(expect.stringContaining("Proposition refusée"), {
      wait: 30000,
    });
    await expect(card.$("button=Refuser")).not.toBeExisting();
    await waitForProposal(
      async () =>
        (await mailpitMessages()).some((m) => m.Subject === `Proposition refusée : ${PROPOSED}`),
      "refus absent de Mailpit",
    );
    const sent = (await mailpitMessages()).find(
      (m) => m.Subject === `Proposition refusée : ${PROPOSED}`,
    );
    expect(sent.To.map((t) => t.Address)).toEqual(["carol@norelly.test"]);
    const message = await mailpitMessage(sent.ID);
    expect(message.Text).toContain(PROPOSED);
  });

  it("accepte la proposition de Bob : la réunion est déplacée, tous prévenus", async () => {
    const card = await openProposal("Bob propose un horaire");
    await expect(card).toHaveText(expect.stringContaining("Plutôt l'après-midi, si possible"));
    await card.$("button=Accepter la proposition").click();
    await expect(card).toHaveText(expect.stringContaining("Proposition acceptée"), {
      wait: 30000,
    });
    await waitForProposal(
      async () => (await mailpitMessages()).some((m) => m.Subject === `Mis à jour : ${PROPOSED}`),
      "mise à jour absente de Mailpit",
    );
    const sent = (await mailpitMessages()).find((m) => m.Subject === `Mis à jour : ${PROPOSED}`);
    expect(sent.To.map((t) => t.Address).sort()).toEqual([
      "bob@norelly.test",
      "carol@norelly.test",
    ]);
    const message = await mailpitMessage(sent.ID);
    expect(message.Text).toContain(PROPOSED);
  });
});

const FOLLOWED = "Réunion suivie invitations";

/** Premier message de Mailpit dont le sujet commence par `prefix`. */
async function mailpitWaitFor(prefix) {
  let found;
  for (let i = 0; i < 60 && found === undefined; i += 1) {
    found = (await mailpitMessages()).find((m) => m.Subject.startsWith(prefix));
    if (found === undefined) await browser.pause(1000);
  }
  expect(found).toBeDefined();
  return found;
}

/** Fichier `invite.ics` d'un message iMIP reçu par Mailpit, décodé (les
 * parties sont en base64 dès qu'un caractère n'est pas ASCII), lignes
 * iCalendar longues dépliées. */
async function invitationFile(id) {
  const message = await mailpitMessage(id);
  const file = (message.Attachments ?? []).find((part) => part.FileName === "invite.ics");
  expect(file).toBeDefined();
  return (await mailpitPart(id, file.PartID)).replace(/\r?\n[ \t]/g, "");
}

/** Réponse (`METHOD:REPLY`) de Bob, qui accepte la réunion `uid`. */
function replyMail(uid) {
  return `From: Bob <bob@norelly.test>
To: ${address}
Subject: Accepté : ${FOLLOWED}
Date: Mon, 2 Nov 2026 09:00:00 +0000
Message-ID: <reponse-bob@norelly.test>
MIME-Version: 1.0
Content-Type: text/calendar; charset=utf-8; method=REPLY

BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Norelly//e2e//FR
METHOD:REPLY
BEGIN:VEVENT
UID:${uid}
DTSTAMP:${icalUtc(0, 9)}
DTSTART:${icalUtc(2, 9)}
DTEND:${icalUtc(2, 10)}
SUMMARY:${FOLLOWED}
ORGANIZER:mailto:${address}
ATTENDEE;PARTSTAT=ACCEPTED:mailto:bob@norelly.test
END:VEVENT
END:VCALENDAR
`;
}

describe("suivre les réponses, prévenir les participants", () => {
  before(async () => {
    await addTestAccount();
  });

  // Même interrompu, le scénario laisse l'application propre : dialogues
  // refermés, courrier affiché, compte supprimé (le suivant l'ajoute).
  after(resetToMail);

  it("la réponse d'un participant apparaît sur la fiche ; la suppression l'annule", async () => {
    // Une réunion organisée avec Bob : l'invitation part.
    await createMeeting(FOLLOWED, "bob@norelly.test");
    const invitation = await mailpitWaitFor(`Invitation : ${FOLLOWED}`);
    const uid = /^UID:(.+?)\r?$/m.exec(await invitationFile(invitation.ID))?.[1];
    expect(uid).toBeDefined();

    // Bob accepte : sa réponse, reçue à la synchronisation, met à jour la
    // réunion.
    await appendMessages([replyMail(uid)]);
    await $(`//button[@aria-label="Planning" or normalize-space()="Planning"]`).click();
    const event = $(`//button[contains(@aria-label, "${FOLLOWED}")]`);
    await event.waitForDisplayed({ timeout: 30000 });
    let details;
    for (let i = 0; i < 30; i += 1) {
      // La fiche refermée au tour précédent peut encore couvrir la liste.
      await clickUncovered(event);
      details = dialog(FOLLOWED);
      await details.waitForDisplayed();
      if ((await details.getText()).includes("bob@norelly.test : a accepté")) break;
      await details.$('button[aria-label="Fermer"]').click();
      await details.waitForDisplayed({ reverse: true });
      await browser.pause(2000);
    }
    await expect(details).toHaveText(expect.stringContaining("Réponses : 1 oui"));
    await expect(details).toHaveText(expect.stringContaining("bob@norelly.test : a accepté"));

    // Supprimer : « Prévenir les participants ? », puis l'annulation part.
    await details.$("button*=Supprimer").click();
    const question = dialog("Prévenir les participants ?");
    await question.waitForDisplayed();
    await question.$("button=Supprimer et prévenir").click();
    await question.waitForDisplayed({ reverse: true });
    const cancel = await mailpitWaitFor(`Annulé : ${FOLLOWED}`);
    expect(cancel.To.map((t) => t.Address)).toEqual(["bob@norelly.test"]);
    const raw = await mailpitRaw(cancel.ID);
    expect(raw).toContain("method=CANCEL");
    const ics = await invitationFile(cancel.ID);
    expect(ics).toContain("METHOD:CANCEL");
    expect(ics).toContain("STATUS:CANCELLED");
  });
});

// Répondre à une invitation depuis sa carte, à la souris : « Accepter »
// avec un commentaire envoie la réponse à l'organisateur (vérifiée dans
// Mailpit) et la carte garde la réponse en évidence ; « Refuser » sans
// prévenir l'organisateur change la réponse sans rien envoyer, et
// l'invitation n'est plus dans l'agenda.
const WORKSHOP = "Atelier réponses invitations";

async function waitFor(check, message, timeout = 60000) {
  await browser.waitUntil(check, { timeout, interval: 500, timeoutMsg: message });
}

describe("répondre à une invitation", () => {
  before(async () => {
    await appendMessages([
      invitationMail(
        "atelier",
        WORKSHOP,
        "Alice Martin <alice@norelly.test>",
        "alice@norelly.test",
      ),
    ]);
    await addTestAccount();
  });

  // Même interrompu, le scénario laisse l'application propre : dialogues
  // refermés, courrier affiché, compte supprimé (le suivant l'ajoute).
  after(resetToMail);

  it("accepte avec un commentaire et prévient l'organisateur", async () => {
    const card = await openInvitation(WORKSHOP);
    const group = card.$('[role="group"][aria-label="Répondre à l\'invitation"]');
    await expect(group).toBeDisplayed();
    await card.$("input[type=text]").setValue("J'y serai, merci");
    await group.$("button=Accepter").click();
    // La carte a d'autres messages d'état (conflits avec les invitations
    // des scénarios précédents, toujours dans la boîte) : son texte entier
    // est lu.
    await expect(card).toHaveText(expect.stringContaining("Réponse envoyée à l'organisateur."), {
      wait: 20000,
    });
    await expect(group.$("button=Accepter")).toHaveAttribute("aria-pressed", "true");
    await expect(card).toHaveText(expect.stringContaining("Dans votre agenda."));

    const subject = `Accepté : ${WORKSHOP}`;
    await waitFor(
      async () => (await mailpitMessages()).some((m) => m.Subject === subject),
      "réponse absente de Mailpit",
    );
    const reply = (await mailpitMessages()).find((m) => m.Subject === subject);
    expect(reply.To.map((t) => t.Address)).toEqual(["alice@norelly.test"]);
    const headers = await mailpitHeaders(reply.ID);
    expect(headers["Content-Type"][0]).toContain("multipart/mixed");
  });

  it("refuse sans prévenir l'organisateur : rien ne part, l'invitation quitte l'agenda", async () => {
    const card = await openInvitation(WORKSHOP);
    const group = card.$('[role="group"][aria-label="Répondre à l\'invitation"]');
    await card.$("label*=Prévenir l'organisateur").$("input").click();
    await group.$("button=Refuser").click();
    await expect(card).toHaveText(
      expect.stringContaining("Réponse enregistrée, sans prévenir l'organisateur."),
      { wait: 20000 },
    );
    await expect(group.$("button=Refuser")).toHaveAttribute("aria-pressed", "true");
    await expect(card).toHaveText(
      expect.stringContaining("Refusée : elle n'apparaît plus dans votre agenda."),
    );
    expect((await mailpitMessages()).some((m) => m.Subject === `Refusé : ${WORKSHOP}`)).toBe(false);

    await $("nav").$("button=Agenda").click();
    await toolbar().waitForDisplayed({ timeout: 20000 });
    await $(`//button[@aria-label="Planning" or normalize-space()="Planning"]`).click();
    await expect($(`//button[contains(@aria-label, "${WORKSHOP}")]`)).not.toBeExisting({
      wait: 5000,
    });
  });
});

// Proposer un autre horaire, à la souris : depuis la carte d'une
// invitation, « Proposer un autre horaire » ouvre un dialogue prérempli ;
// un autre jour et un commentaire, « Envoyer la proposition » : le message
// COUNTER part à l'organisateur seul (vérifié dans Mailpit : sujet,
// destinataire, partie text/calendar de méthode COUNTER, texte lisible avec
// le commentaire), et la carte rappelle la proposition envoyée.
describe("proposer un autre horaire", () => {
  const COUNTERED = "Atelier planning contre-proposition";

  before(async () => {
    await appendMessages([
      invitationMail(
        "contre-proposition",
        COUNTERED,
        "Alice Martin <alice@norelly.test>",
        "alice@norelly.test",
      ),
    ]);
    await addTestAccount();
  });

  // Même interrompu, le scénario laisse l'application propre : dialogues
  // refermés, courrier affiché, compte supprimé (le suivant l'ajoute).
  after(resetToMail);

  it("envoie la proposition à l'organisateur et la rappelle sur la carte", async () => {
    const card = await openInvitation(COUNTERED);
    const propose = card.$("button=Proposer un autre horaire");
    await propose.waitForDisplayed({ timeout: 30000 });
    await propose.click();

    const proposal = dialog("Proposer un autre horaire");
    await proposal.waitForDisplayed({ timeout: 10000 });
    await expect(proposal).toHaveText(expect.stringContaining("Horaire prévu :"));
    // Le même horaire est refusé sans rien envoyer.
    await proposal.$("button=Envoyer la proposition").click();
    await expect(proposal.$('[role="alert"]')).toHaveText(
      "Choisissez un horaire différent de celui prévu.",
    );

    // Le lendemain de la date prévue, mêmes heures.
    const startDate = proposal.$('input[aria-label="Date de début"]');
    const planned = await startDate.getValue();
    const next = new Date(`${planned}T12:00:00Z`);
    next.setUTCDate(next.getUTCDate() + 1);
    const day = next.toISOString().slice(0, 10);
    await browser.execute(
      (selector, value) => {
        for (const input of document.querySelectorAll(selector)) {
          input.value = value;
          input.dispatchEvent(new Event("input", { bubbles: true }));
          input.dispatchEvent(new Event("change", { bubbles: true }));
        }
      },
      '[role="dialog"] input[type="date"]',
      day,
    );
    await proposal.$("textarea").setValue("Je suis pris ce jour-là.");
    await proposal.$("button=Envoyer la proposition").click();
    await proposal.waitForDisplayed({ reverse: true, timeout: 20000 });

    await expect(card).toHaveText(expect.stringContaining("Vous avez proposé un autre horaire"), {
      wait: 20000,
    });

    const subject = `Nouvel horaire proposé : ${COUNTERED}`;
    await browser.waitUntil(
      async () => (await mailpitMessages()).some((m) => m.Subject === subject),
      {
        timeout: 60000,
        interval: 500,
        timeoutMsg: "proposition absente de Mailpit",
      },
    );
    const sent = (await mailpitMessages()).find((m) => m.Subject === subject);
    expect(sent.To.map((t) => t.Address)).toEqual(["alice@norelly.test"]);
    expect(sent.From.Address).toBe(address);
    const headers = await mailpitHeaders(sent.ID);
    expect(headers["Content-Type"]?.[0]).toContain("multipart/mixed");
    const message = await mailpitMessage(sent.ID);
    expect(message.Text).toContain(`Je propose un autre horaire pour « ${COUNTERED} »`);
    expect(message.Text).toContain("Je suis pris ce jour-là.");
    const calendar = (message.Attachments ?? []).concat(message.Inline ?? []);
    expect(calendar.some((part) => /calendar|ics/i.test(part.ContentType))).toBe(true);
  });
});
