# Premiers pas

[← Documentation technique](README.md)

## 1. Installer

Prérequis :

- **Rust** via rustup de préférence : la version de la CI et ses
  composants (`rustfmt`, `clippy`, `llvm-tools-preview`) sont installés
  d'eux-mêmes à la première commande `cargo` du dépôt
  (`rust-toolchain.toml` ; avec `RUSTUP_AUTO_INSTALL=0`, lancer
  `rustup toolchain install` dans le dépôt). Sans rustup, Rust du système (≥ 1.90, idéalement
  la version de `rust-toolchain.toml`), avec `llvm-cov` et `llvm-profdata`
  de même version majeure que `rustc` ;
- outils cargo : `cargo install --locked cargo-nextest cargo-deny cargo-llvm-cov`
  (versions de la CI : entrées `tool:` de `.github/workflows/ci.yml`) ;
- **Node** ≥ 22 et **pnpm** 10 ;
- **Docker** (tests d'intégration et e2e) ;
- dépendances système de Tauri. Linux (Debian, Ubuntu) :
  `libwebkit2gtk-4.1-dev libsoup-3.0-dev libayatana-appindicator3-dev
  librsvg2-dev libdbus-1-dev patchelf`, plus `desktop-file-utils` et
  `appstream` pour `check-packaging.sh`. Windows : WebView2 (fourni par
  Windows 10/11) et les outils de compilation MSVC.

Puis :

```sh
git clone git@github.com:gbourquet/norelly.git
cd norelly
pnpm -C app install
```

## 2. Lancer

```sh
pnpm -C app tauri dev
```

L'application démarre avec un profil réel (dossier de données de
l'utilisateur). « Se connecter avec Google » n'apparaît que si les
identifiants du client Google sont fournis à la compilation
(`NORELLY_GOOGLE_CLIENT_ID=… NORELLY_GOOGLE_CLIENT_SECRET=… pnpm -C app
tauri dev`, valeurs de la console Google Cloud du projet) ; sans eux, une
adresse Gmail passe par le mot de passe d'application (ADR-013). Pour essayer sans compte personnel, lancez Dovecot et
Mailpit en local comme le font les e2e, ou utilisez un compte de test
dédié (jamais un compte personnel dans les tests).

Le lancement de développement utilise le même dossier de données que la
version installée, donc la même instance unique (ADR-006) : si Norelly
installé est ouvert, `pnpm -C app tauri dev` ramène sa fenêtre et se
termine aussitôt. Fermez d'abord la version installée.

Les outils de développement de la vue s'ouvrent par le clic droit
« Inspecter l'élément » : le raccourci Ctrl+Maj+I que Tauri ajoute en
développement passe par une commande du noyau que la fenêtre n'a pas le
droit d'appeler ([sécurité](securite.md#application-tauri)).

## 3. Tester

| Quoi | Commande |
|---|---|
| Vérifications rapides (sans Docker) | `./scripts/check.sh` |
| Tout, avec Docker | `./scripts/check.sh full` |
| Tests Rust | `cargo nextest run --workspace` |
| Tests d'intégration | `cargo nextest run --workspace --profile integration` |
| Tests front | `pnpm -C app test` |
| End-to-end et captures de la documentation | `pnpm -C app e2e` |
| Documentation (liens, pages, captures, aide-mémoire) | `./scripts/check-docs.sh` |
| Bancs (liste et recherche, 50k) | `cargo bench -p norelly-sqlite -- --test` |
| Format | `cargo fmt --all`, `pnpm -C app format` |

Avant toute PR : `./scripts/check.sh full` doit passer.

## 4. Ajouter une commande IPC, pas à pas

Exemple : une commande `mark_all_read(account, mailbox)`.

1. **Domaine d'abord (si une règle est en jeu).** Si la commande porte une
   règle métier, elle vit dans `crates/domain` (test rouge, puis code), et
   le cas d'usage dans `crates/application`. La commande Tauri ne fait que
   revalider, appeler et traduire les erreurs.
2. **Test rouge de la commande** dans `app/src-tauri/src/command_tests.rs`,
   avec l'application factice :

   ```rust
   #[tokio::test]
   async fn mark_all_read_revalidates_and_marks() {
       let t = test_app().await;
       // entrée invalide : code d'erreur, jamais de texte
       assert_eq!(
           code(mark_all_read(t.state(), 0, 1).await),
           (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
       );
       // cas nominal…
   }
   ```

   Lancer `cargo nextest run -p norelly-app mark_all_read` : il doit
   échouer sur une assertion (écrire d'abord une version vide de la
   commande qui compile, si besoin).
3. **Types** dans `app/src-tauri/src/ipc.rs` : DTO `#[derive(Serialize,
   Deserialize, Type)]`, nouveau code d'erreur dans `ErrorCodeDto` ou champ
   dans `FieldDto` si nécessaire. Aucun texte pour l'utilisateur.
4. **La commande**, dans le module concerné (`reading.rs`, `actions.rs`…) :

   ```rust
   #[tauri::command]
   #[specta::specta]
   pub async fn mark_all_read(
       state: State<'_, AppState>,
       account: u32,
       mailbox: u32,
   ) -> Result<(), IpcError> {
       let account = AccountId::new(i64::from(account))
           .map_err(|_| IpcError::invalid(FieldDto::Account))?;
       // … revalidation par le domaine, appel du cas d'usage
       Ok(())
   }
   ```

5. **Enregistrement**, à trois endroits (le test `acl_tests` échoue si l'un
   manque) :
   - `app/src-tauri/src/lib.rs`, dans `collect_commands![…]` ;
   - `app/src-tauri/ipc-commands.rs` (`APP_COMMANDS`) ;
   - `app/src-tauri/permissions/main-window.toml` (`allow-mark-all-read`).
6. **Bindings** : `./scripts/gen-bindings.sh`, puis commiter
   `app/src/lib/ipc/bindings.ts` (le test `bindings_are_up_to_date` échoue
   sinon).
7. **Enveloppe TypeScript** dans `app/src/lib/ipc/api.ts` :

   ```ts
   markAllRead: (account: number, mailbox: number): Promise<void> =>
     unwrap(commands.markAllRead(account, mailbox)).then(() => undefined),
   ```

8. **Interface** : test Vitest rouge (état ou composant), puis le code.
   Nouvelle action utilisateur = nouvelle **commande du registre**
   (`registerAppCommands`, `app/src/lib/app.svelte.ts`) avec libellé et
   mots-clés dans `app/messages/fr.json` **et** `en.json`, et une ligne dans
   `docs/utilisateur/{fr,en}/shortcuts.md` (vérifié par
   `app/src/docs.test.ts`). Elle doit aussi avoir un **élément visible à la
   souris** (aucune action réservée au clavier) : l'ajouter à la zone qui
   convient dans `app/src/lib/visible-actions.ts` (barre du message ouvert
   ou « Plus… », survol d'une ligne, menu contextuel, barre de sélection),
   ou au menu « ⋯ » des comptes (`Sidebar.svelte`). Libellé et infobulle
   « Libellé — Touche » viennent du registre (`describeCommand`). Nouveau
   code d'erreur : son texte dans `app/src/lib/errors.ts` et les catalogues.
9. **Vérifier** : `./scripts/check.sh`, puis l'écran lui-même
   (`pnpm -C app tauri dev`) : capture d'écran relue (alignement,
   encombrement, libellés tronqués, survol, menus, thème sombre).

## 5. Ajouter une migration SQLite, pas à pas

Exemple : une colonne `mailboxes.color`.

1. **Test rouge** dans `crates/adapters/sqlite` : le comportement attendu
   (lecture et écriture de la couleur par le port concerné), et, si des
   données existantes doivent être transformées, un test de montée de
   version qui part de la version précédente avec des données.
2. **Nouveau fichier** `crates/adapters/sqlite/migrations/0011_mailbox_color.sql`,
   commenté en tête (version, raison) :

   ```sql
   -- Version 11 : couleur des dossiers.
   ALTER TABLE mailboxes ADD COLUMN color TEXT;
   ```

   **Ne jamais modifier une migration déjà publiée** : toujours en ajouter
   une.
3. **Déclarer** la migration à la fin de `migrations()` dans
   `crates/adapters/sqlite/src/lib.rs` :

   ```rust
   M::up(include_str!("../migrations/0011_mailbox_color.sql")),
   ```

4. **Code** : requêtes avec paramètres liés uniquement (`?1`, `:nom`) ; une
   constante interpolée porte `-- sql-const` (vérifié par
   `scripts/check-sql.sh`).
5. **Vérifier** : `migrations_are_valid` et
   `upgrade_from_every_previous_version_keeps_data` passent
   (`cargo nextest run -p norelly-sqlite`), puis `./scripts/check.sh`.
6. **Documenter** la migration dans [donnees.md](donnees.md#migrations).

## 6. Proposer la modification

Voir [CONTRIBUTING.md](../../CONTRIBUTING.md) : branche `<zone>/<sujet>`,
commits atomiques `<zone>: <résumé>`, PR vers `master` ; seul le mainteneur
merge.
