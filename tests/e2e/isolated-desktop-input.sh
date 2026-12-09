#!/usr/bin/env bash
# Read synthetic input from stdin for an observed, focused guest application window.
set -Eeuo pipefail
umask 077
systemd-detect-virt --quiet --vm
run=$(realpath "${1:?Usage: isolated-desktop-input.sh RUN_DIRECTORY PID WINDOW_ID}")
pid=${2:?Missing expected packaged process ID}
window=${3:?Missing observed window ID}
[[ "$pid" =~ ^[0-9]+$ && "$window" =~ ^[0-9]+$ ]]
[[ -O "$run/control.env" ]]
source "$run/control.env"
[[ "$(readlink -f "/proc/$pid/exe")" == "$HOME/cords-package/bin/Cords" ]]
[[ "$(xdotool getwindowpid "$window")" == "$pid" ]]
[[ "$(xdotool getactivewindow)" == "$window" ]]
[[ "$(xdotool getwindowfocus)" == "$window" ]]

# No explicit destination: the usual Qt focus handling must see the events.
# The caller must observe the password or claim field before piping input.
# Never print stdin or retain it in a file or process argument.
xdotool type --clearmodifiers --file -
