#!/usr/bin/env bash
# Deploys the dashapp.cloud stack on the VPS. Run as root from /opt/dashapp after provision.sh.
#   bash deploy.sh            pull images, start containers, issue certificates if missing, reload Nginx
# Secrets are generated once into *.env files (mode 600) and kept on the server only.
set -euo pipefail
cd "$(dirname "$0")"

CERT_EMAIL="${CERT_EMAIL:-ops@dashapp.cloud}"
rand() { openssl rand -base64 48 | tr -dc 'A-Za-z0-9' | head -c "${1:-40}"; }

# ---- Secrets (first run only) ----
umask 077
if [ ! -f mongo/keyfile ]; then
  openssl rand -base64 756 > mongo/keyfile
  chown 999:999 mongo/keyfile
  chmod 400 mongo/keyfile
fi
if [ ! -f mongo.env ]; then
  cat > mongo.env <<EOF
MONGO_INITDB_ROOT_USERNAME=root
MONGO_INITDB_ROOT_PASSWORD=$(rand 40)
MONGO_APP_DB=dashapp
MONGO_APP_USER=dashapp
MONGO_APP_PASSWORD=$(rand 40)
EOF
fi
# shellcheck disable=SC1091
. ./mongo.env
if [ ! -f api.env ]; then
  cat > api.env <<EOF
APP_ENV=production
BIND_ADDR=0.0.0.0:8080
MONGODB_URI=mongodb://${MONGO_APP_USER}:${MONGO_APP_PASSWORD}@mongo:27017/${MONGO_APP_DB}?replicaSet=rs0&authSource=${MONGO_APP_DB}
MONGODB_DB_NAME=${MONGO_APP_DB}
MCP_TOKEN=$(rand 48)
PUBLIC_HOST=dashapp.cloud
RUST_LOG=info
EOF
fi
if [ ! -f mailflare.env ]; then
  cat > mailflare.env <<EOF
APP_URL=https://mail.dashapp.cloud
TRUST_PROXY=1
SMTP_INBOUND_PORT=25
MAIL_HOSTNAME=mail.dashapp.cloud
SMTP_URL=smtp://postfix:587
MCP_ENCRYPTION_KEY=$(rand 48)
EOF
fi
if [ ! -f mongo/portal-keyfile ]; then
  openssl rand -base64 756 > mongo/portal-keyfile
  chown 999:999 mongo/portal-keyfile
  chmod 400 mongo/portal-keyfile
fi
if [ ! -f portal-mongo.env ]; then
  cat > portal-mongo.env <<EOF
MONGO_INITDB_ROOT_USERNAME=root
MONGO_INITDB_ROOT_PASSWORD=$(rand 40)
EOF
fi
# shellcheck disable=SC1091
. ./portal-mongo.env
if [ ! -f portal.env ]; then
  cat > portal.env <<EOF
PORTAL_PUBLIC_ORIGIN=https://app.dashapp.cloud
PORTAL_TRUST_PROXY=1
PORTAL_MONGODB_URI=mongodb://${MONGO_INITDB_ROOT_USERNAME}:${MONGO_INITDB_ROOT_PASSWORD}@portal-mongo:27017/standards-portal?replicaSet=rs0&authSource=admin
PORTAL_REPO_URL=https://github.com/suryansh-business-work/app-one.git
PORTAL_ALLOWED_EMAILS=
EOF
fi
# Access emails (login details for new organization admins) go through the Postfix relay on the private mail network.
grep -q '^PORTAL_SMTP_URL=' portal.env || printf 'PORTAL_SMTP_URL=smtp://postfix:587\n' >> portal.env
grep -q '^PORTAL_MAIL_FROM=' portal.env || printf 'PORTAL_MAIL_FROM=DashApp <no-reply@dashapp.cloud>\n' >> portal.env
# Who may sign up on the portal comes from the PORTAL_ALLOWED_EMAILS GitHub secret, installed by ci-deploy.sh.
if [ -f portal-allowed-emails ]; then
  allowed=$(tr -d '\r\n ' < portal-allowed-emails)
  sed -i "s|^PORTAL_ALLOWED_EMAILS=.*|PORTAL_ALLOWED_EMAILS=${allowed}|" portal.env
fi

# ---- Organization portals (core/platform): SSO key pair, RabbitMQ, their MongoDB and one env file per portal ----
PORTALS="admin analytics logs ai integrations crm marketing website communications finance legal support tech developers hr employee client ecomm uploads workflows agents intel localization mcp tests tracker bookings realstate laundry pos salon customers dine fleet inventory mobile"
install -d -m 0755 sso platform
if [ ! -f sso/private.pem ]; then
  # The super-admin signs the dashapp_sso cookie with the private key; the portals only verify it.
  openssl genpkey -algorithm ed25519 -out sso/private.pem
  openssl pkey -in sso/private.pem -pubout -out sso/public.pem
fi
chown 1000:1000 sso/private.pem   # the super-admin container runs as node (uid 1000)
chmod 400 sso/private.pem
chmod 644 sso/public.pem          # read by the portals (distroless nonroot)
if [ ! -f mongo/platform-keyfile ]; then
  openssl rand -base64 756 > mongo/platform-keyfile
  chown 999:999 mongo/platform-keyfile
  chmod 400 mongo/platform-keyfile
fi
if [ ! -f platform-mongo.env ]; then
  printf 'MONGO_INITDB_ROOT_USERNAME=root\nMONGO_INITDB_ROOT_PASSWORD=%s\n' "$(rand 40)" > platform-mongo.env
fi
if [ ! -f rabbitmq.env ]; then
  printf 'RABBITMQ_DEFAULT_USER=admin\nRABBITMQ_DEFAULT_PASS=%s\n' "$(rand 40)" > rabbitmq.env
fi
for id in $PORTALS; do
  f="platform/$id.env"
  [ -f "$f" ] && continue
  mp=$(rand 40); ap=$(rand 40)
  cat > "$f" <<ENV
# Read by deploy.sh to (re)create this portal's MongoDB and RabbitMQ users.
PORTAL_MONGO_PASSWORD=$mp
PORTAL_AMQP_PASSWORD=$ap
MONGODB_URI=mongodb://$id:$mp@platform-mongo:27017/portal_$id?replicaSet=rs0&authSource=portal_$id
MONGODB_DB=portal_$id
AMQP_URL=amqp://$id:$ap@rabbitmq:5672/%2f
SSO_PUBLIC_KEY_FILE=/run/sso/public.pem
PUBLIC_ORIGIN=https://$id.dashapp.cloud
MCP_TOKEN=$(rand 48)
RUST_LOG=info
ENV
done
# The portals' response cache: the Redis of core/infra, when it is set up on this server. Without it they read MongoDB.
INFRA_ENV="${INFRA_ENV:-/opt/dashapp-infra/.env}"
redis_password=$(sed -n 's/^REDIS_PASSWORD=//p' "$INFRA_ENV" 2>/dev/null || true)
for id in $PORTALS; do
  grep -v '^REDIS_URL=' "platform/$id.env" > "platform/$id.env.tmp" || true
  [ -z "$redis_password" ] || printf 'REDIS_URL=redis://:%s@redis:6379/0\n' "$redis_password" >> "platform/$id.env.tmp"
  install -m 600 "platform/$id.env.tmp" "platform/$id.env"
  rm -f "platform/$id.env.tmp"
done
# Workers of the platform (core/platform/workers): no web page and no host. The reel renderer hears RabbitMQ as
# "reel-render" and calls Marketing's and Uploads' internal routes with INTERNAL_TOKEN; those portals get the same token,
# so only the platform's own services pass there.
if [ ! -f platform/reel-render.env ]; then
  ap=$(rand 40)
  cat > platform/reel-render.env <<ENV
PORTAL_AMQP_PASSWORD=$ap
AMQP_URL=amqp://reel-render:$ap@rabbitmq:5672/%2f
INTERNAL_TOKEN=$(rand 48)
PUBLIC_URL_PATTERN=https://{id}.dashapp.cloud
PRIVATE_URL_PATTERN=http://portal-{id}:8080
RUST_LOG=info
ENV
fi
internal_token=$(sed -n 's/^INTERNAL_TOKEN=//p' platform/reel-render.env)
for id in marketing uploads; do
  grep -v '^INTERNAL_TOKEN=' "platform/$id.env" > "platform/$id.env.tmp" || true
  printf 'INTERNAL_TOKEN=%s\n' "$internal_token" >> "platform/$id.env.tmp"
  install -m 600 "platform/$id.env.tmp" "platform/$id.env"
  rm -f "platform/$id.env.tmp"
done
# tokens_from NAME HOLDER: every portal but the holder of <NAME>_KEY gets its own <NAME>_TOKEN, the HMAC-SHA256 of its id
# with that key, so what one portal holds opens nothing at another.
tokens_from() {
  local key id
  key=$(sed -n "s/^$1_KEY=//p" "platform/$2.env")
  for id in $PORTALS; do
    [ "$id" = "$2" ] && continue
    grep -v "^$1_TOKEN=" "platform/$id.env" > "platform/$id.env.tmp" || true
    printf '%s_TOKEN=%s\n' "$1" "$(printf %s "$id" | openssl dgst -sha256 -hmac "$key" -r | cut -d' ' -f1)" >> "platform/$id.env.tmp"
    install -m 600 "platform/$id.env.tmp" "platform/$id.env"
    rm -f "platform/$id.env.tmp"
  done
}
# Records for apps with an organization's API key: the Developers portal holds RECORDS_KEY, every other portal only the
# token made from it for that portal (HMAC-SHA256 of its id), so what one portal holds opens no other.
if ! grep -q '^RECORDS_KEY=' platform/developers.env; then
  printf 'RECORDS_KEY=%s\n' "$(rand 48)" >> platform/developers.env
fi
tokens_from RECORDS developers

# The server tools (backups, restore, containers, commands) answer Tech alone: the same token in both files, nowhere else.
# Their backups and audit log stay in /srv/dashapp-backups. STAGING_DATABASE=<compose project>/<service> in
# platform/server-tools.env opens the copy to staging; without it nothing can be copied.
if [ ! -f platform/server-tools.env ]; then
  printf 'SERVER_TOOLS_TOKEN=%s\nINSTALLERS_DIR=/builds\nRUST_LOG=info\n' "$(rand 48)" > platform/server-tools.env
fi
install -d -m 0700 /srv/dashapp-backups
install -d -m 0755 /srv/dashapp-builds /srv/dashapp-builds/tracker
grep -v '^SERVER_TOOLS_' platform/tech.env > platform/tech.env.tmp || true
{
  printf 'SERVER_TOOLS_URL=http://worker-server-tools:8080\n'
  grep '^SERVER_TOOLS_TOKEN=' platform/server-tools.env
} >> platform/tech.env.tmp
install -m 600 platform/tech.env.tmp platform/tech.env
rm -f platform/tech.env.tmp

# The AI portal's look at new pictures: it holds FILES_KEY, every other portal only its own token made from it.
if ! grep -q '^FILES_KEY=' platform/ai.env; then
  printf 'FILES_KEY=%s\n' "$(rand 48)" >> platform/ai.env
fi
tokens_from FILES ai
# The bell of every portal: Employee keeps the notices and holds NOTICES_KEY, every other portal its own token made from it.
if ! grep -q '^NOTICES_KEY=' platform/employee.env; then
  printf 'NOTICES_KEY=%s\n' "$(rand 48)" >> platform/employee.env
fi
tokens_from NOTICES employee
# Integrations seals provider keys with AES-256-GCM. Losing this key means reconnecting every provider.
if ! grep -q '^INTEGRATIONS_KEY=' platform/integrations.env; then
  printf 'INTEGRATIONS_KEY=%s\n' "$(openssl rand -base64 32)" >> platform/integrations.env
fi
# HR seals bank account numbers with AES-256-GCM. Losing this key makes the sealed numbers unreadable.
if ! grep -q '^HR_SEAL_KEY=' platform/hr.env; then
  printf 'HR_SEAL_KEY=%s\n' "$(openssl rand -base64 32)" >> platform/hr.env
fi
# Admin seals the identity documents people send. Losing this key makes their numbers and files unreadable.
if ! grep -q '^ADMIN_SEAL_KEY=' platform/admin.env; then
  printf 'ADMIN_SEAL_KEY=%s\n' "$(openssl rand -base64 32)" >> platform/admin.env
fi
# Finance seals the account numbers it pays into the same way, under its own key.
if ! grep -q '^FINANCE_SEAL_KEY=' platform/finance.env; then
  printf 'FINANCE_SEAL_KEY=%s\n' "$(openssl rand -base64 32)" >> platform/finance.env
fi
# Developers seals the secrets that sign webhooks. Losing this key means a new secret for every webhook.
if ! grep -q '^DEVELOPERS_SEAL_KEY=' platform/developers.env; then
  printf 'DEVELOPERS_SEAL_KEY=%s\n' "$(openssl rand -base64 32)" >> platform/developers.env
fi
# Employee seals a new bank account number with BANK_TRANSIT_KEY and HR opens it: the same line in both files, nowhere
# else, so the number crosses RabbitMQ and the event log as ciphertext. Losing it only affects changes still on the way.
if ! grep -q '^BANK_TRANSIT_KEY=' platform/employee.env; then
  printf 'BANK_TRANSIT_KEY=%s\n' "$(openssl rand -base64 32)" >> platform/employee.env
fi
grep -v '^BANK_TRANSIT_KEY=' platform/hr.env > platform/hr.env.tmp || true
grep '^BANK_TRANSIT_KEY=' platform/employee.env >> platform/hr.env.tmp
install -m 600 platform/hr.env.tmp platform/hr.env
rm -f platform/hr.env.tmp
# Finance seals the account of a payout with PAYOUT_TRANSIT_KEY and Integrations opens it: the same line in both files,
# nowhere else. Losing it only affects payouts still on the way.
if ! grep -q '^PAYOUT_TRANSIT_KEY=' platform/finance.env; then
  printf 'PAYOUT_TRANSIT_KEY=%s\n' "$(openssl rand -base64 32)" >> platform/finance.env
fi
grep -v '^PAYOUT_TRANSIT_KEY=' platform/integrations.env > platform/integrations.env.tmp || true
grep '^PAYOUT_TRANSIT_KEY=' platform/finance.env >> platform/integrations.env.tmp
install -m 600 platform/integrations.env.tmp platform/integrations.env
rm -f platform/integrations.env.tmp
# Tech seals the Razorpay secrets with PAYMENTS_KEY and Client opens them: the same line in both files, nowhere else.
# Losing it means pasting the Razorpay secrets into Tech → Payments again.
if ! grep -q '^PAYMENTS_KEY=' platform/tech.env; then
  printf 'PAYMENTS_KEY=%s\n' "$(openssl rand -base64 32)" >> platform/tech.env
fi
grep -v '^PAYMENTS_KEY=' platform/client.env > platform/client.env.tmp || true
grep '^PAYMENTS_KEY=' platform/tech.env >> platform/client.env.tmp
install -m 600 platform/client.env.tmp platform/client.env
rm -f platform/client.env.tmp
if ! grep -q '^PORTAL_AMQP_PASSWORD=' portal.env; then
  ap=$(rand 40)
  cat >> portal.env <<ENV
PORTAL_SSO_PRIVATE_KEY_FILE=/run/sso/private.pem
PORTAL_SSO_COOKIE_DOMAIN=.dashapp.cloud
PORTAL_AMQP_PASSWORD=$ap
PORTAL_AMQP_URL=amqp://superadmin:$ap@rabbitmq:5672/%2f
ENV
fi
# The server's keys for platform admins in the Tech portal (Server keys): every generated password, key and token, one
# "<file>:<NAME>=<value>" per line, rewritten on each deploy and readable only by the Tech container (distroless nonroot).
{
  for f in mongo.env api.env mailflare.env portal-mongo.env portal.env platform-mongo.env rabbitmq.env platform/*.env; do
    [ -f "$f" ] || continue
    grep -E '^[A-Z0-9_]*(PASSWORD|_KEY|TOKEN|_PASS)=' "$f" | sed "s|^|$f:|" || true
  done
  printf 'sso/private.pem:SSO_PRIVATE_KEY=%s\n' "$(base64 -w0 sso/private.pem)"
} > platform/tech-secrets.list.tmp
install -m 400 -o 65532 -g 65532 platform/tech-secrets.list.tmp platform/tech-secrets.list
rm -f platform/tech-secrets.list.tmp
umask 022

# ---- Certificates (HTTP-01 via webroot; Nginx keeps serving the challenge path) ----
mkdir -p /var/www/certbot
if [ ! -f /etc/letsencrypt/live/dashapp.cloud/fullchain.pem ] || [ ! -f /etc/letsencrypt/live/mail.dashapp.cloud/fullchain.pem ]; then
  rm -f /etc/nginx/sites-enabled/default
  cp nginx/bootstrap.conf /etc/nginx/sites-available/dashapp.conf
  ln -sf /etc/nginx/sites-available/dashapp.conf /etc/nginx/sites-enabled/dashapp.conf
  nginx -t
  systemctl reload nginx
  certbot certonly --webroot -w /var/www/certbot --key-type ecdsa --non-interactive --agree-tos -m "$CERT_EMAIL" \
    --cert-name dashapp.cloud -d dashapp.cloud -d www.dashapp.cloud ${CERTBOT_EXTRA:-}
  certbot certonly --webroot -w /var/www/certbot --key-type ecdsa --non-interactive --agree-tos -m "$CERT_EMAIL" \
    --cert-name mail.dashapp.cloud -d mail.dashapp.cloud ${CERTBOT_EXTRA:-}
fi
# Hosts added later get their certificate from the live config: its first port-80 server is the default for
# every name and serves the challenge path, so the sites keep running.
if [ ! -f /etc/letsencrypt/live/app.dashapp.cloud/fullchain.pem ]; then
  certbot certonly --webroot -w /var/www/certbot --key-type ecdsa --non-interactive --agree-tos -m "$CERT_EMAIL" \
    --cert-name app.dashapp.cloud -d app.dashapp.cloud ${CERTBOT_EXTRA:-}
fi

# One certificate for every portal host (platform.dashapp.cloud). It is requested (or expanded, when a portal is added)
# for the hosts that resolve to this server, so a missing DNS record never uses up Let's Encrypt's failed-validation
# limit and never holds back the other portals. Add the missing DNS record, then run the deploy workflow again.
PLATFORM_CERT=/etc/letsencrypt/live/platform.dashapp.cloud/fullchain.pem
server_ip=$(curl -fsS -m 5 https://api.ipify.org 2>/dev/null || getent ahostsv4 dashapp.cloud | awk 'NR==1{print $1}')
# Does the certificate name every host in "$@"?
platform_cert_covers() {
  [ -f "$PLATFORM_CERT" ] || return 1
  local sans
  sans=$(openssl x509 -in "$PLATFORM_CERT" -noout -ext subjectAltName 2>/dev/null) || return 1
  local host
  for host in "$@"; do
    printf '%s\n' "$sans" | grep -qE "DNS:${host//./\\.}(,|\$)" || return 1
  done
}
hosts=(); missing=()
for id in $PORTALS; do
  if getent ahostsv4 "$id.dashapp.cloud" | awk '{print $1}' | grep -qx "$server_ip"; then hosts+=("$id.dashapp.cloud"); else missing+=("$id.dashapp.cloud"); fi
done
[ ${#missing[@]} -eq 0 ] || echo "platform certificate: no DNS yet (A record to $server_ip) for: ${missing[*]}" >&2
if [ ${#hosts[@]} -gt 0 ] && ! platform_cert_covers "${hosts[@]}"; then
  domains=(); for host in "${hosts[@]}"; do domains+=(-d "$host"); done
  certbot certonly --webroot -w /var/www/certbot --key-type ecdsa --non-interactive --agree-tos -m "$CERT_EMAIL" \
    --expand --cert-name platform.dashapp.cloud "${domains[@]}" ${CERTBOT_EXTRA:-} || echo "platform certificate: certbot failed; retried on the next deploy" >&2
fi
rm -f /etc/nginx/sites-enabled/default
cp nginx/tls.conf /etc/nginx/snippets/dashapp-tls.conf
cp nginx/dashapp.conf /etc/nginx/sites-available/dashapp.conf
ln -sf /etc/nginx/sites-available/dashapp.conf /etc/nginx/sites-enabled/dashapp.conf
cp nginx/platform.conf /etc/nginx/sites-available/dashapp-platform.conf
if [ -f "$PLATFORM_CERT" ]; then
  ln -sf /etc/nginx/sites-available/dashapp-platform.conf /etc/nginx/sites-enabled/dashapp-platform.conf
else
  rm -f /etc/nginx/sites-enabled/dashapp-platform.conf
fi
nginx -t
systemctl reload nginx

# ---- STARTTLS on port 25: Mailflare's copy of the mail certificate, refreshed by certbot after each renewal ----
install -d -m 0755 /etc/letsencrypt/renewal-hooks/deploy
install -m 0755 mail-tls.sh /etc/letsencrypt/renewal-hooks/deploy/dashapp-mail-tls.sh
bash mail-tls.sh

# ---- Containers ----
# SERVICES limits the run to some services, e.g. SERVICES="mongo website" bash deploy.sh
# The registry answers with a 502 now and then: one bad answer must not stop a release.
for wait in 10 30 60 0; do
  docker compose pull ${SERVICES:-} && break
  [ "$wait" != 0 ] || { echo "The images could not be pulled" >&2; exit 1; }
  sleep "$wait"
done

# The portals' users, (re)set from their env files on every full deploy, so a lost or changed password heals itself.
# Passwords go through stdin, never the command line. Each portal may publish only events named "<id>.*" (plus the
# snapshot request) and the super-admin only "superadmin.*": a portal cannot pass itself off as another.
provision_platform() {
  local js
  js=$(mktemp); chmod 600 "$js"
  for id in $PORTALS; do
    mp=$(sed -n 's/^PORTAL_MONGO_PASSWORD=//p' "platform/$id.env")
    printf 'db.getSiblingDB("portal_%s").getUser("%s") ? db.getSiblingDB("portal_%s").updateUser("%s", { pwd: "%s" }) : db.getSiblingDB("portal_%s").createUser({ user: "%s", pwd: "%s", roles: [{ role: "readWrite", db: "portal_%s" }] });\n' \
      "$id" "$id" "$id" "$id" "$mp" "$id" "$id" "$mp" "$id" >> "$js"
  done
  docker compose exec -T platform-mongo sh -c 'mongosh --quiet -u "$MONGO_INITDB_ROOT_USERNAME" -p "$MONGO_INITDB_ROOT_PASSWORD" --authenticationDatabase admin' < "$js" >/dev/null
  rm -f "$js"

  rmq() { docker compose exec -T rabbitmq rabbitmqctl -q "$@"; }
  # Topic permissions name the exchange, so it must exist before the first portal starts and declares it. Declared
  # exactly as the portals do (durable topic, durable direct dead-letter), so their own declarations still match.
  printf '%s' '{"exchanges":[{"name":"dashapp.events","vhost":"/","type":"topic","durable":true,"auto_delete":false,"internal":false,"arguments":{}},{"name":"dashapp.dlx","vhost":"/","type":"direct","durable":true,"auto_delete":false,"internal":false,"arguments":{}}]}' |
    docker compose exec -T rabbitmq sh -c 'cat > /tmp/dashapp-exchanges.json && rabbitmqctl -q import_definitions /tmp/dashapp-exchanges.json && rm -f /tmp/dashapp-exchanges.json' >/dev/null
  users=$(rmq list_users | awk '{print $1}')
  amqp_user() {  # user password topic-write-pattern
    if grep -qx "$1" <<<"$users"; then printf '%s' "$2" | rmq change_password "$1" >/dev/null; else printf '%s' "$2" | rmq add_user "$1" >/dev/null; fi
    local own="^($1|$1\\.dead|dashapp\\.events|dashapp\\.dlx)$"
    rmq set_permissions -p / "$1" "$own" "$own" "$own" >/dev/null
    rmq set_topic_permissions -p / "$1" dashapp.events "$3" '.*' >/dev/null
  }
  for id in $PORTALS; do
    amqp_user "$id" "$(sed -n 's/^PORTAL_AMQP_PASSWORD=//p' "platform/$id.env")" "^($id\\..*|platform\\.snapshot\\.requested)$"
  done
  amqp_user superadmin "$(sed -n 's/^PORTAL_AMQP_PASSWORD=//p' portal.env)" '^superadmin\..*$'
  amqp_user reel-render "$(sed -n 's/^PORTAL_AMQP_PASSWORD=//p' platform/reel-render.env)" '^reel-render\..*$'
}
if [ -z "${SERVICES:-}" ]; then
  docker compose up -d --wait platform-mongo rabbitmq
  provision_platform
fi
docker compose up -d ${SERVICES:+--no-deps} ${SERVICES:-}
docker compose ps

# ---- Organization portals: wait for every one to answer /health ----
# A portal listens only after building its indexes, which a release with new modules makes slow on the first start.
# Each portal gets up to 10 minutes; one still not answering has its last log lines printed (they land in the deploy
# workflow's output, masked) and the deploy carries on, so ci-deploy.sh decides whether to roll back.
if [ -z "${SERVICES:-}" ]; then
  # portal-mongo is the portal's database, not an organization portal, and publishes no port 8080. Under
  # set -euo pipefail a failed `docker compose port` lookup ends this script, so the deploy rolled back with every
  # portal healthy (2026-12-13): skip the database, and let a missing port only skip that service.
  waiting=""
  for svc in $(docker compose config --services | grep '^portal-' | grep -vx 'portal-mongo'); do
    port=$(docker compose port "$svc" 8080 2>/dev/null | awk -F: '{print $NF}') || true
    [ -n "$port" ] && waiting="$waiting $svc:$port"
  done
  for _ in $(seq 1 120); do
    still=""
    for sp in $waiting; do
      curl -fsS -m 3 -o /dev/null "http://127.0.0.1:${sp##*:}/health" || still="$still $sp"
    done
    waiting=$still
    [ -z "$waiting" ] && break
    sleep 5
  done
  for sp in $waiting; do
    echo "== ${sp%%:*} is not answering /health; its last log lines:" >&2
    # The workflow output is public: passwords in URLs and email addresses are masked.
    docker compose logs --no-color --tail 40 "${sp%%:*}" 2>&1 |
      sed -E 's#://[^/@ ]+@#://***@#g; s#[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}#<email>#g' >&2 || true
  done
fi
