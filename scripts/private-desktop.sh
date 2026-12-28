#!/bin/sh
# Runs a command inside a desktop of its own, which nobody can see and which has
# its own clipboard. For tests on Linux, so that none can touch the real one.
#
#   scripts/private-desktop.sh <command> [argument ...]
#   DESKTOP=hyprland scripts/private-desktop.sh ...     Hyprland instead of sway
#   SCREEN=2560x1600 SCALE=2 scripts/private-desktop.sh ...
#
# Inside, there is no way to the user's session. The runtime folder, the home
# folder, /tmp and D-Bus are new and empty, screens and keyboards are missing, and
# the only network is the loopback interface. Of the user's files only this project
# can be changed. Everything ends with the command.
#
# It ends with 2 if this computer lacks a program, and with 3 if the desktop did not
# start.
set -eu

# The name of the first process shows whether this is really inside.
if [ "${CLIPPOND_PRIVATE_DESKTOP:-}" != inside ] || [ "$(cat /proc/1/comm)" != bwrap ]; then
    for program in bwrap dbus-run-session sway; do
        if ! command -v $program >/dev/null; then
            echo "This needs $program." >&2
            exit 2
        fi
    done
    here=$(cd "$(dirname "$0")" && pwd)
    work=$(mktemp -d "${TMPDIR:-/tmp}/clippond-desktop.XXXXXX")
    trap 'rm -rf "$work"' EXIT
    trap 'exit 130' INT TERM
    mkdir -m 700 "$work/run" "$work/home"
    # Knows no services, or the bus would start half of a desktop.
    cat >"$work/bus.conf" <<END
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/run</listen>
  <policy context="default">
    <allow own="*"/>
    <allow send_type="*"/>
    <allow receive_type="*"/>
  </policy>
</busconfig>
END
    cards=
    for card in /dev/dri/renderD*; do
        [ ! -e "$card" ] || cards="$cards --dev-bind $card $card"
    done
    unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY HYPRLAND_INSTANCE_SIGNATURE SWAYSOCK \
        DBUS_SESSION_BUS_ADDRESS DBUS_SYSTEM_BUS_ADDRESS \
        XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME
    project=$(dirname "$here")
    # shellcheck disable=SC2086
    bwrap --ro-bind / / --dev /dev $cards --proc /proc --tmpfs /run --tmpfs /tmp \
        --bind "$project" "$project" --bind "$work" "$work" \
        --bind "$work/run" "/run/user/$(id -u)" \
        --unshare-pid --unshare-net --unshare-ipc --die-with-parent \
        --setenv XDG_RUNTIME_DIR "/run/user/$(id -u)" --setenv HOME "$work/home" \
        --setenv CARGO_HOME "${CARGO_HOME:-$HOME/.cargo}" \
        --setenv RUSTUP_HOME "${RUSTUP_HOME:-$HOME/.rustup}" \
        --setenv CLIPPOND_PRIVATE_DESKTOP inside \
        dbus-run-session --config-file "$work/bus.conf" -- "$here/private-desktop.sh" "$@"
    exit
fi

# A crash in here is nothing that the user should hear about.
ulimit -c 0

wait_for() {
    for _ in $(seq 500); do
        [ ! -S "$XDG_RUNTIME_DIR/$1" ] || return 0
        sleep 0.01
    done
    echo "The private desktop did not start:" >&2
    tail -30 "$HOME/$2.log" >&2
    exit 3
}

cat >"$HOME/sway.conf" <<END
xwayland disable
default_border none
output HEADLESS-1 resolution ${SCREEN:-1920x1080}@60Hz scale ${SCALE:-1}
END
shim=
if [ "${DESKTOP:-sway}" = hyprland ]; then
    shim=$HOME/shim.so
    cc -shared -fPIC -o "$shim" "$(dirname "$0")/hyprland-in-sway.c"
fi
LD_PRELOAD=$shim WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
    sway -c "$HOME/sway.conf" >"$HOME/sway.log" 2>&1 &
wait_for wayland-1 sway
export WAYLAND_DISPLAY=wayland-1 XDG_CURRENT_DESKTOP=sway
SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*)
export SWAYSOCK

# Hyprland can't start without a display, so it gets a window inside sway.
if [ "${DESKTOP:-sway}" = hyprland ]; then
    cat >"$HOME/hyprland.lua" <<END
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = ${SCALE:-1} })
hl.config({
    misc = {
        disable_hyprland_logo = true, disable_splash_rendering = true,
        -- Its own warnings would lie over what a test looks at.
        disable_xdg_env_checks = true, disable_watchdog_warning = true,
    },
    ecosystem = { no_update_news = true, no_donation_nag = true },
    xwayland = { enabled = false },
})
END
    HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_RT=1 \
        HYPRLAND_NO_CRASHREPORTER=1 \
        Hyprland --config "$HOME/hyprland.lua" >"$HOME/hyprland.log" 2>&1 &
    wait_for wayland-2 hyprland
    HYPRLAND_INSTANCE_SIGNATURE=$(ls "$XDG_RUNTIME_DIR/hypr" | head -1)
    wait_for "hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock" hyprland
    export WAYLAND_DISPLAY=wayland-2 XDG_CURRENT_DESKTOP=Hyprland HYPRLAND_INSTANCE_SIGNATURE
fi

"$@"
