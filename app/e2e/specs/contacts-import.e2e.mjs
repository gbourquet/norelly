// Import d'un carnet de bout en bout, à la souris :
// - « Importer… » de la vue Contacts ouvre le sélecteur du système, le
//   fichier est lu en Rust ; un export vCard de Google (accents, note
//   repliée) donne un aperçu chiffré, puis deux contacts ; un aperçu
//   abandonné (« Annuler ») n'importe rien et n'empêche pas le suivant ;
// - un export CSV de Google Contacts : les fiches déjà importées sont
//   reconnues par leur adresse (doublons, choix de leur sort), la fiche
//   sans adresse est rejetée avec sa raison, la nouvelle est ajoutée ;
// - la fiche importée garde ses accents et sa note ; ses étiquettes
//   (`work`, `home`, `cell`) s'affichent traduites ;
// - un export vCard d'Apple : les étiquettes personnalisées
//   (`X-ABLabel:bureau`) sont reprises, les réservées traduites ; son
//   groupe devient une liste de diffusion, avec son membre ;
// - nettoyage : la liste et les contacts importés sont supprimés.
import path from "node:path";
import { fileURLToPath } from "node:url";
import { $, $$, browser, expect } from "@wdio/globals";
import {
  addTestAccount,
  barAction,
  openContextMenu,
  markContact,
  openMenu,
  pickFile,
  removeTestAccount,
} from "./helpers.mjs";

const data = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../../../crates/adapters/contacts-io/tests/data",
);

const dialog = (title) => $(`//*[@role="dialog"][.//*[normalize-space()="${title}"]]`);

const row = (name) => $(`//*[@role="option"][.//*[normalize-space()="${name}"]]`);

const pickTitle = "Choisir le fichier de contacts à importer";

/** « Importer… » de l'en-tête, fichier choisi dans le sélecteur ; renvoie
 * la fenêtre d'aperçu. */
async function importFile(name) {
  // Celui de l'en-tête (le carnet vide en montre un second), rangé dans
  // « Plus… » si la colonne est étroite.
  await barAction($('[role="toolbar"][aria-label="Créer, importer ou exporter"]'), "Importer…");
  await pickFile(pickTitle, path.join(data, name));
  const preview = dialog("Importer des contacts");
  await preview.waitForDisplayed({ timeout: 20000 });
  return preview;
}

describe("import du carnet", () => {
  before(async () => {
    await addTestAccount();
  });

  after(async () => {
    await browser.keys("Escape");
    await $("nav").$("button*=Boîte de réception unifiée").click();
    await removeTestAccount();
  });

  it("importe un export vCard de Google", async () => {
    await $("nav").$("button=Contacts").click();
    await $("p*=Aucun contact pour l'instant").waitForDisplayed({ timeout: 10000 });
    // Aperçu abandonné : la fenêtre se ferme sans rien importer, et un
    // nouvel aperçu du même fichier reste possible (la libération des
    // fiches par Rust, invisible ici, est vérifiée par les tests unitaires).
    const abandoned = await importFile("gmail.vcf");
    await abandoned.$("button=Annuler").click();
    await abandoned.waitForDisplayed({ reverse: true, timeout: 10000 });
    await expect($("p*=Aucun contact pour l'instant")).toBeDisplayed();
    const preview = await importFile("gmail.vcf");
    await expect(preview.$("p*=« gmail.vcf » (vCard) : 2 fiche(s)")).toBeDisplayed();
    await expect(preview.$("span=2 nouveau(x) contact(s) ajouté(s)")).toBeDisplayed();
    // Ni doublon ni rejet : rien à choisir.
    await expect(preview.$("legend=Contacts déjà dans le carnet")).not.toBeExisting();
    await preview.$("button=Importer").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 20000 });
    await expect(
      $("span*=Import terminé : 2 contact(s) ajouté(s), 0 complété(s)."),
    ).toBeDisplayed();
    await expect(row("Élodie Cézanne")).toBeDisplayed();
    await expect(row("Marc Durand")).toBeDisplayed();

    await row("Élodie Cézanne").click();
    const card = $('article[aria-label="Fiche de Élodie Cézanne"]');
    await expect(card).toBeDisplayed();
    await expect(card.$("span=elodie.cezanne@example.com")).toBeDisplayed();
    await expect(card.$("p*=Rencontrée à Lyon, France.")).toBeDisplayed();
    // Étiquettes de l'export (`work`, `home`, `cell`) traduites.
    await expect(card.$$("span.tag=Travail")).toBeElementsArrayOfSize(2);
    // Adresse électronique et adresse postale au domicile.
    await expect(card.$$("span.tag=Domicile")).toBeElementsArrayOfSize(2);
    await expect(card.$("span.tag=Mobile")).toBeDisplayed();
    // Fonction, anniversaire et adresse postale de l'export repris.
    await expect(card.$('.//p[normalize-space()="Gérante"]')).toBeDisplayed();
    await expect(card.$('.//p[normalize-space()="2 avril 1980"]')).toBeDisplayed();
    await expect(card.$('.//span[normalize-space()="69001 Lyon"]')).toBeDisplayed();
    await expect(card.$("span.tag=work")).not.toBeExisting();
    await expect(card.$("span.tag=cell")).not.toBeExisting();
  });

  it("importe un export CSV de Google : doublons reconnus, fiche sans adresse rejetée", async () => {
    const preview = await importFile("gmail.csv");
    await expect(preview.$("p*=CSV de Google Contacts")).toBeDisplayed();
    await expect(preview.$("span=1 nouveau(x) contact(s) ajouté(s)")).toBeDisplayed();
    await expect(
      preview.$("span=2 fiche(s) ou liste(s) déjà dans le carnet, laissée(s) de côté"),
    ).toBeDisplayed();
    await expect(preview.$("span=1 fiche(s) impossible(s) à importer")).toBeDisplayed();
    await expect(preview.$("legend=Contacts déjà dans le carnet")).toBeDisplayed();
    await preview.$("summary=Voir les fiches impossibles à importer").click();
    await expect(
      preview.$("li=Fiche n° 4 (Jean Sansadresse) : aucune adresse électronique"),
    ).toBeDisplayed();
    // Compléter : rien n'est effacé ; l'aperçu suit le choix.
    await preview.$("span=Les compléter avec le fichier (rien n'est effacé)").click();
    await expect(preview.$("span=1 nouveau(x) contact(s) ajouté(s)")).toBeDisplayed();
    await preview.$("button=Importer").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 20000 });
    await expect($("span*=Import terminé : 1 contact(s) ajouté(s)")).toBeDisplayed();
    await expect(row("contact@plomberie.example")).toBeDisplayed();
    // Pas de doublon créé.
    await expect($$('//*[@role="option"]')).toBeElementsArrayOfSize(3);
  });

  it("importe un export vCard d'Apple : étiquettes personnalisées reprises", async () => {
    const preview = await importFile("apple.vcf");
    await expect(preview.$("p*=« apple.vcf » (vCard)")).toBeDisplayed();
    await expect(preview.$("span=1 nouvelle(s) liste(s) de diffusion ajoutée(s)")).toBeDisplayed();
    await preview.$("button=Importer").click();
    await preview.waitForDisplayed({ reverse: true, timeout: 20000 });
    await expect(
      $("span*=Import terminé : 2 contact(s) ajouté(s), 0 complété(s) ; 1 liste(s) ajoutée(s)"),
    ).toBeDisplayed();
    await row("Alice Martin").click();
    const card = $('article[aria-label="Fiche de Alice Martin"]');
    await expect(card).toBeDisplayed();
    // `item2.X-ABLabel:bureau` gardé tel quel ; `_$!<Other>!$_` traduit.
    await expect(card.$("span.tag=bureau")).toBeDisplayed();
    await expect(card.$("span.tag=Autre")).toBeDisplayed();
    await expect(card.$("span.tag=Domicile")).toBeDisplayed();
    await expect(card.$("span.tag=Mobile")).toBeDisplayed();
  });

  it("le groupe d'Apple est devenu une liste avec son membre", async () => {
    await $('//button[normalize-space()="Listes"]').click();
    const list = row("Famille");
    await expect(list).toBeDisplayed();
    await expect(list.$("span=1 membre(s)")).toBeDisplayed();
    await list.click();
    const card = $('article[aria-label="Liste Famille"]');
    await expect(card).toBeDisplayed();
    await expect(card.$("span=alice.martin@example.com")).toBeDisplayed();
    await openContextMenu(list);
    await $(
      '//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="Supprimer la liste"]]',
    ).click();
    const confirm = dialog("Supprimer la liste ?");
    await confirm.waitForDisplayed();
    await confirm.$("button=Supprimer").click();
    await confirm.waitForDisplayed({ reverse: true, timeout: 10000 });
    await $("p*=Aucune liste pour l'instant").waitForDisplayed({ timeout: 10000 });
    await $('//button[normalize-space()="Tous"]').click();
  });

  it("supprime les contacts importés", async () => {
    let marked = 0;
    for (const name of [
      "Élodie Cézanne",
      "Marc Durand",
      "contact@plomberie.example",
      "Alice Martin",
      "support@evil.example",
    ]) {
      await markContact(name, true, ++marked);
    }
    // Trop étroite, la barre range la suppression dans « Plus… ».
    await openMenu(
      $('section[aria-label="Contacts sélectionnés"]').$('.//button[normalize-space()="Plus…"]'),
    );
    await $(
      '//*[@role="menuitem"][.//*[contains(@class, "menu-label")][normalize-space()="Supprimer le contact"]]',
    ).click();
    const confirm = dialog("Supprimer les contacts");
    await confirm.waitForDisplayed();
    await confirm.$("button=Supprimer").click();
    await confirm.waitForDisplayed({ reverse: true, timeout: 10000 });
    await $("p*=Aucun contact pour l'instant").waitForDisplayed({ timeout: 10000 });
  });
});
