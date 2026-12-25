#!/usr/bin/env bash
# The only command the GitHub Actions deploy key may run on the VPS. In /root/.ssh/authorized_keys:
#   restrict,command="/opt/dashapp/ci-deploy.sh" ssh-ed25519 AAAA... github-actions-dashapp-deploy
# The workflow runs `ssh root@<host> deploy <commit sha> < bundle.tgz`, where the bundle holds this folder's
# deployment files, `renew-certificates` without any, or `publish-installers <version>` with a tar of the Time Tracker's installers.
# Only the files listed below are installed: the secrets on the server (*.env, mongo/keyfile)
# are never replaced. Images are pinned to the commit; if the API is not healthy afterwards the previous tag
# is restored and the command fails.
set -euo pipefail
DIR=/opt/dashapp
FILES=(docker-compose.yml deploy.sh ci-deploy.sh mail-tls.sh nginx/bootstrap.conf nginx/dashapp.conf nginx/tls.conf nginx/platform.conf mongo/init.js)

read -r verb sha extra <<<"${SSH_ORIGINAL_COMMAND:-}" || true
if [ "${verb:-}" = renew-certificates ] && [ -z "${sha:-}" ]; then
  # certbot.timer does this twice a day; the certificates workflow asks for it when a certificate is about to end.
  certbot renew --non-interactive
  nginx -t && systemctl reload nginx
  exit 0
fi
if [ "${verb:-}" = publish-installers ]; then
  # The Time Tracker's installers from the build: tracker.dashapp.cloud/downloads lists whatever is in $BUILDS, newest first.
  # Only plain files with the names the build gives them are taken, nothing else is written, and the last five versions stay.
  version=${sha:-}
  if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || [ -n "${extra:-}" ]; then
    echo "usage: publish-installers <version like 1.2.3> < installers.tar" >&2
    exit 2
  fi
  BUILDS=/srv/dashapp-builds/tracker
  exec 8>/var/lock/dashapp-builds.lock
  flock -w 300 8 || { echo "another upload is still running" >&2; exit 1; }
  install -d -m 0755 /srv/dashapp-builds
  free_mb=$(df -Pm /srv/dashapp-builds | awk 'NR==2 {print $4}')
  [ "${free_mb:-0}" -ge 2500 ] || { echo "only ${free_mb} MB free: an upload needs 2500 MB" >&2; exit 1; }
  stage=$(mktemp -d /srv/dashapp-builds/stage.XXXXXX)
  trap 'rm -rf "$stage" "$stage.tar"' EXIT
  # A command that fails without a word (a closed pipe does) is named in the build's log.
  trap 'echo "publish-installers stopped at line $LINENO with $?" >&2' ERR
  # Through a file, not a pipe into tar: tar may stop reading before the last bytes arrived, and that failed the upload.
  head -c 1500000000 > "$stage.tar"
  tar -xf "$stage.tar" -C "$stage" --no-same-owner --no-same-permissions
  rm -f "$stage.tar"
  [ -z "$(find "$stage" -mindepth 1 ! -type f)" ] || { echo "only plain files are accepted" >&2; exit 1; }
  [ -z "$(find "$stage" -mindepth 2)" ] || { echo "files must not be in folders" >&2; exit 1; }
  name_ok='^DashApp-Time-Tracker-'"${version//./\.}"'-(win|mac|linux)-(x64|arm64|amd64|x86_64|aarch64)\.(exe|dmg|AppImage|deb)(\.sha256)?$'
  count=0
  for f in "$stage"/*; do
    [ -e "$f" ] || { echo "no files" >&2; exit 1; }
    base=$(basename "$f")
    if [ "$base" = notes.txt ]; then continue; fi
    [[ "$base" =~ $name_ok ]] || { echo "not an installer of $version: $base" >&2; exit 1; }
    case "$base" in *.sha256) ;; *) count=$((count + 1)) ;; esac
  done
  [ "$count" -gt 0 ] || { echo "no installer in the upload" >&2; exit 1; }
  install -d -m 0755 "$BUILDS"
  rm -rf "${BUILDS:?}/$version.new"
  install -d -m 0755 "$BUILDS/$version.new"
  chmod 0644 "$stage"/*
  mv "$stage"/* "$BUILDS/$version.new/"
  rm -rf "${BUILDS:?}/$version"
  mv "$BUILDS/$version.new" "$BUILDS/$version"
  # The five newest versions stay.
  mapfile -t versions < <(ls -1 "$BUILDS" | grep -E '^[0-9]+\.[0-9]+\.[0-9]+$' | sort -V)
  for ((i = 0; i < ${#versions[@]} - 5; i++)); do rm -rf "${BUILDS:?}/${versions[i]}"; done
  echo "published $version:"
  ls -l "$BUILDS/$version"
  exit 0
fi
if [ "${verb:-}" != deploy ] || [[ ! "${sha:-}" =~ ^[0-9a-f]{40}$ ]] || [ -n "${extra:-}" ]; then
  echo "usage: deploy <40-character commit sha> < bundle.tgz" >&2
  exit 2
fi

exec 9>/var/lock/dashapp-deploy.lock
flock -w 900 9 || { echo "another deploy is still running" >&2; exit 1; }

# Every release pulls ~20 images tagged with its commit; untagged-only pruning never removes them and the disk
# fills up. Before anything is written, remove the images and build cache no container uses: the running release
# (the rollback target) keeps its images. Containers and volumes are never touched here.
docker image prune -af >/dev/null 2>&1 || true
docker builder prune -af >/dev/null 2>&1 || true
need_mb=3072
free_mb=$(df -Pm "$DIR" | awk 'NR==2 {print $4}')
if [ "${free_mb:-0}" -lt "$need_mb" ]; then
  echo "only ${free_mb} MB free on $(df -P "$DIR" | awk 'NR==2 {print $6}'): a release needs ${need_mb} MB" >&2
  df -h >&2
  docker system df >&2 || true
  exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
head -c 10000000 | tar -xzf - -C "$tmp" --no-same-owner --no-same-permissions
for f in "${FILES[@]}"; do
  [ -f "$tmp/$f" ] || { echo "bundle is missing $f" >&2; exit 1; }
done
# Write each file next to its target and rename it, so a running script (this one) is never changed in place.
for f in "${FILES[@]}"; do
  mode=0644; [[ "$f" == *.sh ]] && mode=0755
  install -D -m "$mode" "$tmp/$f" "$DIR/$f.new"
  mv -f "$DIR/$f.new" "$DIR/$f"
done
# Optional: who may sign up on the portal, written by the workflow from the PORTAL_ALLOWED_EMAILS secret.
if [ -f "$tmp/portal-allowed-emails" ]; then
  install -m 0600 "$tmp/portal-allowed-emails" "$DIR/portal-allowed-emails.new"
  mv -f "$DIR/portal-allowed-emails.new" "$DIR/portal-allowed-emails"
fi

previous=$(sed -n 's/^IMAGE_TAG=//p' "$DIR/.env" 2>/dev/null || true)
printf 'IMAGE_TAG=%s\n' "$sha" > "$DIR/.env.new" && mv -f "$DIR/.env.new" "$DIR/.env"
echo "deploying $sha (previous: ${previous:-latest})"

# The organization portals (core/platform/catalog/apps.json) answer /health on these ports.
PLATFORM_PORTS="9101 9102 9103 9104 9116 9105 9106 9107 9108 9109 9110 9111 9112 9113 9114 9115 9117 9118 9119 9120 9121 9122 9123 9124 9125 9126 9127 9128 9129 9130 9131 9132 9133 9134 9135 9136"
platform_healthy() {
  for p in $PLATFORM_PORTS; do curl -fsS -m 5 -o /dev/null "http://127.0.0.1:$p/health" || return 1; done
}
healthy() {
  for _ in $(seq 1 90); do  # first start also initialises the databases, RabbitMQ and clones the repository
    curl -fsS -m 5 http://127.0.0.1:8080/health | grep -q '"status":"ok"' && curl -fsS -m 5 -o /dev/null http://127.0.0.1:8081/ &&
      curl -fsS -m 5 -o /dev/null http://127.0.0.1:4800/ && platform_healthy && return 0
    sleep 2
  done
  docker compose ps >&2 || true
  return 1
}

# The folder the downloads page reads the installers from (compose mounts it into portal-tracker, nginx serves the files).
install -d -m 0755 /srv/dashapp-builds/tracker
cd "$DIR"
if bash deploy.sh && healthy; then
  docker image prune -af >/dev/null 2>&1 || true  # the previous release is no longer needed
  free -m
  echo "deployed $sha"
  exit 0
fi

echo "deploy of $sha failed: restoring ${previous:-latest}" >&2
printf 'IMAGE_TAG=%s\n' "${previous:-latest}" > "$DIR/.env"
docker compose up -d portal-mongo api website portal >&2 || true
# Portals and workers that existed in the previous release go back to it; one that release did not have is removed.
# portal-mongo is the portal's database, not an organization portal: it must never be removed here.
for s in $(docker compose config --services | grep -E '^(portal|worker)-' | grep -vx 'portal-mongo'); do
  docker compose up -d --no-deps "$s" >/dev/null 2>&1 || docker compose rm -sf "$s" >/dev/null 2>&1 || true
done
exit 1
