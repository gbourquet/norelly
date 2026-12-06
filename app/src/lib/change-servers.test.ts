import { describe, expect, it, vi } from "vitest";

import { ChangeServersForm, type ChangeServersApi } from "./change-servers.svelte";
import type { AccountDto, AddAccountResult } from "./ipc/api";

const account: AccountDto = {
  id: 4,
  address: "alice@example.com",
  display_name: "Alice",
  imap: { host: "imap.example.com", port: 993, security: "tls", username: "alice" },
  smtp: { host: "smtp.example.com", port: 587, security: "starttls", username: "alice" },
  oauth_provider: null,
};

const added: AddAccountResult = {
  kind: "added",
  send_unchecked: false,
  account: { ...account, imap: { ...account.imap, host: "mail.example.net" } },
};

const certificate: AddAccountResult = {
  kind: "certificate",
  problem: {
    protocol: "imap",
    host: "mail.example.net",
    fingerprint: "AA:BB",
    issue: "unknown_issuer",
    fingerprint_changed: false,
    name_mismatch: false,
    can_trust: true,
  },
};

const plaintext: AddAccountResult = {
  kind: "plaintext_consent_required",
  endpoint: { host: "mail.example.net", port: 143 },
};

function fakeApi(...results: (AddAccountResult | Error)[]): ChangeServersApi {
  return {
    changeServers: vi.fn(async () => {
      const result = results.shift() ?? added;
      if (result instanceof Error) throw result;
      return result;
    }),
    trustCertificate: vi.fn(async () => undefined),
  };
}

describe("changement des serveurs d'un compte", () => {
  it("part des serveurs du compte, sans les modifier", () => {
    const form = new ChangeServersForm(fakeApi(), account);
    expect(form.imap).toEqual(account.imap);
    expect(form.smtp).toEqual(account.smtp);
    form.imap.host = "autre.example.net";
    expect(account.imap.host).toBe("imap.example.com");
    expect(form.step).toBe("form");
  });

  it("envoie les serveurs saisis du compte, port en nombre", async () => {
    const api = fakeApi(added);
    const form = new ChangeServersForm(api, account);
    form.imap.host = " mail.example.net ";
    form.smtp.port = "465" as unknown as number;
    expect(await form.submit()).toBe(true);
    expect(api.changeServers).toHaveBeenCalledWith({
      account: 4,
      imap: { host: "mail.example.net", port: 993, security: "tls", username: "alice" },
      smtp: { host: "smtp.example.com", port: 465, security: "starttls", username: "alice" },
      plaintext_consents: [],
      confirmed_hosts: [],
    });
    expect(form.changed).toEqual(added.kind === "added" ? added.account : null);
    expect(form.message).toBeNull();
    expect(form.busy).toBe(false);
  });

  it("refus d'un serveur : message habituel, retour au formulaire", async () => {
    const form = new ChangeServersForm(
      fakeApi({ kind: "failed", protocol: "smtp", failure: "network", detail: null }),
      account,
    );
    expect(await form.submit()).toBe(false);
    expect(form.step).toBe("form");
    expect(form.message).toBe(
      "Serveur d'envoi (SMTP) : serveur injoignable. Vérifiez le nom et le port.",
    );
    expect(form.changed).toBeNull();
  });

  it("certificat refusé : avertissement, puis nouvel essai après confiance explicite", async () => {
    const api = fakeApi(certificate, added);
    const form = new ChangeServersForm(api, account);
    expect(await form.submit()).toBe(false);
    expect(form.step).toBe("certificate");
    expect(form.certificate?.fingerprint).toBe("AA:BB");
    expect(await form.trustCertificate()).toBe(true);
    expect(api.trustCertificate).toHaveBeenCalledWith("mail.example.net", "AA:BB");
    expect(api.changeServers).toHaveBeenCalledTimes(2);
    expect(form.certificate).toBeNull();
  });

  it("certificat révoqué : aucune confiance possible", async () => {
    const revoked: AddAccountResult = {
      kind: "certificate",
      problem: {
        ...(certificate.kind === "certificate" ? certificate.problem : ({} as never)),
        can_trust: false,
      },
    };
    const api = fakeApi(revoked);
    const form = new ChangeServersForm(api, account);
    await form.submit();
    expect(await form.trustCertificate()).toBe(false);
    expect(api.trustCertificate).not.toHaveBeenCalled();
  });

  it("serveur en clair : consentement explicite, renvoyé au nouvel essai", async () => {
    const api = fakeApi(plaintext, added);
    const form = new ChangeServersForm(api, account);
    form.imap = { host: "mail.example.net", port: 143, security: "plain", username: "alice" };
    expect(await form.submit()).toBe(false);
    expect(form.step).toBe("plaintext");
    expect(form.plaintextEndpoint).toEqual({ host: "mail.example.net", port: 143 });
    expect(await form.allowPlaintext()).toBe(true);
    expect(api.changeServers).toHaveBeenLastCalledWith(
      expect.objectContaining({
        plaintext_consents: [{ host: "mail.example.net", port: 143 }],
      }),
    );
  });

  it("avertissement refusé : retour au formulaire, rien n'est accepté", async () => {
    const api = fakeApi(plaintext);
    const form = new ChangeServersForm(api, account);
    await form.submit();
    form.decline();
    expect(form.step).toBe("form");
    expect(form.plaintextEndpoint).toBeNull();
    expect(form.message).toBe("Connexion annulée. Vous pouvez modifier les paramètres.");
    await form.submit();
    expect(api.changeServers).toHaveBeenLastCalledWith(
      expect.objectContaining({ plaintext_consents: [] }),
    );
  });

  it("nouvel hôte hors du domaine : confirmation explicite, renvoyée au nouvel essai", async () => {
    const api = fakeApi({ kind: "confirmation_required", host: "mail.example.net" }, added);
    const form = new ChangeServersForm(api, account);
    expect(await form.submit()).toBe(false);
    expect(form.step).toBe("confirm");
    expect(form.hostToConfirm).toBe("mail.example.net");
    // Rien n'est envoyé sans la case cochée.
    expect(await form.confirmHost()).toBe(false);
    expect(api.changeServers).toHaveBeenCalledTimes(1);
    form.hostConfirmed = true;
    expect(await form.confirmHost()).toBe(true);
    expect(api.changeServers).toHaveBeenLastCalledWith(
      expect.objectContaining({ confirmed_hosts: ["mail.example.net"] }),
    );
    expect(form.hostToConfirm).toBeNull();
    expect(form.hostConfirmed).toBe(false);
  });

  it("confirmation refusée : retour au formulaire, aucun hôte confirmé", async () => {
    const api = fakeApi({ kind: "confirmation_required", host: "mail.example.net" });
    const form = new ChangeServersForm(api, account);
    await form.submit();
    form.hostConfirmed = true;
    form.decline();
    expect(form.step).toBe("form");
    expect(form.hostToConfirm).toBeNull();
    expect(form.hostConfirmed).toBe(false);
    await form.submit();
    expect(api.changeServers).toHaveBeenLastCalledWith(
      expect.objectContaining({ confirmed_hosts: [] }),
    );
  });

  it("erreur de l'application : message lisible, retour au formulaire", async () => {
    const form = new ChangeServersForm(fakeApi(new Error("panne")), account);
    expect(await form.submit()).toBe(false);
    expect(form.step).toBe("form");
    expect(form.message).not.toBeNull();
    expect(form.busy).toBe(false);
  });
});
