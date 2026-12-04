// Configuration WebdriverIO des tests end-to-end (ADR-007), exécutée dans le
// conteneur e2e (voir run.sh) : tauri-driver pilote l'application via
// WebKitWebDriver.
import { spawn } from "node:child_process";
import { readdir, readlink, realpath } from "node:fs/promises";
import net from "node:net";

const application = process.env.NORELLY_APP_BINARY;
if (!application) throw new Error("NORELLY_APP_BINARY non défini (lancer via pnpm -C app e2e)");

let tauriDriver;

/** Attend qu'un port local accepte les connexions. */
async function waitForPort(port, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const ok = await new Promise((resolve) => {
      const socket = net.connect(port, "127.0.0.1");
      socket.once("connect", () => {
        socket.destroy();
        resolve(true);
      });
      socket.once("error", () => resolve(false));
    });
    if (ok) return;
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error(`aucun pilote ne répond sur le port ${port}`);
}

/** Un processus de l'application tourne-t-il encore ? (Linux : `/proc`.)
 * Un binaire recompilé pendant qu'il tournait apparaît suivi de
 * « (deleted) » : c'est encore l'application. */
async function applicationRunning(binary) {
  const replaced = `${binary} (deleted)`;
  let entries;
  try {
    entries = await readdir("/proc");
  } catch {
    return false;
  }
  for (const pid of entries) {
    if (!/^\d+$/.test(pid)) continue;
    try {
      const exe = await readlink(`/proc/${pid}/exe`);
      if (exe === binary || exe === replaced) return true;
    } catch {
      // Processus terminé entre-temps, ou d'un autre utilisateur.
    }
  }
  return false;
}

/** Attend la fin de l'application de la session précédente : instance
 * unique (ADR-006), une instance qui répond encore ramènerait sa fenêtre
 * et la nouvelle se terminerait aussitôt. */
async function waitForApplicationExit(timeoutMs) {
  const binary = await realpath(application);
  const deadline = Date.now() + timeoutMs;
  while (await applicationRunning(binary)) {
    if (Date.now() >= deadline)
      throw new Error("l'application de la session précédente tourne encore");
    await new Promise((r) => setTimeout(r, 200));
  }
}

/** Attend la fin d'un processus enfant, au plus `timeoutMs`. */
function waitForChildExit(child, timeoutMs) {
  if (!child || child.exitCode !== null || child.signalCode !== null) return Promise.resolve();
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, timeoutMs);
    child.once("exit", () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

export const config = {
  runner: "local",
  specs: ["./specs/**/*.e2e.mjs"],
  maxInstances: 1,
  hostname: "127.0.0.1",
  port: 4444,
  capabilities: [{ maxInstances: 1, "tauri:options": { application } }],
  logLevel: "warn",
  bail: 0,
  waitforTimeout: 20000,
  connectionRetryTimeout: 120000,
  connectionRetryCount: 1,
  framework: "mocha",
  reporters: ["spec"],
  mochaOpts: { ui: "bdd", timeout: 240000 },

  beforeSession: async () => {
    await waitForApplicationExit(20000);
    tauriDriver = spawn("tauri-driver", [], { stdio: ["ignore", "inherit", "inherit"] });
    await waitForPort(4444, 20000);
    // tauri-driver écoute avant que son pilote natif (WebKitWebDriver, port
    // 4445) soit prêt : une session ouverte trop tôt échoue sur « Connection
    // refused ».
    await waitForPort(4445, 20000);
  },

  // Profil neuf : la question des mises à jour du premier lancement est
  // posée ; on y répond « Non » avant les scénarios. Absente
  // (déjà répondue dans ce profil) : rien à faire.
  before: async () => {
    const { $ } = await import("@wdio/globals");
    const dialog = $('//*[@role="dialog"][.//*[normalize-space()="Mises à jour"]]');
    try {
      await dialog.waitForDisplayed({ timeout: 5000 });
    } catch {
      return;
    }
    await dialog.$("button=Non").click();
    await dialog.waitForDisplayed({ reverse: true, timeout: 10000 });
  },

  // Le pilote et l'application sont attendus : le scénario suivant ne
  // démarre qu'une fois l'instance précédente terminée.
  afterSession: async () => {
    tauriDriver?.kill();
    await waitForChildExit(tauriDriver, 10000);
    await waitForApplicationExit(20000);
  },
};
