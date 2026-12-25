#!/usr/bin/env bash
# The portals' end-to-end and accessibility tests in one command, on a clean ubuntu-24.04 with Node 24 and Docker:
#   PORTAL_IMAGES='suryanshbusiness/dashapp-portal-{id}:<commit>' bash core/platform/e2e/ci.sh 1/4
# The portals under test come from, in this order:
#   PORTAL_IMAGES            their images, `{id}` standing for the portal: the files production will run
#   core/platform/out/<id>/  the files the images job puts into those images ("portal" and "web")
#   PORTAL_BIN, PORTAL_WEB   anywhere else (README.md)
# MongoDB is started in Docker unless TEST_MONGODB_URI names one; RabbitMQ is used when TEST_AMQP_URL names one.
# Ends with an error when a test fails or a page has a finding. REPORT_DIR gets the totals for the pull request.
set -euo pipefail
cd "$(dirname "$0")"
SHARD=${1:-1/1}
OUT=$PWD/../out
WORK=$(mktemp -d)
MONGO=
RABBIT=

finish() {
  [ -z "$MONGO" ] || docker rm -f mongo >/dev/null 2>&1 || true
  [ -z "$RABBIT" ] || docker rm -f e2e-rabbit >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap finish EXIT

portals() {
  if [ -n "${E2E_PORTALS:-}" ]; then tr -s ', ' '\n' <<<"$E2E_PORTALS" | sed '/^$/d'
  else node -p 'require("../catalog/apps.json").apps.map((app) => app.id).join("\n")'; fi
}

if [ -n "${PORTAL_IMAGES:-}" ]; then
  portals | xargs bash unpack.sh "$WORK"
  export PORTAL_BIN="$WORK/{id}/portal" PORTAL_WEB="$WORK/{id}/web"
elif [ -z "${PORTAL_BIN:-}" ] && [ -d "$OUT" ]; then
  # Only what this build made; and a download of an artifact loses the right to run.
  E2E_PORTALS=${E2E_PORTALS:-$(cd "$OUT" && ls -m)}
  export E2E_PORTALS PORTAL_BIN="$OUT/{id}/portal" PORTAL_WEB="$OUT/{id}/web"
  chmod +x "$OUT"/*/portal
fi

if [ -z "${TEST_MONGODB_URI:-}" ]; then
  bash ../../ci/mongo.sh
  MONGO=started # only now: a container of that name that was here before stays
fi

npm ci --no-audit --no-fund
[ -n "${E2E_CHANNEL:-}" ] || npx playwright install --with-deps --only-shell chromium
echo "Portals under test: $(portals | paste -sd ' ')"
failed=0
npx playwright test --shard="$SHARD" || failed=1

# Several portals joined by events (tests/together.spec.ts), once, when all of them are under test.
if [[ $SHARD == 1/* ]] && [ "$(portals | grep -cxE 'customers|dine|salon|developers|fleet')" = 5 ]; then
  cp test-results/a11y-findings.json "$WORK/" # this run writes its own
  docker run -d --name e2e-rabbit -p 5673:5672 rabbitmq:4-alpine >/dev/null
  RABBIT=started
  # As its own user: root, asking before the server has started, would make its cookie, and the server could not read it.
  timeout 90 bash -c 'until docker exec -u rabbitmq e2e-rabbit rabbitmq-diagnostics -q check_port_connectivity >/dev/null 2>&1; do sleep 1; done'
  REPORT_DIR='' E2E_TOGETHER=1 TEST_AMQP_URL='amqp://guest:guest@localhost:5673/%2f' \
    npx playwright test tests/together.spec.ts --output test-results/together || failed=1
  cp "$WORK/a11y-findings.json" test-results/
fi
exit "$failed"
