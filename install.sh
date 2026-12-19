#!/usr/bin/env bash
# Install ZENTOP for the current user from source or an extracted release.
set -euo pipefail

usage() {
    printf 'Usage: bash %s [--uninstall | --rapl | --remove-rapl]\n' "$0" >&2
    exit 2
}

if (( $# > 1 )); then usage; fi
action=${1-}
project_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
crate_dir="$project_dir/ZENTOP RUST"
data_dir=${XDG_DATA_HOME:-$HOME/.local/share}
[[ $data_dir == /* ]] || data_dir=$HOME/.local/share
install_dir="$data_dir/zentop"
releases_dir="$install_dir/rust-releases"
executable="$install_dir/zentop"
desktop_dir="$data_dir/applications"
menu="$desktop_dir/zentop.desktop"
bin_dir="$HOME/.local/bin"
rapl_rule=/etc/udev/rules.d/70-zentop-rapl.rules
legacy_rapl_rule=/etc/udev/rules.d/70-intel-rapl.rules

case $action in
    --rapl)
        user=${SUDO_USER:-$(id -un)}
        getent group rapl >/dev/null || sudo groupadd --system rapl
        sudo usermod -aG rapl "$user"
        sudo tee "$rapl_rule" >/dev/null << 'RULES'
# zentop: allow the rapl group to read the powercap energy counters.
ACTION=="add", SUBSYSTEM=="powercap", KERNEL=="intel-rapl:*|intel-rapl-mmio:*", RUN+="/usr/bin/chgrp rapl /sys%p/energy_uj", RUN+="/usr/bin/chmod g+r /sys%p/energy_uj"
RULES
        if [[ -f $legacy_rapl_rule ]] && grep -q 'chgrp rapl' "$legacy_rapl_rule"; then
            sudo rm -- "$legacy_rapl_rule"
        fi
        if sudo udevadm control --reload 2>/dev/null &&
           sudo udevadm trigger --subsystem-match=powercap --action=add 2>/dev/null; then
            printf 'Log out and back in to use the rapl group.\n'
        else
            printf 'RAPL rule installed. Reboot once to apply it.\n'
        fi
        exit 0
        ;;
    --remove-rapl)
        user=${SUDO_USER:-$(id -un)}
        sudo rm -f -- "$rapl_rule"
        sudo gpasswd -d "$user" rapl 2>/dev/null || true
        sudo udevadm control --reload 2>/dev/null || true
        printf 'RAPL access removed. The counters return to root-only access after reboot.\n'
        exit 0
        ;;
    ''|--uninstall) ;;
    *) usage ;;
esac

if [[ -z $action && $executable == *[[:cntrl:]=]* ]]; then
    printf 'The installation path cannot be used in a desktop launcher: %s\n' "$executable" >&2
    exit 1
fi

mkdir -p -- "$install_dir"
exec {lock_fd}>>"$install_dir/.install.lock"
flock "$lock_fd"
# Escape the Exec value once for a desktop-entry string and once for argv.
exec_value=$(printf '%s' "$executable" | sed -e 's/\\/\\\\\\\\/g' -e 's/["$`]/\\\\&/g' -e 's/%/%%/g')

cli="$bin_dir/zentop"
owns_menu() {
    [[ -f $menu && ! -L $menu ]] &&
        grep -Fxq 'Name=zentop' "$menu" &&
        grep -Fxq -e "Exec=/usr/bin/env -- \"$exec_value\"" -e "Exec=$executable" "$menu"
}

owns_executable() {
    if [[ -L $executable ]]; then
        [[ $(readlink -- "$executable") =~ ^rust-releases/[0-9a-f]{64}(\.[a-zA-Z0-9]{6})?/zentop$ ]]
    else
        # Vala installed a regular file with a direct Exec entry.
        [[ -f $executable && -x $executable ]] && owns_menu &&
            grep -Fxq "Exec=$executable" "$menu"
    fi
}

bundle_digest() {
    (cd -- "$1" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) | sha256sum
}

owns_target() {
    case $1 in
        "$cli") [[ -L $cli && $(readlink -- "$cli") == "$executable" ]] ;;
        "$menu") owns_menu ;;
        "$executable") owns_executable ;;
    esac
}

check_targets() {
    local path
    owned=()
    for path in "$executable" "$menu" "$cli"; do
        [[ -e $path || -L $path ]] || continue
        if owns_target "$path"; then
            owned+=("$path")
        else
            printf 'Keeping unrecognized file at %s\n' "$path" >&2
            [[ $action == --uninstall ]] || exit 1
        fi
    done
}

check_targets
if [[ $action == --uninstall ]]; then
    if (( ${#owned[@]} )); then
        rm -f -- "${owned[@]}"
        # Only remove versioned bundles. Preserve unrelated files in these directories.
        if [[ ! -L $releases_dir ]]; then
            for bundle in "$releases_dir"/*; do
                [[ ${bundle##*/} =~ ^[0-9a-f]{64}(\.[a-zA-Z0-9]{6})?$ ]] || continue
                [[ ! -L $bundle && -f $bundle/zentop && -f $bundle/themes/default.css ]] || continue
                name=${bundle##*/}
                if digest=$(bundle_digest "$bundle") && [[ ${digest%% *} == "${name%%.*}" ]] &&
                   extra=$(find "$bundle" ! -type f ! -type d -print -quit) && [[ -z $extra ]]; then
                    rm -rf -- "$bundle"
                else
                    printf 'Keeping modified bundle at %s\n' "$bundle" >&2
                fi
            done
        fi
        rmdir -- "$releases_dir" "$install_dir/themes" "$install_dir/fonts" 2>/dev/null || true
    fi
    # Keep the lock file so another installer always locks the same inode.
    printf 'ZENTOP removed. User settings were kept.\n'
    if [[ -f $rapl_rule ]]; then
        printf 'To revoke RAPL access, run bash "%s" --remove-rapl.\n' "$0"
    fi
    exit 0
fi

if [[ -f $crate_dir/Cargo.toml ]]; then
    cargo build --release --locked --manifest-path "$crate_dir/Cargo.toml" --target-dir "$crate_dir/target"
    binary="$crate_dir/target/release/zentop"
elif [[ -f $project_dir/zentop && -x $project_dir/zentop ]]; then
    binary="$project_dir/zentop"
else
    printf 'The Rust source tree or the release binary must be beside the installer.\n' >&2
    exit 1
fi

mkdir -p -- "$releases_dir" "$desktop_dir" "$bin_dir"
stage= desktop_stage= bin_stage=
cleanup() {
    if [[ -n $stage ]]; then rm -rf -- "$stage"; fi
    if [[ -n $desktop_stage ]]; then rm -f -- "$desktop_stage"; fi
    if [[ -n $bin_stage ]]; then rm -rf -- "$bin_stage"; fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

stage=$(mktemp -d -- "$releases_dir/.install.XXXXXX")
desktop_stage=$(mktemp -- "$desktop_dir/.zentop.XXXXXX")
bin_stage=$(mktemp -d -- "$bin_dir/.zentop.XXXXXX")
mkdir -- "$stage/bundle"
install -m 755 -- "$binary" "$stage/bundle/zentop"
cp -RL -- "$project_dir/themes" "$project_dir/fonts" "$stage/bundle/"
test -s "$stage/bundle/themes/default.css"
test -s "$stage/bundle/themes/upgraded/default.css"
test -s "$stage/bundle/fonts/Inter-Regular.otf"

digest=$(bundle_digest "$stage/bundle")
release_name=${digest%% *}
release_dir="$releases_dir/$release_name"
if [[ -e $release_dir || -L $release_dir ]]; then
    if [[ ! -x $release_dir/zentop ]] || [[ $(bundle_digest "$release_dir") != "$digest" ]]; then
        release_name+=".${stage##*.}"
        release_dir="$releases_dir/$release_name"
    fi
fi
if [[ ! -d $release_dir ]]; then
    mv -T -- "$stage/bundle" "$release_dir"
fi

cat > "$desktop_stage" <<DESKTOP
[Desktop Entry]
Type=Application
Name=zentop
GenericName=System Monitor
Comment=Processes, resources, power, temperatures and disks
Exec=/usr/bin/env -- "$exec_value"
Icon=utilities-system-monitor
Categories=System;Monitor;GTK;
Keywords=task;process;cpu;memory;temperature;power;
Terminal=false
StartupNotify=true
DESKTOP
chmod 644 -- "$desktop_stage"
ln -s -- "$executable" "$bin_stage/zentop"
ln -s -- "rust-releases/$release_name/zentop" "$stage/zentop"

# Build and staging may have taken a while. Check again before replacing anything.
check_targets
# Publish the executable last. The old and new launchers use the same path.
mv -Tf -- "$desktop_stage" "$menu"
mv -Tf -- "$bin_stage/zentop" "$bin_dir/zentop"
mv -Tf -- "$stage/zentop" "$executable"
printf 'Installed ZENTOP Rust. Open zentop from your application menu.\n'
