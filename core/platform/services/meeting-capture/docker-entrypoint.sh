#!/bin/sh
# Starts the display and the sound server the browser needs, then the worker.
# Xvfb gives the headful Chromium a screen; a per-user PulseAudio (no system daemon, never exits when idle) gives it
# somewhere to play. Each session loads its own null sink at run time; `idle` is only the default output.
set -eu

mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
rm -f "/tmp/.X${DISPLAY#:}-lock"

Xvfb "$DISPLAY" -screen 0 1280x720x24 -nolisten tcp >/dev/null 2>&1 &

pulseaudio --daemonize=yes --exit-idle-time=-1 --disallow-exit --log-target=stderr -n \
  --load=module-native-protocol-unix \
  --load="module-null-sink sink_name=idle sink_properties=device.description=idle"

tries=0
until pactl info >/dev/null 2>&1 && [ -e "/tmp/.X11-unix/X${DISPLAY#:}" ]; do
  tries=$((tries + 1))
  if [ "$tries" -ge 50 ]; then
    echo '{"level":"warn","component":"meeting-capture","operation":"entrypoint.not_ready"}' >&2
    exit 1
  fi
  sleep 0.2
done
pactl set-default-sink idle

exec "$@"
