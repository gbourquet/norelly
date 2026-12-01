// Invitations reçues par mail, de bout en bout, à la souris (locale fr
// imposée) :
// - une invitation (Google : texte, HTML et text/calendar en
//   alternatives) déposée dans la boîte de réception est montrée en tête
//   du message par une carte : titre, date et heure, lieu, organisateur,
//   participants et leur réponse, « Ajoutée à votre agenda, en attente de
//   votre réponse » ;
// - une seconde invitation, au même créneau, envoyée par quelqu'un qui
//   n'est pas son organisateur : la carte l'avertit clairement et signale
//   le conflit avec la première ;
// - dans l'agenda, « Planning » liste les deux invitations, hachurées et
//   nommées « (invitation en attente de réponse) ».
//
// Organiser une réunion, à la souris : « Nouvel événement », un invité
// saisi dans « Participants », le compte qui envoie les invitations
// montré ; à l'enregistrement, Mailpit reçoit l'invitation (texte
// lisible, partie `text/calendar; method=REQUEST`, fichier `invite.ics`).
//
// Les invitations tombent après-demain à 9 h UTC : le planning, qui part
// d'aujourd'hui, les montre quel que soit le jour du passage.
import { $, browser, expect } from "@wdio/globals";
import {
  address,
  addTestAccount,
  appendMessages,
  mailpitMessage,
  mailpitMessages,
  mailpitRaw,
  removeTestAccount,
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

describe("invitations reçues", () => {
  before(async () => {
    await appendMessages([
      invitationMail("revue", REVIEW, "Alice Martin <alice@norelly.test>", "alice@norelly.test"),
      invitationMail("budget", SPOOF, "Mallory <mallory@norelly.test>", "alice@norelly.test"),
    ]);
    await addTestAccount();
  });

  after(async () => {
    if (await toolbar().isExisting()) {
      await $("nav").$("button=Courrier").click();
      await toolbar().waitForExist({ reverse: true, timeout: 10000 });
    }
    await removeTestAccount();
  });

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

  it("avertit quand l'expéditeur n'est pas l'organisateur et signale le conflit", async () => {
    const card = await openInvitation(SPOOF);
    const warning = card.$('[role="alert"]');
    await expect(warning).toBeDisplayed();
    await expect(warning).toHaveText(
      expect.stringContaining("n'a pas été envoyée par son organisateur (alice@norelly.test)"),
    );
    await expect(card).toHaveText(expect.stringContaining(`En même temps que « ${REVIEW} »`), {
      wait: 30000,
    });
  });

  it("place les invitations dans l'agenda, hachurées, en attente de réponse", async () => {
    await $("nav").$("button=Agenda").click();
    await toolbar().waitForDisplayed({ timeout: 20000 });
    await $(`//button[@aria-label="Planning" or normalize-space()="Planning"]`).click();
    for (const title of [REVIEW, SPOOF]) {
      const event = $(
        `//button[contains(@aria-label, "${title} (invitation en attente de réponse)")]`,
      );
      await event.waitForDisplayed({ timeout: 30000 });
      await expect(event).toHaveElementClass("pending");
    }
  });
});

const MEETING = "Réunion organisée invitations";

describe("organiser une réunion", () => {
  before(async () => {
    await addTestAccount();
  });

  after(async () => {
    if (await toolbar().isExisting()) {
      await $("nav").$("button=Courrier").click();
      await toolbar().waitForExist({ reverse: true, timeout: 10000 });
    }
    await removeTestAccount();
  });

  it("invite un participant : l'invitation part par Mailpit", async () => {
    await $("nav").$("button=Agenda").click();
    await toolbar().waitForDisplayed({ timeout: 20000 });
    await $("nav").$("button*=Nouvel événement").click();
    const creation = $('//div[@role="dialog"][.//h2[normalize-space()="Nouvel événement"]]');
    await creation.waitForDisplayed();
    await creation.$('input[placeholder="Ajouter un titre"]').setValue(MEETING);
    // Le compte qui envoie n'apparaît qu'avec un premier invité.
    await expect(
      creation.$('//label[span[normalize-space()="Envoyer les invitations depuis"]]'),
    ).not.toBeExisting();
    const guests = creation.$('input[aria-label="Participants"]');
    await guests.setValue("bob@norelly.test");
    await browser.keys("Enter");
    await expect(creation).toHaveText(expect.stringContaining("bob@norelly.test"));
    const sender = creation.$(
      '//label[span[normalize-space()="Envoyer les invitations depuis"]]//select',
    );
    await expect(sender).toBeDisplayed();
    await expect(sender).toHaveText(expect.stringContaining(address));
    await expect(creation).toHaveText(
      expect.stringContaining("Chaque nouveau participant recevra une invitation"),
    );
    await creation.$("button=Enregistrer").click();
    await creation.waitForDisplayed({ reverse: true });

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
