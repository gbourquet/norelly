#!/usr/bin/env bash
# Tests end-to-end (tauri-driver + WebdriverIO), lancés par `pnpm -C app e2e`.
#
# - Construit l'image e2e/Dockerfile (WebKitWebDriver n'est pas disponible
#   sur toutes les distributions ; Ubuntu 24.04 le fournit).
# - Construit l'application dans le conteneur (accès réseau pour crates.io).
# - Démarre, sur un réseau Docker interne sans accès extérieur, Dovecot
#   (IMAP, imap.norelly.test) et Mailpit (SMTP, smtp.norelly.test), avec des
#   certificats autosignés générés pour l'occasion.
# - Démarre un faux serveur IMAP de Google (second Dovecot, alias
#   imap.gmail.com sur le réseau interne) dont le certificat est signé par
#   une autorité de test, limitée à gmail.com et générée pour l'occasion.
#   Seul le conteneur des scénarios fait confiance à cette autorité
#   (SSL_CERT_FILE, à la place des autorités du système : le réseau est
#   sans Internet). Un compte Google n'est reconnu que joint sans exception
#   de certificat : les certificats autosignés ci-dessus ne le permettent
#   pas.
# - Lance les scénarios sur ce réseau interne (dépôt monté en lecture
#   seule, seul un dossier de captures en écriture), avec Xvfb, D-Bus et
#   GNOME Keyring.
# - Produit les captures d'écran de la documentation utilisateur
#   (e2e/captures), recopiées dans docs/utilisateur/<langue>/captures.
# - Démarre un faux serveur CardDAV (carddav.norelly.test, e2e/carddav.mjs,
#   qui sert aussi l'agenda en ligne, e2e/caldav.mjs)
#   dont le certificat est signé par une seconde autorité de test, limitée
#   à ce nom et générée pour l'occasion ; elle rejoint la première dans
#   SSL_CERT_FILE. La synchronisation du carnet n'admet aucune exception de
#   certificat.
# - Démarre aussi un serveur canari (canary.norelly.test, e2e/canary.mjs) :
#   les scénarios de lecture vérifient qu'il ne reçoit aucune requête.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(pwd)

image="norelly-e2e:$(sha256sum app/e2e/Dockerfile | cut -c1-12)"
run_id="norelly-e2e-$$"
network="$run_id"
cache="${XDG_CACHE_HOME:-$HOME/.cache}/norelly-e2e"
# Dossier de build propre à cette copie de travail (toutes sont montées sur
# /work) ; seules les archives .crate et l'index du registre de cargo sont
# partagés (docs/technique/tests.md, « Cache de build »).
target=$(app/e2e/target-name.sh "$root")
password="mot-de-passe-de-test"
# Images figées par empreinte (chaîne d'approvisionnement).
dovecot_image="dovecot/dovecot:2.4.5@sha256:43c14def08a57f25107593cbcf64a0a6fbae84a7b9de7aa038513c9b21e91914"
mailpit_image="axllent/mailpit:v1.33.0@sha256:9b3a463be15354c0f0eba91697d80e3e0d8a5623ef0e627cacc836bc17fd5231"
workdir=$(mktemp -d)

cleanup() {
  docker rm -f "$run_id-imap" "$run_id-gmail" "$run_id-smtp" "$run_id-canary" "$run_id-carddav" >/dev/null 2>&1 || true
  docker network rm "$network" >/dev/null 2>&1 || true
  rm -rf "$workdir"
}
trap cleanup EXIT

if [ ! -d app/node_modules ]; then
  echo "Dépendances du front absentes : lancer d'abord pnpm -C app install" >&2
  exit 1
fi

# Cache de build (monté dans le conteneur) : une configuration de cargo
# n'y a pas sa place, elle pourrait lancer un programme (rustc-wrapper,
# runner) aux étapes suivantes. La CI ne garde d'une exécution à l'autre
# que le dossier de build et les archives .crate.
if compgen -G "$cache/cargo/config*" >/dev/null; then
  echo "Configuration cargo inattendue dans $cache/cargo : la supprimer" >&2
  exit 1
fi
# Dossiers de build des copies de travail retirées.
app/e2e/prune-targets.sh "$cache"
# Archives .crate partagées : cargo ne revérifie pas celles déjà présentes.
app/e2e/verify-crates.sh Cargo.lock "$cache/cargo/registry/cache"
# Dépôts git des dépendances (clones et extractions) : cargo réutilise une
# extraction existante sans la revérifier, et ce dossier est partagé par
# toutes les copies de travail. Il est retiré à chaque lancement : cargo
# reclone au build, et l'extraction sert ensuite aux scénarios
# (`cargo test --offline`).
rm -rf -- "$cache/cargo/git"

if ! docker image inspect "$image" >/dev/null 2>&1; then
  echo "==> Construction de l'image $image"
  docker build -t "$image" app/e2e
fi

echo "==> Certificats de test"
for name in imap smtp; do
  openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=$name.norelly.test" \
    -addext "subjectAltName=DNS:$name.norelly.test" \
    -keyout "$workdir/$name.key" -out "$workdir/$name.crt" 2>/dev/null
  chmod 644 "$workdir/$name.key" "$workdir/$name.crt"
done
# Autorité de test limitée à gmail.com (contrainte de noms), et certificat
# de imap.gmail.com qu'elle signe.
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=Norelly e2e test CA" \
  -addext "basicConstraints=critical,CA:TRUE" \
  -addext "keyUsage=critical,keyCertSign" \
  -addext "nameConstraints=critical,permitted;DNS:gmail.com" \
  -keyout "$workdir/test-ca.key" -out "$workdir/test-ca.crt" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=imap.gmail.com" \
  -keyout "$workdir/gmail.key" -out "$workdir/gmail.csr" 2>/dev/null
printf '%s\n' "basicConstraints=critical,CA:FALSE" "keyUsage=critical,digitalSignature,keyEncipherment" \
  "extendedKeyUsage=serverAuth" "subjectAltName=DNS:imap.gmail.com" > "$workdir/gmail.ext"
openssl x509 -req -in "$workdir/gmail.csr" -CA "$workdir/test-ca.crt" -CAkey "$workdir/test-ca.key" \
  -CAcreateserial -days 2 -extfile "$workdir/gmail.ext" -out "$workdir/gmail.crt" 2>/dev/null
# La clé de l'autorité ne sert plus : supprimée tout de suite, elle ne peut
# pas rester sur le disque après un arrêt brutal.
rm -f "$workdir/test-ca.key" "$workdir/test-ca.srl" "$workdir/gmail.csr"
# Autorité de test limitée à carddav.norelly.test, et certificat du faux
# serveur CardDAV qu'elle signe ; sa clé est supprimée aussitôt.
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=Norelly e2e CardDAV CA" \
  -addext "basicConstraints=critical,CA:TRUE" \
  -addext "keyUsage=critical,keyCertSign" \
  -addext "nameConstraints=critical,permitted;DNS:carddav.norelly.test" \
  -keyout "$workdir/carddav-ca.key" -out "$workdir/carddav-ca.crt" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=carddav.norelly.test" \
  -keyout "$workdir/carddav.key" -out "$workdir/carddav.csr" 2>/dev/null
printf '%s\n' "basicConstraints=critical,CA:FALSE" "keyUsage=critical,digitalSignature,keyEncipherment" \
  "extendedKeyUsage=serverAuth" "subjectAltName=DNS:carddav.norelly.test" > "$workdir/carddav.ext"
openssl x509 -req -in "$workdir/carddav.csr" -CA "$workdir/carddav-ca.crt" -CAkey "$workdir/carddav-ca.key" \
  -CAcreateserial -days 2 -extfile "$workdir/carddav.ext" -out "$workdir/carddav.crt" 2>/dev/null
rm -f "$workdir/carddav-ca.key" "$workdir/carddav-ca.srl" "$workdir/carddav.csr"
cat "$workdir/test-ca.crt" "$workdir/carddav-ca.crt" > "$workdir/test-cas.crt"
chmod 644 "$workdir/gmail.key" "$workdir/gmail.crt" "$workdir/test-ca.crt" \
  "$workdir/carddav.key" "$workdir/carddav.crt" "$workdir/test-cas.crt"
mkdir -p "$workdir/captures"
printf 'norelly:%s\n' "$password" > "$workdir/smtp-auth"
chmod 644 "$workdir/smtp-auth"

echo "==> Serveurs de test"
docker network create --internal "$network" >/dev/null
docker run -d --name "$run_id-imap" --network "$network" --network-alias imap.norelly.test \
  -e USER_PASSWORD="$password" \
  -v "$workdir/imap.crt:/etc/dovecot/ssl/tls.crt:ro" \
  -v "$workdir/imap.key:/etc/dovecot/ssl/tls.key:ro" \
  "$dovecot_image" >/dev/null
# Faux serveur IMAP de Google (scénario du conseil « mot de passe
# d'application ») : le scénario y saisit un autre mot de passe que
# $password, que Dovecot refuse.
docker run -d --name "$run_id-gmail" --network "$network" --network-alias imap.gmail.com \
  -e USER_PASSWORD="$password" \
  -v "$workdir/gmail.crt:/etc/dovecot/ssl/tls.crt:ro" \
  -v "$workdir/gmail.key:/etc/dovecot/ssl/tls.key:ro" \
  "$dovecot_image" >/dev/null
docker run -d --name "$run_id-smtp" --network "$network" --network-alias smtp.norelly.test \
  -e MP_SMTP_TLS_CERT=/certs/tls.crt -e MP_SMTP_TLS_KEY=/certs/tls.key \
  -e MP_SMTP_AUTH_FILE=/certs/auth -e MP_SMTP_REQUIRE_TLS=true \
  -v "$workdir/smtp.crt:/certs/tls.crt:ro" \
  -v "$workdir/smtp.key:/certs/tls.key:ro" \
  -v "$workdir/smtp-auth:/certs/auth:ro" \
  "$mailpit_image" >/dev/null

# Serveur canari : toute connexion reçue est comptée (lue par les scénarios).
docker run -d --name "$run_id-canary" --network "$network" --network-alias canary.norelly.test \
  -v "$root/app/e2e/canary.mjs:/canary.mjs:ro" \
  "$image" node /canary.mjs >/dev/null

# Faux serveur CardDAV : le scénario s'y connecte avec $password.
docker run -d --name "$run_id-carddav" --network "$network" --network-alias carddav.norelly.test \
  -e NORELLY_E2E_PASSWORD="$password" \
  -v "$root/app/e2e/carddav.mjs:/carddav.mjs:ro" \
  -v "$root/app/e2e/caldav.mjs:/caldav.mjs:ro" \
  -v "$workdir/carddav.crt:/certs/tls.crt:ro" \
  -v "$workdir/carddav.key:/certs/tls.key:ro" \
  "$image" node /carddav.mjs >/dev/null

echo "==> Cache de build : $cache/$target"
mkdir -p "$cache/$target" "$cache/cargo/registry/src"
# Chemin des sources, pour le retrait du dossier quand la copie de travail
# n'existe plus (app/e2e/prune-targets.sh).
printf '%s' "$(pwd -P)" > "$cache/$target/.source"
# Le cache n'est jamais placé dans le PATH : un binaire déposé là par un
# build ne peut pas remplacer pnpm ou cargo lors d'une exécution suivante.
# Seul le dossier de build de cette copie de travail est monté, jamais ceux
# des autres. Sources extraites du registre (registry/src) et HOME sont
# éphémères : un build ne peut pas y laisser de quoi modifier le suivant ;
# cargo les réextrait des archives .crate vérifiées ci-dessus.
common=(
  --rm --user "$(id -u):$(id -g)"
  --tmpfs /tmp/home:exec,mode=1777 -e HOME=/tmp/home
  -e CARGO_HOME=/cache/cargo -e CARGO_TARGET_DIR="/cache/$target"
  -e RUSTUP_HOME=/opt/rustup
  # Réglages de compilation de la CI (sans compilation incrémentale ni
  # informations de débogage) : transmis seulement s'ils sont définis, et
  # aux deux étapes, pour que les scénarios ne recompilent rien.
  # Identifiants client Google factices, jamais ceux du shell (e2e
  # reproductibles) : « Se connecter avec Google » est proposé (ADR-013),
  # jamais utilisé (réseau de test sans Internet). Aux deux étapes, sinon
  # les scénarios recompileraient.
  -e NORELLY_GOOGLE_CLIENT_ID=norelly-e2e.apps.googleusercontent.com
  -e NORELLY_GOOGLE_CLIENT_SECRET=norelly-e2e
  ${CARGO_INCREMENTAL:+-e CARGO_INCREMENTAL}
  ${CARGO_PROFILE_DEV_DEBUG:+-e CARGO_PROFILE_DEV_DEBUG}
  -v "$cache/$target:/cache/$target" -v "$cache/cargo:/cache/cargo"
  --tmpfs /cache/cargo/registry/src:exec,mode=1777
  -w /work
)

echo "==> Build de l'application (conteneur, réseau extérieur pour crates.io)"
docker run "${common[@]}" ${CI:+-e CI=true} -e NORELLY_E2E_PERF="${NORELLY_E2E_PERF:-}" \
  -v "$root:/work" "$image" bash app/e2e/in-container.sh build

# Entrées passwd/group pour l'utilisateur courant : dbus-daemon refuse de
# démarrer si l'UID est inconnu (UID 1001 des runners GitHub, par exemple).
docker run --rm "$image" cat /etc/passwd > "$workdir/passwd"
docker run --rm "$image" cat /etc/group > "$workdir/group"
if ! cut -d: -f3 "$workdir/passwd" | grep -qx "$(id -u)"; then
  echo "e2e:x:$(id -u):$(id -g)::/tmp/home:/bin/bash" >> "$workdir/passwd"
fi
if ! cut -d: -f3 "$workdir/group" | grep -qx "$(id -g)"; then
  echo "e2e:x:$(id -g):" >> "$workdir/group"
fi
chmod 644 "$workdir/passwd" "$workdir/group"

echo "==> Scénarios (conteneur, réseau interne, dépôt en lecture seule)"
# HOME éphémère (voir common) : base SQLite et trousseau neufs à chaque
# exécution (les certificats de test sont régénérés, une ancienne exception
# serait vue, à juste titre, comme un changement d'empreinte). Locale fr imposée : les
# scénarios ciblent des textes français (ADR-011).
docker run "${common[@]}" --network "$network" \
  -v "$workdir/passwd:/etc/passwd:ro" -v "$workdir/group:/etc/group:ro" \
  -e NORELLY_E2E_PASSWORD="$password" \
  -v "$workdir/test-cas.crt:/etc/norelly-e2e/test-ca.crt:ro" \
  -e SSL_CERT_FILE=/etc/norelly-e2e/test-ca.crt \
  -e NORELLY_E2E_CANARY="http://canary.norelly.test:8080" \
  -e NORELLY_E2E_CARDDAV="http://carddav.norelly.test:8080" \
  -e LANG=fr_FR.UTF-8 -e LANGUAGE=fr \
  -e NORELLY_E2E_PERF="${NORELLY_E2E_PERF:-}" \
  -v "$root:/work:ro" -v "$workdir/captures:/captures" \
  "$image" dbus-run-session -- bash app/e2e/in-container.sh scenarios

# Captures d'écran de la documentation utilisateur : remplacées
# seulement si tous les scénarios ont réussi (set -e), jamais à moitié.
echo "==> Captures d'écran de la documentation"
# Le dossier vient d'un conteneur : seuls des fichiers ordinaires (jamais
# un lien symbolique suivi), au format PNG et de taille bornée, sont copiés.
png_signature=$(printf '\211PNG\r\n\032\n' | od -An -tx1 | tr -d ' \n')
for lang in fr en; do
  rm -rf "docs/utilisateur/$lang/captures"
  mkdir -p "docs/utilisateur/$lang/captures"
  while IFS= read -r -d '' file; do
    name=$(basename "$file")
    size=$(stat -c %s "$file")
    head=$(head -c 8 "$file" | od -An -tx1 | tr -d ' \n')
    if [ "$head" != "$png_signature" ] || [ "$size" -gt 5242880 ]; then
      echo "Capture refusée (PNG attendu, 5 Mio au plus) : $lang/$name" >&2
      exit 1
    fi
    cp --no-dereference "$file" "docs/utilisateur/$lang/captures/$name"
  done < <(find "$workdir/captures/$lang" -maxdepth 1 -type f -name '*.png' -print0)
done
