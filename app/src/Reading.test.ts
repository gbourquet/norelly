import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { AccountDto, ConversationDto, MessageViewDto } from "./lib/ipc/api";

const account: AccountDto = {
  id: 1,
  address: "alice@example.com",
  display_name: "Alice",
  imap: { host: "imap.example.com", port: 993, security: "tls", username: "alice" },
  smtp: { host: "smtp.example.com", port: 465, security: "tls", username: "alice" },
  oauth_provider: null,
};

function conversation(id: number): ConversationDto {
  return {
    id,
    account: 1,
    mailbox: 5,
    date: 1_700_000_000 - id,
    subject: `Sujet ${id}`,
    senders: [
      {
        name: `Expéditeur ${id}`,
        address: `e${id}@example.com`,
        contact: null,
        show_address: false,
        auth: "unknown",
        contact_badge: false,
      },
    ],
    messages: 1,
    unread: id === 1 ? 1 : 0,
    flagged: false,
    has_attachments: id === 1,
    labels: [],
  };
}

const view: MessageViewDto = {
  id: 0,
  mode: "html",
  notice: null,
  has_html: true,
  blocked_images: 2,
  attachments: [
    {
      part: "2",
      name: "rapport.pdf",
      media_type: "application/pdf",
      size: 2048,
      available: true,
      can_open: true,
      calendar: false,
    },
    {
      part: "3",
      name: "outil.exe",
      media_type: "application/x-msdownload",
      size: 4096,
      available: false,
      can_open: false,
      calendar: false,
    },
  ],
};

vi.mock("./lib/ipc/api", () => ({
  IpcFailure: class extends Error {},
  api: {
    listAccounts: vi.fn(async () => [structuredClone(account)]),
    discoverSettings: vi.fn(),
    addAccount: vi.fn(),
    trustCertificate: vi.fn(),
    allowFileSecrets: vi.fn(),
    removeAccount: vi.fn(),
    listFolders: vi.fn(async () => [
      {
        id: 5,
        name: "INBOX",
        leaf: "INBOX",
        depth: 0,
        indent: 0,
        label: "INBOX",
        role: "inbox",
        selectable: true,
        total: 3,
        unread: 1,
        labels_refused: false,
      },
    ]),
    listConversations: vi.fn(async () => ({
      items: [conversation(1), conversation(2), conversation(3)],
      next: null,
    })),
    conversationMessages: vi.fn(async (id: number) => [
      {
        id: id * 10,
        account: 1,
        mailbox: 5,
        date: 1_700_000_000,
        // Sujet 2 : expéditeur en échec d'authentification ; sujet 3 :
        // contact du carnet authentifié (pastille décidée par Rust).
        from: {
          name: `Expéditeur ${id}`,
          address: `e${id}@example.com`,
          contact: id === 3 ? 9 : null,
          show_address: false,
          auth: id === 2 ? "fail" : id === 3 ? "pass" : "unknown",
          contact_badge: id === 3,
        },
        to: [
          {
            name: "Alice",
            address: "alice@example.com",
            contact: 4,
            show_address: false,
            auth: "unknown",
            contact_badge: false,
          },
        ],
        cc: [],
        subject: `Sujet ${id}`,
        unread: id === 1,
        flagged: false,
        has_attachments: false,
        labels: [],
        newest_copy: id * 10,
      },
    ]),
    openMessage: vi.fn(async (id: number) => ({ ...structuredClone(view), id })),
    allowRemoteImages: vi.fn(async () => undefined),
    readingPreferences: vi.fn(async () => ({ prefer_plain_text: false })),
    setPreferPlainText: vi.fn(async () => undefined),
    syncAccount: vi.fn(),
    openExternal: vi.fn(async () => undefined),
    saveAttachment: vi.fn(async () => "rapport.pdf"),
    openAttachment: vi.fn(async () => undefined),
    onSyncEvent: vi.fn(async () => () => undefined),
    performAction: vi.fn(async (ids: number[]) => ({
      ops: ids.map((id) => id + 100),
      messages: ids.length,
    })),
    markOpenedSeen: vi.fn(async (_conversation: number, shown: number[]) => ({
      ops: shown.map((id) => id + 200),
      messages: shown.length,
    })),
    undoActions: vi.fn(async (ops: number[]) => ops.length),
    setArchiveFolder: vi.fn(async () => undefined),
    createFolder: vi.fn(async () => 15),
    prepareCompose: vi.fn(async (account: number, kind: string) => ({
      id: null,
      account,
      to: [{ name: "", address: "e1@example.com" }],
      cc: [],
      bcc: [],
      subject: kind === "forward" ? "Tr: Sujet 1" : "Re: Sujet 1",
      html: "<p></p>",
      in_reply_to: null,
      references: [],
      attachments: [],
    })),
    discardDraft: vi.fn(async () => undefined),
    listLabels: vi.fn(async () => [
      {
        keyword: "Projet",
        name: { kind: "named", name: "Projet" },
        color: { background: "#1565c0", text: "#ffffff" },
      },
      { keyword: "Client", name: { kind: "named", name: "Client" }, color: null },
      { keyword: "$label1", name: { kind: "builtin", number: 1 }, color: null },
    ]),
    labelMenu: vi.fn(async () => ({
      choices: [
        {
          label: { keyword: "Projet", name: { kind: "named", name: "Projet" }, color: null },
          checked: true,
          allowed: true,
        },
        {
          label: { keyword: "Client", name: { kind: "named", name: "Client" }, color: null },
          checked: false,
          allowed: false,
        },
      ],
      can_create: true,
      available: true,
      accounts: [1],
    })),
    createLabel: vi.fn(),
    searchMessages: vi.fn(async () => ({ items: [], next: null })),
    saveDraft: vi.fn(async () => ({ id: 1 })),
    listContacts: vi.fn(async () => ({ items: [], next: null })),
    getContact: vi.fn(async (id: number) => ({
      id,
      name: "Alice",
      fields: {
        display_name: "Alice",
        given_name: "",
        family_name: "",
        nickname: "",
        organization: "",
        notes: "",
        emails: [{ address: "alice@example.com", label: "", preferred: true }],
        phones: [],
        favorite: false,
      },
    })),
  },
}));

const { default: App } = await import("./App.svelte");
const { api } = await import("./lib/ipc/api");
const { app, contacts, mail, search, settings } = await import("./lib/app.svelte");

beforeEach(() => {
  vi.clearAllMocks();
  mail.back();
  // État partagé entre les tests (module unique) : sélection remise au début.
  mail.selectedIndex = 0;
  mail.marked = [];
  mail.lastAction = null;
  mail.notice = null;
  settings.current = null;
  // Boîte de dialogue laissée ouverte par un test précédent.
  app.dialog = null;
});

describe("lecture", () => {
  it("liste la boîte unifiée, navigue avec j/k et ouvre avec Entrée", async () => {
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    expect(await within(list).findByText("Sujet 1")).toBeInTheDocument();
    expect(api.listConversations).toHaveBeenCalledWith(
      { kind: "unified", role: "inbox" },
      null,
      100,
    );
    expect(screen.getByRole("heading", { name: "Boîte de réception unifiée" })).toBeInTheDocument();

    await fireEvent.keyDown(window, { key: "j" });
    await waitFor(() =>
      expect(within(list).getByRole("option", { selected: true })).toHaveTextContent("Sujet 2"),
    );
    await fireEvent.keyDown(window, { key: "k" });
    await fireEvent.keyDown(window, { key: "Enter" });

    const reader = await screen.findByRole("article", { name: "Conversation" });
    expect(within(reader).getByRole("heading", { name: "Sujet 1" })).toBeInTheDocument();
    const frame = await within(reader).findByTitle("Contenu du message");
    expect(frame).toHaveAttribute("sandbox", "allow-scripts");
    expect(frame.getAttribute("src")).toMatch(/^mailview:\/\/localhost\/10\?v=\d+$/);
    expect(frame).toHaveAttribute("referrerpolicy", "no-referrer");

    // Échap : retour à la liste.
    await fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("article")).toBeNull());
  });

  it("marque lue la conversation ouverte selon le délai des réglages", async () => {
    settings.current = {
      language: "system",
      update_check: "enabled",
      notifications: true,
      notification_privacy: false,
      attachment_threshold: 2 * 1024 * 1024,
      mark_seen_delay_secs: 0,
      default_reminder_minutes: 10,
    };
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 1");
    await fireEvent.keyDown(window, { key: "Enter" });
    await waitFor(() => expect(api.markOpenedSeen).toHaveBeenCalledWith(1, [10], 10));
  });

  it("bannière d'images bloquées, pièces jointes et messages d'agent validés", async () => {
    render(App);
    // Chargement initial terminé (l'état de lecture est partagé entre tests).
    await waitFor(() => expect(api.listConversations).toHaveBeenCalled());
    await screen.findByText("Sujet 1");
    await fireEvent.keyDown(window, { key: "Enter" });
    const banner = await screen.findByText(/Images distantes bloquées \(2\)/);
    expect(banner).toBeInTheDocument();
    await fireEvent.click(
      screen.getByRole("button", { name: "Afficher les images de cet expéditeur" }),
    );
    await waitFor(() => expect(api.allowRemoteImages).toHaveBeenCalledWith(10));

    const attachments = screen.getByRole("list", { name: "Pièces jointes" });
    const items = within(attachments).getAllByRole("listitem");
    expect(
      within(items[0] as HTMLElement).getByRole("button", { name: "Ouvrir" }),
    ).toBeInTheDocument();
    // Exécutable : enregistrement seulement.
    expect(within(items[1] as HTMLElement).queryByRole("button", { name: "Ouvrir" })).toBeNull();
    await fireEvent.click(
      within(items[0] as HTMLElement).getByRole("button", { name: "Enregistrer…" }),
    );
    expect(await screen.findByText("Enregistré sous « rapport.pdf ».")).toBeInTheDocument();
    expect(api.saveAttachment).toHaveBeenCalledWith(10, "2", "Enregistrer la pièce jointe dans…");

    // Un message qui ne vient pas de l'iframe du message est ignoré.
    window.dispatchEvent(
      new MessageEvent("message", {
        data: { type: "norelly:link", href: "https://exemple.fr" },
        origin: "null",
        source: window,
      }),
    );
    await new Promise((r) => setTimeout(r, 0));
    expect(api.openExternal).not.toHaveBeenCalled();
  });

  it("« Imprimer » dans « Plus… » et Ctrl+P impriment la conversation ouverte", async () => {
    const print = vi.spyOn(window, "print").mockImplementation(() => undefined);
    try {
      render(App);
      await waitFor(() => expect(api.listConversations).toHaveBeenCalled());
      // Aucune conversation ouverte : rien à imprimer.
      await fireEvent.keyDown(window, { key: "p", ctrlKey: true });
      expect(print).not.toHaveBeenCalled();

      const list = await screen.findByRole("listbox", { name: "Conversations" });
      await fireEvent.click(await within(list).findByText("Sujet 1"));
      const reader = await screen.findByRole("article", { name: "Conversation" });
      // Seule la conversation est désignée pour le papier.
      expect(reader).toHaveAttribute("data-print-root");
      const toolbar = within(reader).getByRole("toolbar", { name: "Actions sur la conversation" });
      await fireEvent.pointerDown(within(toolbar).getByRole("button", { name: "Plus…" }), {
        button: 0,
        pointerType: "mouse",
      });
      const menu = await screen.findByRole("menu", { name: "Plus…" });
      const item = within(menu).getByRole("menuitem", { name: /^Imprimer/ });
      expect(item).toHaveTextContent("Ctrl+P");
      await fireEvent.click(item);
      await waitFor(() => expect(print).toHaveBeenCalledTimes(1));
      // Le menu est fermé avant l'impression.
      expect(screen.queryByRole("menu", { name: "Plus…" })).toBeNull();

      await fireEvent.keyDown(window, { key: "p", ctrlKey: true });
      await waitFor(() => expect(print).toHaveBeenCalledTimes(2));
    } finally {
      print.mockRestore();
    }
  });

  it("étiquettes : pastilles de la ligne et du volet, recherche d'un clic, « Étiqueter… »", async () => {
    vi.mocked(api.listConversations).mockResolvedValueOnce({
      items: [
        { ...conversation(1), labels: ["Projet", "Client", "$label1"] },
        conversation(2),
        conversation(3),
      ],
      next: null,
    });
    vi.mocked(api.conversationMessages).mockImplementationOnce(async (id: number) => [
      {
        id: id * 10,
        account: 1,
        mailbox: 5,
        date: 1_700_000_000,
        from: null,
        to: [],
        cc: [],
        subject: `Sujet ${id}`,
        unread: false,
        flagged: false,
        has_attachments: false,
        labels: ["Projet", "$label1"],
        newest_copy: id * 10,
      },
    ]);
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    const row = (await within(list).findByText("Sujet 1")).closest("[role=option]") as HTMLElement;
    // Deux pastilles au plus, puis « +1 » ; couleur validée.
    const chips = await within(row).findAllByRole("button", { name: /^Rechercher les messages/ });
    expect(chips.map((c) => c.textContent)).toEqual(["Projet", "Client"]);
    expect(chips[0]).toHaveStyle({ backgroundColor: "#1565c0", color: "#ffffff" });
    expect(within(row).getByText("+1")).toHaveAttribute("title", "Autres étiquettes : Important");

    // Volet de lecture : toutes les étiquettes, sous le sujet.
    await fireEvent.click(within(list).getByText("Sujet 1"));
    const reader = await screen.findByRole("article", { name: "Conversation" });
    const all = await within(reader).findByRole("list", { name: "Étiquettes" });
    expect(
      within(all)
        .getAllByRole("button")
        .map((b) => b.textContent),
    ).toEqual(["Projet", "Important"]);

    // « Plus… » → « Étiqueter… » : menu de la sélection, refus expliqué.
    const toolbar = within(reader).getByRole("toolbar", { name: "Actions sur la conversation" });
    await fireEvent.pointerDown(within(toolbar).getByRole("button", { name: "Plus…" }), {
      button: 0,
      pointerType: "mouse",
    });
    const menu = await screen.findByRole("menu", { name: "Plus…" });
    await fireEvent.click(within(menu).getByRole("menuitem", { name: /^Étiqueter… L/ }));
    const dialog = await screen.findByRole("dialog", { name: "Étiqueter" });
    const boxes = await within(dialog).findAllByRole("checkbox");
    expect(boxes.map((b) => (b as HTMLInputElement).checked)).toEqual([true, false]);
    expect(boxes[1]).toBeDisabled();
    expect(boxes[1]?.closest("label")).toHaveAttribute(
      "title",
      "Ce serveur n'accepte pas cette étiquette dans ce dossier.",
    );
    await fireEvent.click(boxes[0] as HTMLElement);
    await waitFor(() =>
      expect(api.performAction).toHaveBeenCalledWith([1], expect.anything(), {
        kind: "set_label",
        keyword: "Projet",
        value: false,
      }),
    );
    await fireEvent.click(within(dialog).getByRole("button", { name: "Terminé" }));

    // Clic sur une pastille : recherche de l'étiquette.
    await fireEvent.click(within(all).getByRole("button", { name: /Projet/ }));
    await waitFor(() =>
      expect(api.searchMessages).toHaveBeenCalledWith(
        'étiquette:"Projet"',
        { kind: "all" },
        expect.any(Number),
        0,
        expect.any(Number),
      ),
    );
    search.close();
  });

  it("étiqueter est désactivé, avec une explication, si le serveur refuse les étiquettes", async () => {
    const folders = vi.mocked(api.listFolders).getMockImplementation();
    vi.mocked(api.listFolders).mockResolvedValue([
      {
        id: 5,
        name: "INBOX",
        leaf: "INBOX",
        depth: 0,
        indent: 0,
        label: "INBOX",
        role: "inbox",
        selectable: true,
        total: 3,
        unread: 1,
        labels_refused: true,
      },
    ]);
    try {
      render(App);
      const list = await screen.findByRole("listbox", { name: "Conversations" });
      await fireEvent.click(await within(list).findByText("Sujet 1"));
      const reader = await screen.findByRole("article", { name: "Conversation" });
      const toolbar = within(reader).getByRole("toolbar", {
        name: "Actions sur la conversation",
      });
      await waitFor(() => expect(api.listFolders).toHaveBeenCalled());
      await fireEvent.pointerDown(within(toolbar).getByRole("button", { name: "Plus…" }), {
        button: 0,
        pointerType: "mouse",
      });
      const menu = await screen.findByRole("menu", { name: "Plus…" });
      const item = within(menu).getByRole("menuitem", { name: /^Étiqueter…/ });
      await waitFor(() => expect(item).toHaveAttribute("data-disabled"));
      expect(item).toHaveAttribute(
        "title",
        "Étiqueter… — Ce serveur ne garde pas les étiquettes dans ce dossier.",
      );
    } finally {
      if (folders) vi.mocked(api.listFolders).mockImplementation(folders);
    }
  });

  it("à l'impression, le corps garde la largeur mesurée à l'écran", async () => {
    render(App);
    await waitFor(() => expect(api.listConversations).toHaveBeenCalled());
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await fireEvent.click(await within(list).findByText("Sujet 1"));
    const frame = await screen.findByTitle("Contenu du message");
    Object.defineProperty(frame, "clientWidth", { configurable: true, value: 640 });
    window.dispatchEvent(new Event("beforeprint"));
    // Largeur fixée : la hauteur annoncée par l'agent reste juste, rien
    // n'est coupé sur le papier.
    expect(frame.style.width).toBe("640px");
    window.dispatchEvent(new Event("afterprint"));
    expect(frame.style.width).toBe("");
  });

  it("actions au clavier : e, s, x, puis annulation par z", async () => {
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 1");
    await fireEvent.keyDown(window, { key: "e" });
    await waitFor(() =>
      expect(api.performAction).toHaveBeenCalledWith(
        [1],
        { kind: "unified", role: "inbox" },
        { kind: "archive" },
      ),
    );
    const status = await screen.findByText("Archivé.");
    expect(status.closest("[role=status]")).not.toBeNull();
    await fireEvent.keyDown(window, { key: "z" });
    await waitFor(() => expect(api.undoActions).toHaveBeenCalledWith([101]));
    expect(await screen.findByText("Action annulée.")).toBeInTheDocument();

    // s : suivre ; Maj+I : marquer comme lu.
    await fireEvent.keyDown(window, { key: "s" });
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([1], expect.anything(), {
        kind: "mark_flagged",
        value: true,
      }),
    );
    await fireEvent.keyDown(window, { key: "I", shiftKey: true });
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([1], expect.anything(), {
        kind: "mark_seen",
        value: true,
      }),
    );

    // x : sélection multiple, puis # sur les conversations cochées.
    await fireEvent.keyDown(window, { key: "x" });
    await fireEvent.keyDown(window, { key: "j" });
    await fireEvent.keyDown(window, { key: "x" });
    expect(await screen.findByText("2 sélectionnée(s)")).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "#", shiftKey: true });
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([1, 2], expect.anything(), {
        kind: "delete",
      }),
    );
  });

  it("propose un dossier spécial sous son nom traduit", async () => {
    vi.mocked(api.listFolders).mockResolvedValue([
      {
        id: 5,
        name: "INBOX",
        leaf: "INBOX",
        depth: 0,
        indent: 0,
        label: "INBOX",
        role: "inbox",
        selectable: true,
        total: 3,
        unread: 1,
        labels_refused: false,
      },
      {
        id: 9,
        name: "Trash",
        leaf: "Trash",
        depth: 0,
        indent: 0,
        label: "Trash",
        role: "trash",
        selectable: true,
        total: 0,
        unread: 0,
        labels_refused: false,
      },
    ]);
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 1");
    await fireEvent.keyDown(window, { key: "v" });
    const picker = await screen.findByRole("dialog", { name: "Déplacer vers…" });
    expect(await within(picker).findByText("Corbeille")).toBeInTheDocument();
    expect(within(picker).queryByText("Trash")).toBeNull();
    const input = within(picker).getByPlaceholderText("Rechercher un dossier…");
    // Trouvé par son libellé comme par son nom sur le serveur.
    await fireEvent.input(input, { target: { value: "trash" } });
    expect(await within(picker).findByText("Corbeille")).toBeInTheDocument();
    await fireEvent.input(input, { target: { value: "corb" } });
    await fireEvent.click(await within(picker).findByText("Corbeille"));
    expect(await screen.findByText("Déplacé vers « Corbeille ».")).toBeInTheDocument();
  });

  it("v ouvre le choix du dossier et déplace", async () => {
    vi.mocked(api.listFolders).mockResolvedValue([
      {
        id: 5,
        name: "INBOX",
        leaf: "INBOX",
        depth: 0,
        indent: 0,
        label: "INBOX",
        role: "inbox",
        selectable: true,
        total: 3,
        unread: 1,
        labels_refused: false,
      },
      {
        id: 7,
        name: "Projets",
        leaf: "Projets",
        depth: 0,
        indent: 0,
        label: "Projets",
        role: "normal",
        selectable: true,
        total: 0,
        unread: 0,
        labels_refused: false,
      },
    ]);
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 1");
    await fireEvent.keyDown(window, { key: "v" });
    const picker = await screen.findByRole("dialog", { name: "Déplacer vers…" });
    // Fermeture à la souris, puis réouverture.
    await fireEvent.click(within(picker).getByRole("button", { name: "Fermer" }));
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Déplacer vers…" })).toBeNull(),
    );
    await fireEvent.keyDown(window, { key: "v" });
    const reopened = await screen.findByRole("dialog", { name: "Déplacer vers…" });
    // Saisie au clavier, flèches puis Entrée (le dossier où se trouve déjà
    // la conversation est exclu ; « Nouveau dossier… » vient en dernier).
    expect(within(reopened).queryByText("INBOX")).toBeNull();
    const input = within(reopened).getByPlaceholderText("Rechercher un dossier…");
    await fireEvent.input(input, { target: { value: "proj" } });
    await within(reopened).findByText("Projets");
    await fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(within(reopened).getByRole("option", { name: "Nouveau dossier…" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await fireEvent.keyDown(input, { key: "ArrowUp" });
    expect(within(reopened).getByRole("option", { name: "Projets" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([1], expect.anything(), {
        kind: "move",
        mailbox: 7,
      }),
    );
    expect(await screen.findByText("Déplacé vers « Projets ».")).toBeInTheDocument();
  });

  it("« Déplacer vers… » crée un dossier et y déplace la conversation, en un geste", async () => {
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 1");
    await fireEvent.keyDown(window, { key: "v" });
    const picker = await screen.findByRole("dialog", { name: "Déplacer vers…" });
    // Le nom cherché sans résultat devient le nom proposé.
    await fireEvent.input(within(picker).getByPlaceholderText("Rechercher un dossier…"), {
      target: { value: "Factures" },
    });
    await fireEvent.click(await within(picker).findByText("Nouveau dossier…"));
    const dialog = await screen.findByRole("dialog", { name: "Nouveau dossier" });
    expect(screen.queryByRole("dialog", { name: "Déplacer vers…" })).toBeNull();
    expect(within(dialog).getByLabelText("Nom du dossier")).toHaveValue("Factures");
    await fireEvent.click(within(dialog).getByRole("button", { name: "Créer et déplacer" }));
    await waitFor(() => expect(api.createFolder).toHaveBeenCalledWith(1, "Factures", null));
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([1], expect.anything(), {
        kind: "move",
        mailbox: 15,
      }),
    );
    expect(await screen.findByText("Déplacé vers « Factures ».")).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "Nouveau dossier" })).toBeNull();
    // Annulable comme tout déplacement (le dossier créé reste).
    await fireEvent.click(screen.getByRole("button", { name: /^Annuler/ }));
    await waitFor(() => expect(api.undoActions).toHaveBeenCalledWith([101]));
    expect(await screen.findByText("Action annulée.")).toBeInTheDocument();
  });

  it("« Nouveau dossier… » ne reprend pas le nom d'un dossier existant cherché", async () => {
    vi.mocked(api.listFolders).mockResolvedValue([
      {
        id: 5,
        name: "INBOX",
        leaf: "INBOX",
        depth: 0,
        indent: 0,
        label: "INBOX",
        role: "inbox",
        selectable: true,
        total: 3,
        unread: 1,
        labels_refused: false,
      },
      {
        id: 7,
        name: "Projets",
        leaf: "Projets",
        depth: 0,
        indent: 0,
        label: "Projets",
        role: "normal",
        selectable: true,
        total: 0,
        unread: 0,
        labels_refused: false,
      },
    ]);
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 1");
    await fireEvent.keyDown(window, { key: "v" });
    const picker = await screen.findByRole("dialog", { name: "Déplacer vers…" });
    await fireEvent.input(within(picker).getByPlaceholderText("Rechercher un dossier…"), {
      target: { value: "projets" },
    });
    await within(picker).findByText("Projets");
    await fireEvent.click(within(picker).getByText("Nouveau dossier…"));
    const dialog = await screen.findByRole("dialog", { name: "Nouveau dossier" });
    expect(within(dialog).getByLabelText("Nom du dossier")).toHaveValue("");
  });

  it("dossier créé mais pas encore relu : rien n'est déplacé, l'utilisateur est prévenu", async () => {
    vi.mocked(api.createFolder).mockResolvedValueOnce(null);
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 1");
    await fireEvent.keyDown(window, { key: "v" });
    const picker = await screen.findByRole("dialog", { name: "Déplacer vers…" });
    await fireEvent.click(await within(picker).findByText("Nouveau dossier…"));
    const dialog = await screen.findByRole("dialog", { name: "Nouveau dossier" });
    await fireEvent.input(within(dialog).getByLabelText("Nom du dossier"), {
      target: { value: "Factures" },
    });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Créer et déplacer" }));
    expect(
      await screen.findByText(
        "Dossier « Factures » créé. Choisissez-le dans « Déplacer vers… » pour y déplacer les messages.",
      ),
    ).toBeInTheDocument();
    expect(vi.mocked(api.performAction).mock.calls.some(([, , a]) => a.kind === "move")).toBe(
      false,
    );
  });

  it("actions à la souris : barre d'outils, boutons de ligne, menu contextuel", async () => {
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 1");

    // Bouton de ligne : vise cette ligne, sans ouvrir la conversation.
    const row3 = within(list).getByText("Sujet 3").closest("[role=option]") as HTMLElement;
    // Visibles au survol seulement (souris) : hors de l'arbre accessible.
    await fireEvent.click(
      await within(row3).findByRole("button", { name: "Archiver", hidden: true }),
    );
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([3], expect.anything(), {
        kind: "archive",
      }),
    );
    expect(screen.queryByRole("article", { name: "Conversation" })).toBeNull();
    // Bascule selon l'état : la conversation 1 est non lue.
    const row1 = within(list).getByText("Sujet 1").closest("[role=option]") as HTMLElement;
    expect(
      within(row1).getByRole("button", { name: "Marquer comme lu", hidden: true }),
    ).toBeInTheDocument();

    // Menu contextuel : clic droit sur une ligne.
    const row2 = within(list).getByText("Sujet 2").closest("[role=option]") as HTMLElement;
    await fireEvent.contextMenu(row2);
    const menu = await screen.findByRole("menu", { name: "Actions sur la conversation" });
    expect(within(menu).getByText("Ouvrir la conversation")).toBeInTheDocument();
    expect(within(menu).getByText("Déplacer vers…")).toBeInTheDocument();
    await fireEvent.click(within(menu).getByText("Supprimer"));
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([2], expect.anything(), {
        kind: "delete",
      }),
    );

    // Barre d'actions de la vue de lecture.
    await fireEvent.click(within(row1).getByText("Sujet 1"));
    const reader = await screen.findByRole("article", { name: "Conversation" });
    const toolbar = within(reader).getByRole("toolbar", { name: "Actions sur la conversation" });
    await fireEvent.click(within(toolbar).getByRole("button", { name: "Archiver" }));
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([1], expect.anything(), {
        kind: "archive",
      }),
    );
  });

  it("barre d'actions du mail ouvert : boutons libellés, infobulles et menu « Plus… »", async () => {
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await fireEvent.click(await within(list).findByText("Sujet 1"));
    const reader = await screen.findByRole("article", { name: "Conversation" });
    const toolbar = within(reader).getByRole("toolbar", { name: "Actions sur la conversation" });
    const expected = [
      ["Répondre", "Répondre — R"],
      ["Répondre à tous", "Répondre à tous — A"],
      ["Transférer", "Transférer — F"],
      ["Archiver", "Archiver — E"],
      ["Supprimer", "Supprimer — #"],
    ] as const;
    for (const [name, tooltip] of expected) {
      const button = await within(toolbar).findByRole("button", { name });
      // Libellé écrit à côté de l'icône, pas seulement une infobulle.
      expect(button).toHaveTextContent(name);
      expect(button).toHaveAttribute("title", tooltip);
    }

    expect(within(reader).getByRole("button", { name: "Retour à la liste" })).toHaveAttribute(
      "title",
      "Retour à la liste — Échap",
    );

    // Actions secondaires dans « Plus… », raccourci affiché à droite.
    const more = within(toolbar).getByRole("button", { name: "Plus…" });
    expect(more).toHaveAttribute("aria-haspopup", "menu");
    await fireEvent.pointerDown(more, { button: 0, pointerType: "mouse" });
    const menu = await screen.findByRole("menu", { name: "Plus…" });
    expect(within(menu).getByRole("menuitem", { name: /^Marquer comme lu/ })).toHaveTextContent(
      "Maj+I",
    );
    expect(within(menu).getByRole("menuitem", { name: /^Déplacer vers…/ })).toBeInTheDocument();
    expect(
      within(menu).getByRole("menuitem", { name: /^Conversation suivante/ }),
    ).toBeInTheDocument();
    await fireEvent.click(within(menu).getByRole("menuitem", { name: /^Suivre/ }));
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([1], expect.anything(), {
        kind: "mark_flagged",
        value: true,
      }),
    );

    // Répondre ouvre l'éditeur sur le dernier message.
    await fireEvent.click(within(toolbar).getByRole("button", { name: "Répondre" }));
    expect(await screen.findByRole("dialog", { name: "Répondre" })).toBeInTheDocument();
    expect(api.prepareCompose).toHaveBeenCalledWith(1, "reply", 10, expect.any(String));
  });

  it("liste : cases à cocher, barre d'actions groupées et actions au survol", async () => {
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 1");
    const row = (n: number) =>
      within(list).getByText(`Sujet ${n}`).closest("[role=option]") as HTMLElement;

    // Survol : archiver, supprimer, lu / non lu (rien d'autre).
    const quick = within(row(2)).getByRole("toolbar", { hidden: true });
    expect(
      within(quick)
        .getAllByRole("button", { hidden: true })
        .map((b) => b.getAttribute("aria-label")),
    ).toEqual(["Archiver", "Supprimer", "Marquer comme non lu"]);
    expect(within(quick).getByRole("button", { name: "Archiver", hidden: true })).toHaveAttribute(
      "title",
      "Archiver — E",
    );

    // Cocher deux lignes n'ouvre aucune conversation.
    expect(screen.queryByRole("toolbar", { name: "Actions sur la sélection" })).toBeNull();
    await fireEvent.click(
      within(row(1)).getByRole("checkbox", { name: "Sélectionner « Sujet 1 »" }),
    );
    await fireEvent.click(
      within(row(3)).getByRole("checkbox", { name: "Sélectionner « Sujet 3 »" }),
    );
    expect(screen.queryByRole("article", { name: "Conversation" })).toBeNull();
    expect(within(row(1)).getByRole("checkbox")).toBeChecked();
    expect(within(row(2)).getByRole("checkbox")).not.toBeChecked();

    // Barre groupée : nombre de sélectionnées, actions libellées.
    const bulk = await screen.findByRole("region", { name: "Sélection" });
    expect(bulk).toHaveTextContent("2 sélectionnée(s)");
    const bar = within(bulk).getByRole("toolbar", { name: "Actions sur la sélection" });
    expect(within(bar).getByRole("button", { name: "Marquer comme lu" })).toHaveAttribute(
      "title",
      "Marquer comme lu — Maj+I",
    );
    await fireEvent.click(within(bar).getByRole("button", { name: "Archiver" }));
    await waitFor(() =>
      expect(api.performAction).toHaveBeenLastCalledWith([1, 3], expect.anything(), {
        kind: "archive",
      }),
    );
    await waitFor(() => expect(screen.queryByRole("region", { name: "Sélection" })).toBeNull());

    // Tout désélectionner.
    await fireEvent.click(within(row(2)).getByRole("checkbox"));
    const again = await screen.findByRole("region", { name: "Sélection" });
    await fireEvent.click(within(again).getByRole("button", { name: "Tout désélectionner" }));
    expect(within(row(2)).getByRole("checkbox")).not.toBeChecked();
    expect(screen.queryByRole("region", { name: "Sélection" })).toBeNull();
  });

  it("menu contextuel : actions de la barre, raccourci à droite, répondre depuis la liste", async () => {
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await within(list).findByText("Sujet 2");
    const row2 = within(list).getByText("Sujet 2").closest("[role=option]") as HTMLElement;
    await fireEvent.contextMenu(row2);
    const menu = await screen.findByRole("menu", { name: "Actions sur la conversation" });
    const items = within(menu).getAllByRole("menuitem");
    expect(items.map((i) => i.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      "Ouvrir la conversation Entrée",
      "Répondre R",
      "Répondre à tous A",
      "Transférer F",
      "Créer un événement",
      "Créer une tâche",
      "Archiver E",
      "Supprimer #",
      "Marquer comme non lu Maj+U",
      "Suivre S",
      "Étiqueter… L",
      "Déplacer vers… V",
      "Ajouter au carnet d'adresses",
    ]);
    // Groupes séparés comme dans la barre, puis l'expéditeur.
    expect(within(menu).getAllByRole("separator")).toHaveLength(4);

    // Répondre depuis la liste : ouvre la conversation, puis l'éditeur.
    await fireEvent.click(within(menu).getByRole("menuitem", { name: /^Répondre R/ }));
    expect(await screen.findByRole("dialog", { name: "Répondre" })).toBeInTheDocument();
    expect(api.prepareCompose).toHaveBeenCalledWith(1, "reply", 20, expect.any(String));
    expect(screen.getByRole("article", { name: "Conversation" })).toBeInTheDocument();
  });

  it("le nom d'une personne ouvre son menu : ajouter au carnet, ou voir le contact", async () => {
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });
    await fireEvent.click(await within(list).findByText("Sujet 1"));
    const reader = await screen.findByRole("article", { name: "Conversation" });

    // Expéditeur inconnu du carnet : l'ajouter, fiche pré-remplie.
    const sender = await within(reader).findByRole("button", {
      name: "Actions pour Expéditeur 1",
    });
    expect(sender).toHaveAttribute("title", "e1@example.com");
    await fireEvent.pointerDown(sender, { button: 0, pointerType: "mouse" });
    await fireEvent.click(
      await screen.findByRole("menuitem", { name: "Ajouter au carnet d'adresses" }),
    );
    const form = await screen.findByRole("dialog", { name: "Nouveau contact" });
    expect(within(form).getByDisplayValue("Expéditeur 1")).toBeInTheDocument();
    expect(within(form).getByDisplayValue("e1@example.com")).toBeInTheDocument();
    await fireEvent.click(within(form).getByRole("button", { name: "Annuler" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    // Destinataire déjà dans le carnet : sa fiche, sans pastille (seul un
    // expéditeur authentifié la reçoit).
    const known = within(reader).getByRole("button", { name: "Actions pour Alice" });
    expect(within(known).queryByTitle("Dans vos contacts")).toBeNull();
    await fireEvent.pointerDown(known, { button: 0, pointerType: "mouse" });
    await fireEvent.click(await screen.findByRole("menuitem", { name: "Voir le contact" }));
    await waitFor(() => expect(app.view).toBe("contacts"));
    await waitFor(() => expect(contacts.selectedId).toBe(4));
    app.showMail();
  });

  it("la pastille « Dans vos contacts » suit l'état reçu ; un échec affiche un avertissement", async () => {
    render(App);
    const list = await screen.findByRole("listbox", { name: "Conversations" });

    // Contact du carnet authentifié : pastille.
    await fireEvent.click(await within(list).findByText("Sujet 3"));
    let reader = await screen.findByRole("article", { name: "Conversation" });
    const trusted = await within(reader).findByRole("button", {
      name: "Actions pour Expéditeur 3 (Dans vos contacts)",
    });
    expect(within(trusted).getByTitle("Dans vos contacts")).toBeInTheDocument();
    expect(within(reader).queryByText("Expéditeur non vérifié")).toBeNull();

    // Échec : avertissement visible, sans pastille.
    await fireEvent.click(within(list).getByText("Sujet 2"));
    reader = await screen.findByRole("article", { name: "Conversation" });
    const unverified = await within(reader).findByRole("button", {
      name: "Actions pour Expéditeur 2 (Expéditeur non vérifié)",
    });
    expect(within(unverified).queryByTitle("Dans vos contacts")).toBeNull();
    expect(within(unverified).getByText("Expéditeur non vérifié")).toBeVisible();
    // Explication au survol de tout le nom, et pour les lecteurs d'écran.
    expect(unverified).toHaveAttribute("title", expect.stringContaining("e2@example.com"));
    expect(unverified).toHaveAccessibleDescription(/Méfiez-vous des liens/);

    // Sans verdict : ni pastille, ni avertissement.
    await fireEvent.click(within(list).getByText("Sujet 1"));
    reader = await screen.findByRole("article", { name: "Conversation" });
    await within(reader).findByRole("button", { name: "Actions pour Expéditeur 1" });
    expect(within(reader).queryByTitle("Dans vos contacts")).toBeNull();
    expect(within(reader).queryByText("Expéditeur non vérifié")).toBeNull();
  });
});
