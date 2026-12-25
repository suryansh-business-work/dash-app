#!/usr/bin/env bash
# Regression suite for the deployment files: one check per defect found, plus config invariants.
# Static checks run anywhere; the Nginx syntax check needs Docker.
#   bash deploy/tests/regression.sh
set -uo pipefail
cd "$(dirname "$0")/.."
pass=0; fail=0
ok()  { echo "PASS  $1"; pass=$((pass + 1)); }
bad() { echo "FAIL  $1"; fail=$((fail + 1)); }
check() { local name="$1"; shift; if "$@" >/dev/null 2>&1; then ok "$name"; else bad "$name"; fi; }

# 2026-12-11: Ubuntu's nginx.conf already sets these at http level; repeating them in a site file fails `nginx -t`.
for d in server_tokens ssl_protocols ssl_prefer_server_ciphers ssl_session_cache; do
  check "nginx site file does not set $d at http level" bash -c "! grep -E '^$d' nginx/dashapp.conf"
done
check "TLS settings live in the snippet" grep -q '^ssl_protocols TLSv1.2 TLSv1.3;' nginx/tls.conf
check "every HTTPS server includes the TLS snippet" test "$(grep -c 'listen 443 ssl;' nginx/dashapp.conf)" = "$(grep -c 'include snippets/dashapp-tls.conf;' nginx/dashapp.conf)"

# 2026-12-11: `nginx -t && reload` hid a failed config test under `set -e`.
check "deploy.sh never chains nginx -t with &&" bash -c "! grep -E 'nginx -t *&&' deploy.sh"
check "deploy.sh runs with set -euo pipefail" grep -q '^set -euo pipefail' deploy.sh

# 2026-12-11: boky/postfix keeps rspamd DKIM keys in /var/lib/rspamd/dkim; a wrong mount regenerates the key on restart.
check "DKIM keys persisted at the rspamd path" grep -q 'dkim-keys:/var/lib/rspamd/dkim' docker-compose.yml

# 2026-12-11: the owner runs Mailflare's first-run /setup publicly; Nginx must not block it.
check "mail host does not block /setup or register" bash -c "! grep -qE 'location .*(setup|api/auth/register)' nginx/dashapp.conf"

# 2026-12-11: Postfix's STARTTLS certificate is self-signed; Mailflare verified it, dropped the connection
# ("SSL_accept error ... lost connection after STARTTLS") and sent no mail.
check "Mailflare accepts the relay's self-signed certificate" bash -c "awk '/^  mailflare:/,/^  portal-mongo:/' docker-compose.yml | grep -q 'SMTP_TLS_REJECT_UNAUTHORIZED: \"false\"'"

# 2026-12-11: MXToolbox "Does not support TLS": Mailflare offers STARTTLS on port 25 only when both SMTP_TLS_CERT
# and SMTP_TLS_KEY are set; it runs as uid 1000 and reads the files only at start.
mf=$(awk '/^  mailflare:/,/^  portal-mongo:/' docker-compose.yml)
check "Mailflare offers STARTTLS (cert and key set)" bash -c "grep -q 'SMTP_TLS_CERT: /tls/fullchain.pem' <<<\"\$1\" && grep -q 'SMTP_TLS_KEY: /tls/privkey.pem' <<<\"\$1\"" _ "$mf"
check "Mailflare mounts its certificate copy read-only" grep -q -- '- ./mail-tls:/tls:ro' <<<"$mf"
check "mail-tls.sh copies the key for uid 1000 with mode 600" grep -q 'install -m 0600 -o 1000 -g 1000' mail-tls.sh
check "mail-tls.sh restarts Mailflare when the certificate changes" grep -q 'docker compose restart mailflare' mail-tls.sh
check "deploy.sh installs mail-tls.sh as a certbot deploy hook" grep -q 'renewal-hooks/deploy/dashapp-mail-tls.sh' deploy.sh
check "deploy.sh copies the certificate before starting containers" test "$(grep -n '^bash mail-tls.sh' deploy.sh | cut -d: -f1)" -lt "$(grep -n '^docker compose up' deploy.sh | cut -d: -f1)"
check "the certificate copy is git-ignored" grep -qx 'mail-tls/' .gitignore

# Only Nginx and SMTP face the internet.
check "MongoDB publishes no port" bash -c "! awk '/^  mongo:/,/^  api:/' docker-compose.yml | grep -q 'ports:'"
check "Postfix publishes no port" bash -c "! awk '/^  postfix:/,/^  mailflare:/' docker-compose.yml | grep -q 'ports:'"
check "HTTP ports bind to 127.0.0.1 only" bash -c "! grep -E '^\s+- \"[0-9]+:[0-9]+\"' docker-compose.yml | grep -v '\"25:25\"'"
check "MongoDB runs with a keyfile (auth on)" grep -q -- '--keyFile' docker-compose.yml

# The test stack must send the same CSP as production, or e2e tests miss CSP breakage.
prod_csp=$(grep -o 'Content-Security-Policy "[^"]*"' nginx/dashapp.conf)
test_csp=$(grep -o 'Content-Security-Policy "[^"]*"' test-stack/proxy.conf)
check "test proxy CSP equals production CSP" test -n "$prod_csp" -a "$prod_csp" = "$test_csp"

# MCP through Nginx: long-lived streams need buffering off and the public Host.
check "MCP location disables proxy buffering" bash -c "awk '/location \/mcp/,/}/' nginx/dashapp.conf | grep -q 'proxy_buffering off'"
check "MCP location forwards Host" bash -c "awk '/location \/mcp/,/}/' nginx/dashapp.conf | grep -q 'proxy_set_header Host \$host'"
check "HSTS on every HTTPS server" test "$(grep -c 'listen 443 ssl;' nginx/dashapp.conf)" = "$(grep -c 'Strict-Transport-Security' nginx/dashapp.conf)"

# Secrets are generated on the server, never committed.
check "no secret values in deploy files" bash -c "! grep -rEn '(PASSWORD|TOKEN|SECRET|KEY)=[A-Za-z0-9]{12,}' --include='*.yml' --include='*.sh' --include='*.conf' ."

# Deploys run only through GitHub Actions and the forced-command script.
wf=../../../.github/workflows/dashapp-deploy.yml
ci_files=$(sed -n 's/^FILES=(\(.*\))$/\1/p' ci-deploy.sh | tr ' ' '\n' | sort | tr '\n' ' ')
wf_files=$(grep -o 'tar -czf "$RUNNER_TEMP/deploy.tgz" .*' "$wf" 2>/dev/null | cut -d" " -f4- | tr " " "\n" | grep -vx portal-allowed-emails | sort | tr '\n' ' ')
check "workflow bundles exactly the files ci-deploy.sh installs" test -n "$ci_files" -a "$ci_files" = "$wf_files"
check "every bundled file exists" bash -c "for f in $ci_files; do [ -f \"\$f\" ] || exit 1; done"
check "ci-deploy.sh accepts only 'deploy <40-hex sha>'" grep -q '\^\[0-9a-f\]{40}\$' ci-deploy.sh
check "ci-deploy.sh renews certificates without taking anything else" bash -c "grep -q 'renew-certificates \] && \[ -z' ci-deploy.sh"
# The Time Tracker's installers: the build puts them on the server, the downloads page lists them without anybody adding them.
check "ci-deploy.sh takes installers only as plain files with the names the build gives them" bash -c "grep -q 'publish-installers' ci-deploy.sh && grep -q 'only plain files are accepted' ci-deploy.sh && grep -q 'DashApp-Time-Tracker-' ci-deploy.sh"
check "ci-deploy.sh keeps the five newest installer versions" grep -qF 'i < ${#versions[@]} - 5' ci-deploy.sh
check "portal-tracker reads the installers read-only" bash -c "sed -n '/^  portal-tracker:/,/^  portal-bookings:/p' docker-compose.yml | grep -q '/srv/dashapp-builds/tracker:/builds:ro'"
check "nginx serves the installers on the tracker host only" bash -c "sed -n '/location \/downloads\/files\//,/^  }/p' nginx/platform.conf | grep -q 'host != tracker.dashapp.cloud'"
check "the build puts installers on the server with the restricted key" bash -c "grep -q 'publish-installers' ../../../.github/workflows/tracker-app.yml"
check "ci-deploy.sh never installs secrets" bash -c "! sed -n 's/^FILES=(\(.*\))\$/\1/p' ci-deploy.sh | grep -Eq '\.env|keyfile'"
check "rollback never removes the portal database" bash -c "grep -q \"grep -vx 'portal-mongo'\" ci-deploy.sh && grep -q \"up -d portal-mongo api website portal\" ci-deploy.sh"
# 2026-12-13: deploy.sh's portal wait looped over every `portal-*` service, portal-mongo included; it publishes no port
# 8080, so `port=$(docker compose port ...)` failed under set -euo pipefail and every deploy rolled back.
check "every portal-* service loop skips the portal database" bash -c "! grep -h \"grep '^portal-'\" deploy.sh ci-deploy.sh | grep -v \"grep -vx 'portal-mongo'\""
check "deploy.sh's portal port lookup cannot end the deploy" bash -c "grep 'port=\$(docker compose port' deploy.sh | grep -q '|| true\$'"
check "deploy.sh's portal wait gets past a service without port 8080" bash -c '
  sed -n "/^  waiting=\"\"/,/^  done/p" deploy.sh > "$1/loop.sh"
  grep -q "docker compose port" "$1/loop.sh" || exit 1
  docker() { if [ "$2" = config ]; then printf "%s\n" mongo portal-mongo portal-admin portal; elif [ "$3" = portal-admin ]; then echo 127.0.0.1:9101; else return 1; fi; }
  set -euo pipefail; . "$1/loop.sh"; [ "$waiting" = " portal-admin:9101" ]' _ "$(mktemp -d)"
check "ci-deploy frees unused images before writing anything" bash -c "awk '/docker image prune -af/{print NR; exit}' ci-deploy.sh | xargs -I{} test {} -lt \$(grep -n '^tmp=\$(mktemp' ci-deploy.sh | cut -d: -f1)"
check "ci-deploy never prunes containers or volumes" bash -c "! grep -Eq 'system prune|volume prune|container prune' ci-deploy.sh"
check "every MongoDB gets 64000 open files (1024 runs out with the portals' collections)" test "$(grep -A3 "image: mongo:8" docker-compose.yml | grep -c "nofile: { soft: 64000, hard: 64000 }")" = "$(grep -c "image: mongo:8" docker-compose.yml)"
check "compose pins app images to IMAGE_TAG" test "$(grep -c 'dashapp-\(api\|website\|portal\):\${IMAGE_TAG:-latest}' docker-compose.yml)" = 3
check "compose pins every organization portal image to IMAGE_TAG" test "$(grep -c 'dashapp-portal-[a-z]*:\${IMAGE_TAG:-latest}' docker-compose.yml)" = "$(grep -c '"port": 91' ../../platform/catalog/apps.json)"
check "deploy job runs only on main pushes" bash -c "sed -n '/^  deploy:/,/steps:/p' '$wf' | grep -q \"needs.result.result == 'success' && github.event_name != 'pull_request' && github.ref == 'refs/heads/main'\""

# Standards Portal on app.dashapp.cloud.
check "workflow bundles the portal sign-up allowlist" grep -q "deploy.tgz.* portal-allowed-emails$" "$wf"
check "ci-deploy installs the allowlist with mode 600" grep -q "install -m 0600 \"\$tmp/portal-allowed-emails\"" ci-deploy.sh
check "allowlist file is git-ignored" grep -qx "portal-allowed-emails" .gitignore
check "portal env limits sign-up and trusts only the proxy" bash -c "grep -qx 'PORTAL_PUBLIC_ORIGIN=https://app.dashapp.cloud' deploy.sh && grep -q '^PORTAL_ALLOWED_EMAILS=' deploy.sh && grep -qx 'PORTAL_TRUST_PROXY=1' deploy.sh"
check "portal port binds to 127.0.0.1 only" grep -q "\"127.0.0.1:4800:4800\"" docker-compose.yml
check "portal proxy streams job logs (buffering off)" bash -c "awk '/server_name app.dashapp.cloud;/,/^}/' nginx/dashapp.conf | grep -q 'proxy_buffering off;'"
check "portal password endpoints are rate limited" bash -c "awk '/server_name app.dashapp.cloud;/,/^}/' nginx/dashapp.conf | grep -q 'limit_req zone=portal_auth'"
check "app.dashapp.cloud certificate is issued by deploy.sh" grep -q -- "--cert-name app.dashapp.cloud" deploy.sh

# Organization portals (core/platform).
catalog=../../platform/catalog/apps.json
check "every catalog portal has a compose service on its port (127.0.0.1 only)" bash -c '
  node -e "for (const a of require(process.argv[1]).apps) console.log(a.id + \" \" + a.port)" "$1" | while read -r id port; do
    awk "/^  portal-$id:/,/^$/" docker-compose.yml | grep -q "\"127.0.0.1:$port:8080\"" || exit 1
  done' _ "$catalog"
check "every catalog portal is routed by nginx/platform.conf" bash -c '
  node -e "for (const a of require(process.argv[1]).apps) console.log(a.id + \".dashapp.cloud \" + a.port + \";\")" "$1" | while read -r line; do
    grep -qF "  $line" nginx/platform.conf || exit 1
  done' _ "$catalog"
check "nginx lets through the largest file a portal accepts" bash -c '
  max=$(sed -nE "s/^pub const MAX_SIZE_MB: u32 = ([0-9]+);.*/\1/p" ../../platform/engine/src/files.rs)
  got=$(awk "/location \/api\//,/^  }/" nginx/platform.conf | sed -nE "s/^ *client_max_body_size ([0-9]+)m;.*/\1/p")
  [ -n "$max" ] && [ -n "$got" ] && [ "$got" -gt "$max" ]'
check "ci-deploy checks the health of every portal port" bash -c '
  want=$(node -e "console.log(require(process.argv[1]).apps.map(a => a.port).join(\" \"))" "$1")
  grep -qx "PLATFORM_PORTS=\"$want\"" ci-deploy.sh' _ "$catalog"
check "deploy.sh portal list equals the catalog" bash -c '
  want=$(node -e "console.log(require(process.argv[1]).apps.map(a => a.id).join(\" \"))" "$1")
  grep -qx "PORTALS=\"$want\"" deploy.sh' _ "$catalog"
check "the image build (docker-bake.hcl) covers every catalog portal" bash -c '
  for id in $(node -e "console.log(require(process.argv[1]).apps.map(a => a.id).join(\" \"))" "$1"); do
    grep -E "^ +default = .\[" ../../platform/docker-bake.hcl | grep -qF "\\\"$id\\\"" || exit 1
  done' _ "$catalog"
check "deploy.sh generates the integrations encryption key once" bash -c "grep -q \"grep -q '^INTEGRATIONS_KEY=' platform/integrations.env\" deploy.sh && grep -q 'INTEGRATIONS_KEY=%s' deploy.sh"
check "deploy.sh shares the server's keys with the Tech container only" bash -c "grep -q 'install -m 400 -o 65532 -g 65532 platform/tech-secrets.list.tmp platform/tech-secrets.list' deploy.sh && grep -q './platform/tech-secrets.list:/run/dashapp/secrets.list:ro' docker-compose.yml && grep -q 'TECH_SECRETS_FILE: /run/dashapp/secrets.list' docker-compose.yml"
check "deploy.sh generates the HR bank sealing key once" bash -c "grep -q \"grep -q '^HR_SEAL_KEY=' platform/hr.env\" deploy.sh && grep -q 'HR_SEAL_KEY=%s' deploy.sh"
check "deploy.sh generates the key of Admin's identity documents once" bash -c "grep -q \"grep -q '^ADMIN_SEAL_KEY=' platform/admin.env\" deploy.sh && grep -q 'ADMIN_SEAL_KEY=%s' deploy.sh"
check "deploy.sh generates the Finance bank sealing key once" bash -c "grep -q \"grep -q '^FINANCE_SEAL_KEY=' platform/finance.env\" deploy.sh && grep -q 'FINANCE_SEAL_KEY=%s' deploy.sh"
check "deploy.sh generates the Developers webhook sealing key once" bash -c "grep -q \"grep -q '^DEVELOPERS_SEAL_KEY=' platform/developers.env\" deploy.sh && grep -q 'DEVELOPERS_SEAL_KEY=%s' deploy.sh"
check "deploy.sh generates the bank transit key once and shares it with the HR portal only" bash -c "grep -q \"grep -q '^BANK_TRANSIT_KEY=' platform/employee.env\" deploy.sh && grep -q 'BANK_TRANSIT_KEY=%s' deploy.sh && grep -q \"grep '^BANK_TRANSIT_KEY=' platform/employee.env >> platform/hr.env.tmp\" deploy.sh"
check "deploy.sh generates the payout transit key once and shares it with the Integrations portal only" bash -c "grep -q \"grep -q '^PAYOUT_TRANSIT_KEY=' platform/finance.env\" deploy.sh && grep -q 'PAYOUT_TRANSIT_KEY=%s' deploy.sh && grep -q \"grep '^PAYOUT_TRANSIT_KEY=' platform/finance.env >> platform/integrations.env.tmp\" deploy.sh"
check "deploy.sh generates the payments key once and shares it with the client portal only" bash -c "grep -q \"grep -q '^PAYMENTS_KEY=' platform/tech.env\" deploy.sh && grep -q 'PAYMENTS_KEY=%s' deploy.sh && grep -q \"grep '^PAYMENTS_KEY=' platform/tech.env >> platform/client.env.tmp\" deploy.sh"
check "deploy.sh generates the server tools token once and shares it with Tech only" bash -c "grep -q '\[ ! -f platform/server-tools.env \]' deploy.sh && [ \"\$(grep -c \"SERVER_TOOLS_TOKEN=' platform/server-tools.env\" deploy.sh)\" = 1 ] && grep -q 'install -m 600 platform/tech.env.tmp platform/tech.env' deploy.sh"
check "only the server tools speak to Docker, on a network with Tech alone and without a port" bash -c "
  [ \"\$(grep -c '/var/run/docker.sock:' docker-compose.yml)\" = 1 ] &&
  awk '/^  worker-server-tools:/,/^$/' docker-compose.yml | grep -q '/var/run/docker.sock:' &&
  awk '/^  worker-server-tools:/,/^$/' docker-compose.yml | grep -q 'networks: \[server-tools\]' &&
  ! awk '/^  worker-server-tools:/,/^$/' docker-compose.yml | grep -q 'ports:' &&
  [ \"\$(grep -c 'networks: .*server-tools' docker-compose.yml)\" = 2 ]"
check "a build of apps goes to the folder that the server tools and the downloads page read" bash -c "
  awk '/^  worker-server-tools:/,/^$/' docker-compose.yml | grep -q '/srv/dashapp-builds:/builds$' &&
  awk '/^  worker-server-tools:/,/^$/' docker-compose.yml | grep -q 'INSTALLERS_HOST_DIR: /srv/dashapp-builds$' &&
  awk '/^  portal-tracker:/,/^$/' docker-compose.yml | grep -q '/srv/dashapp-builds/tracker:/builds:ro$' &&
  grep -q 'IMAGE: suryanshbusiness/dashapp-app-builder$' ../../../.github/workflows/app-builder.yml &&
  grep -q 'APP_BUILDER_IMAGE: suryanshbusiness/dashapp-app-builder:latest$' docker-compose.yml"
check "the image build covers every worker" bash -c '
  for d in ../../platform/workers/*/; do grep -A3 "variable \"WORKERS\"" ../../platform/docker-bake.hcl | grep -qF "$(basename "$d")" || exit 1; done'
check "deploy.sh gives every portal the cache of core/infra, and none when it is not there" bash -c "grep -q '/opt/dashapp-infra/.env' deploy.sh && grep -q 'REDIS_URL=redis://:%s@redis:6379/0' deploy.sh"
check "the super-admin sends access emails through the private Postfix relay" bash -c "grep -q 'PORTAL_SMTP_URL=smtp://postfix:587' deploy.sh && grep -q 'networks: \[portal, platform, mail\]' docker-compose.yml"
check "the platform certificate is expanded when a portal is added" bash -c "grep -q '! platform_cert_covers \"\${hosts\[@\]}\"; then' deploy.sh && grep -q -- '--expand --cert-name platform.dashapp.cloud' deploy.sh"
check "a portal without DNS does not hold back the certificate of the others" bash -c "! grep -q 'missing\[@\]} -eq 0 \]; then' deploy.sh && grep -q 'hosts+=(' deploy.sh"
check "compose leaves container variables to the container (\$\$VAR, not \$VAR)" bash -c "! grep -nE '(^|[^\$])\\\$[A-Z_]{3,}' docker-compose.yml | grep -v '\${IMAGE_TAG'"
check "deploy.sh declares the event exchanges before topic permissions" bash -c "awk '/import_definitions/{d=NR} /set_topic_permissions/{t=NR} END{exit !(d && t && d < t)}' deploy.sh && grep -q '\"name\":\"dashapp.events\",\"vhost\":\"/\",\"type\":\"topic\",\"durable\":true' deploy.sh && grep -q '\"name\":\"dashapp.dlx\",\"vhost\":\"/\",\"type\":\"direct\",\"durable\":true' deploy.sh"
check "RabbitMQ publishes no port" bash -c "! awk '/^  rabbitmq:/,/^  platform-mongo:/' docker-compose.yml | grep -q 'ports:'"
check "platform MongoDB publishes no port and runs with a keyfile" bash -c "awk '/^  platform-mongo:/,/^$/' docker-compose.yml | grep -q -- '--keyFile' && ! awk '/^  platform-mongo:/,/^$/' docker-compose.yml | grep -q 'ports:'"
check "portals mount only the SSO public key" bash -c "grep -q './sso/public.pem:/run/sso/public.pem:ro' docker-compose.yml && [ \"\$(grep -c 'sso/private.pem' docker-compose.yml)\" = 1 ]"
check "platform.conf is enabled only when its certificate exists" bash -c "grep -B1 'ln -sf /etc/nginx/sites-available/dashapp-platform.conf' deploy.sh | grep -q 'PLATFORM_CERT'"
check "portals may publish only their own events" grep -q 'set_topic_permissions -p / "\$1" dashapp.events' deploy.sh
check "server secrets are git-ignored" bash -c "grep -qx 'sso/' .gitignore && grep -qx 'platform/' .gitignore && grep -qx '*.env' .gitignore"

# Full Nginx syntax check with dummy certificates (needs Docker).
if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
  tmp=$(mktemp -d)
  # One dummy certificate per name that dashapp.conf references.
  for h in $(sed -n "s|.*/etc/letsencrypt/live/\([^/]*\)/fullchain.pem;|\1|p" nginx/dashapp.conf nginx/platform.conf | sort -u); do
    mkdir -p "$tmp/le/live/$h"
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 1 -subj "/CN=$h" \
      -keyout "$tmp/le/live/$h/privkey.pem" -out "$tmp/le/live/$h/fullchain.pem" >/dev/null 2>&1
  done
  check "nginx -t accepts the production config" docker run --rm \
    -v "$PWD/nginx/dashapp.conf:/etc/nginx/conf.d/default.conf:ro" \
    -v "$PWD/nginx/platform.conf:/etc/nginx/conf.d/platform.conf:ro" \
    -v "$PWD/nginx/tls.conf:/etc/nginx/snippets/dashapp-tls.conf:ro" \
    -v "$tmp/le:/etc/letsencrypt:ro" nginx:alpine nginx -t
  rm -rf "$tmp"
else
  echo "SKIP  nginx -t (Docker not available)"
fi

echo "== $pass passed, $fail failed"
[ "$fail" -eq 0 ]
