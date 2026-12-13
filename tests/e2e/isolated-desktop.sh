#!/usr/bin/env bash
# Run on the disposable Linux GUI guest. No X11 forwarding or clipboard bridge.
set -Eeuo pipefail
umask 077
package=$(realpath "${1:?Usage: isolated-desktop.sh PACKAGE_DIRECTORY RUN_DIRECTORY CA_FILE}")
run=$(realpath -m "${2:?Missing private run directory}")
ca=$(realpath "${3:?Missing run CA}")
extra_member=${4:-0}
allow_crash=${5:-0}
[[ -x "$package/bin/Cords" && -f "$ca" ]]
systemd-detect-virt --quiet --vm
mkdir -m 700 -- "$run"
exec timeout 900 xvfb-run --auto-servernum --server-args='-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$package" "$run" "$ca" "$extra_member" "$allow_crash" <<'GUEST'
set -Eeuo pipefail
package=$1 run=$2 ca=$3 extra_member=$4 allow_crash=$5
export QT_QPA_PLATFORM=xcb QT_QUICK_BACKEND=software LIBGL_ALWAYS_SOFTWARE=1
unset WAYLAND_DISPLAY WAYLAND_SOCKET SSH_AUTH_SOCK
openbox --sm-disable > "$run/window-manager.log" 2>&1 &
wm=$!
owner= member= bravo=
trap 'kill "$wm" ${owner:+"$owner"} ${member:+"$member"} ${bravo:+"$bravo"} 2>/dev/null || true; wait || true' EXIT
for attempt in {1..50}; do
    if xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id'; then break; fi
    sleep 0.1
done
xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id'
mkdir -m 700 "$run/owner" "$run/member"
CORDS_CLIENT_STATE="$run/owner" CORDS_CLIENT_CA="$ca" \
    "$package/bin/Cords" --window-size 1080x760 > "$run/owner.log" 2>&1 &
owner=$!
if [[ "$extra_member" == 1 ]]; then
    mkdir -m 700 "$run/bravo"
    CORDS_CLIENT_STATE="$run/bravo" CORDS_CLIENT_CA="$ca" \
        "$package/bin/Cords" --window-size 1080x760 > "$run/bravo.log" 2>&1 &
    bravo=$!
    timeout 15 xdotool search --sync --onlyvisible --pid "$bravo" > /dev/null
fi
start_member() {
    CORDS_CLIENT_STATE="$run/member" CORDS_CLIENT_CA="$ca" \
        "$package/bin/Cords" --window-size 1080x760 >> "$run/member.log" 2>&1 &
    member=$!
    timeout 15 xdotool search --sync --onlyvisible --pid "$member" > /dev/null
    printf 'export DISPLAY=%q XAUTHORITY=%q\nOWNER_PID=%q MEMBER_PID=%q BRAVO_PID=%q\n' \
        "$DISPLAY" "$XAUTHORITY" "$owner" "$member" "$bravo" > "$run/control.env.pending"
    mv -- "$run/control.env.pending" "$run/control.env"
}
timeout 15 xdotool search --sync --onlyvisible --pid "$owner" > /dev/null
start_member
report_exit() {
    local name=$1 pid=$2 status=0
    wait "$pid" || status=$?
    printf 'Native %s process exited (status %s)\n' "$name" "$status" >&2
}
while [[ ! -e "$run/stop" ]]; do
    if ! kill -0 "$owner"; then report_exit owner "$owner"; exit 1; fi
    if [[ -n "$bravo" ]] && ! kill -0 "$bravo"; then report_exit bravo "$bravo"; exit 1; fi
    if ! kill -0 "$member"; then
        # An ordinary restart requires a clean exit. A dedicated fault run may
        # arm one SIGKILL against this exact member PID.
        if [[ ! -f "$run/restart-member" ]]; then report_exit member "$member"; exit 1; fi
        expected=$(< "$run/restart-member")
        status=0
        wait "$member" || status=$?
        if [[ "$allow_crash" == 1 && "$expected" == "SIGKILL $member" && "$status" == 137 ]]; then
            printf 'SIGKILL %s %s\n' "$member" "$status" >> "$run/member-crash-receipts.txt"
        elif [[ -n "$expected" || "$status" != 0 ]]; then
            printf 'Unexpected native member exit (status %s)\n' "$status" >&2
            exit 1
        fi
        rm -- "$run/restart-member"
        start_member
    fi
    sleep 1
done
[[ -e "$run/stop" ]]
GUEST
