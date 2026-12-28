#!/bin/sh
# Runs the application in a virtual screen, logged in on demo servers.
# See docs/DEVELOPMENT.md.
set -eu
cd "$(dirname "$0")/.."
screen=${SCREEN:-97}
state=${TMPDIR:-/tmp}/turbocord-try-$screen
export DISPLAY=":$screen"
unset WAYLAND_DISPLAY || true

stop() {
    if [ -f "$state/pid" ]; then
        kill "$(cat "$state/pid")" 2>/dev/null || true
        rm -f "$state/pid"
        sleep 1
    fi
}

command=${1:-}
[ $# -eq 0 ] || shift
case $command in
start)
    stop
    rm -rf "$state"
    mkdir -p "$state/data"
    size=${SIZE:-1280x800}
    if ! xdotool getdisplaygeometry >/dev/null 2>&1; then
        Xvfb "$DISPLAY" -screen 0 1280x800x24 >/dev/null 2>&1 &
        sleep 1
    fi
    printf '[settings]\n%s\n' "${SETTINGS:-}" >"$state/data/config.toml"
    printf '{"interface":{"window":{"x":0,"y":0,"width":%s,"height":%s}}}' "${size%x*}" "${size#*x}" \
        >"$state/data/state.json"
    login=
    for port in "$@"; do
        token=$(sed -n "s/^${PERSON:-loic} //p" "${TMPDIR:-/tmp}/turbocord-demo-$port.tokens")
        login="$login http://127.0.0.1:$port ${PERSON:-loic} token:$token;"
    done
    LC_ALL=${LANGUAGE:-en_US.UTF-8} TURBOCORD_DATA_DIR=$state/data TURBOCORD_DEV_LOGIN=${login%;} \
        "${CARGO_TARGET_DIR:-target}/debug/turbocord" >"$state/log" 2>&1 &
    echo $! >"$state/pid"
    sleep 5
    # Without a window manager, nobody gives the focus.
    xdotool search --name TurboCord windowfocus
    ;;
do)
    xdotool "$@"
    ;;
shot)
    sleep 1
    import -window root "$1"
    ;;
stop)
    stop
    ;;
*)
    echo "usage: try-app.sh start [PORT…] | do XDOTOOL… | shot FILE | stop" >&2
    exit 2
    ;;
esac
