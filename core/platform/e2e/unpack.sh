#!/usr/bin/env bash
# The server and the web app out of portal images, without starting them: <folder>/<id>/portal and <folder>/<id>/web.
#   PORTAL_IMAGES='suryanshbusiness/dashapp-portal-{id}:<commit>' bash core/platform/e2e/unpack.sh <folder> <id> ...
# A portal that is in the folder already is left as it is, so its image is not asked for.
set -euo pipefail
export DIR=$1; shift

unpack() {
  local id=$1 image=${PORTAL_IMAGES//'{id}'/$1} box
  [ ! -e "$DIR/$id/portal" ] || return 0
  # The registry answers with a 502 now and then: that says nothing about the portals.
  for wait in 5 15 45 0; do
    docker pull --quiet "$image" >/dev/null && break
    [ "$wait" != 0 ] || return 1
    sleep "$wait"
  done
  box=$(docker create "$image")
  mkdir -p "$DIR/$id"
  docker cp --quiet "$box:/app/portal" "$DIR/$id/portal"
  docker cp --quiet "$box:/app/web" "$DIR/$id/web"
  docker rm "$box" >/dev/null
}
export -f unpack
export PORTAL_IMAGES

printf '%s\n' "$@" | xargs -P 6 -I '{}' bash -euo pipefail -c 'unpack "$1"' _ '{}'
