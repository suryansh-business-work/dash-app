#!/usr/bin/env bash
# Gives the images of a commit that already passed this commit's tag too, so what did not change is not built again.
#   bash core/ci/reuse-images.sh <passed commit> <new commit> <image> ...
# Prints the images that could not be reused, one per line: those have to be built. Docker Hub refuses when it is asked too
# often: what it refused is asked again after a while (REUSE_WAIT seconds, longer each time, three times). The reason of
# every refusal goes to stderr.
set -uo pipefail
from="$1" to="$2"; shift 2
[ -n "$from" ] || { printf '%s\n' "$@"; exit 0; }
left=("$@")
for round in 1 2 3 4; do
  refused=()
  for image in "${left[@]}"; do
    why=$(docker buildx imagetools create -t "$image:$to" "$image:$from" 2>&1 >/dev/null) && continue
    echo "$image: $(tail -n 1 <<<"$why")" >&2
    # There is no such image: asking again does not help.
    if grep -qiE 'not found|manifest unknown|does not exist' <<<"$why"; then echo "$image"; else refused+=("$image"); fi
  done
  left=("${refused[@]}")
  [ "${#left[@]}" -gt 0 ] || exit 0
  [ "$round" -eq 4 ] || sleep $((${REUSE_WAIT:-60} * round))
done
printf '%s\n' "${left[@]}"
