#!/usr/bin/env bash
# Build the current checkout as a release binary and start it as a separate
# instance next to the installed CresoEdit, to try out what is on main.
#
# By default the instance gets a fresh, throwaway profile (config, data, state,
# cache under target/try-build/profile), so the onboarding shows and the real
# config stays untouched. The installed app is not replaced.
#
# Usage: ./scripts/try-build.sh [--keep-profile] [--real-profile] [--no-pull]
#   --keep-profile  Reuse the throwaway profile from the last run instead of
#                   starting fresh (no onboarding the second time).
#   --real-profile  Use your normal config and data (projects, chats, settings).
#   --no-pull       Do not update main from origin before building.
# Linux only; on macOS use scripts/bundle-macos.sh with CRESO_BUNDLE_DIR.
set -euo pipefail

# The instance is isolated through XDG_* folders and started with setsid, both
# Linux-only: on macOS the dirs crate ignores XDG_* (the "throwaway" profile
# would be the real one) and setsid does not exist. Stop before the long build.
if [ "$(uname -s)" != Linux ]; then
    echo "try-build.sh runs on Linux; on macOS use CRESO_BUNDLE_DIR=\"\$PWD/target/try-build/CresoEdit.app\" ./scripts/bundle-macos.sh instead." >&2
    exit 1
fi

root_dir="$(cd "$(dirname "$0")/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-"$root_dir/target"}"
try_dir="$target_dir/try-build"
profile_dir="$try_dir/profile"
log_file="$try_dir/cresoedit.log"

profile=fresh
pull=1
for arg in "$@"; do
    case "$arg" in
        --keep-profile) profile=keep ;;
        --real-profile) profile=real ;;
        --no-pull) pull=0 ;;
        -h | --help)
            sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "Unknown option: $arg (see --help)" >&2
            exit 1
            ;;
    esac
done

cd "$root_dir"

if [ "$pull" = 1 ]; then
    branch="$(git rev-parse --abbrev-ref HEAD)"
    if [ "$branch" != "main" ]; then
        echo "==> On branch '$branch', not pulling (building it as it is)."
    elif [ -n "$(git status --porcelain --untracked-files=no)" ]; then
        echo "==> main has local changes, not pulling (building it as it is)."
    else
        echo "==> Updating main from origin..."
        git pull --ff-only --quiet
    fi
fi

# whisper.cpp is built with CMake. Without a system cmake, use
# one from a venv at a fixed path: CMake caches remember the cmake path, so a
# throwaway location would break the next incremental build.
if ! command -v cmake >/dev/null 2>&1; then
    cmake_venv="$target_dir/tools/cmake-venv"
    if [ ! -x "$cmake_venv/bin/cmake" ]; then
        if ! command -v uv >/dev/null 2>&1; then
            echo "cmake is missing. Install it (e.g. 'sudo pacman -S cmake') or install uv." >&2
            exit 1
        fi
        echo "==> No system cmake, installing one into $cmake_venv..."
        uv venv --quiet "$cmake_venv"
        uv pip install --quiet --python "$cmake_venv/bin/python" cmake
    fi
    export PATH="$cmake_venv/bin:$PATH"
fi

echo "==> Building release binary ($(git log -1 --format='%h %s'))..."
cargo rustc --locked --release --package creso-app --bin cresoedit -- \
    -C linker="$root_dir/scripts/link-ordered.py"
binary="$target_dir/release/cresoedit"

mkdir -p "$try_dir"
env_args=()
case "$profile" in
    fresh | keep)
        if [ "$profile" = fresh ]; then
            rm -rf "$profile_dir"
        fi
        mkdir -p "$profile_dir"/{config,data,state,cache}
        env_args=(
            "XDG_CONFIG_HOME=$profile_dir/config"
            "XDG_DATA_HOME=$profile_dir/data"
            "XDG_STATE_HOME=$profile_dir/state"
            "XDG_CACHE_HOME=$profile_dir/cache"
        )
        echo "==> Profile: $profile_dir ($profile)"
        ;;
    real)
        echo "==> Profile: your normal config and data"
        ;;
esac

# The single-instance socket lives in $XDG_RUNTIME_DIR/cresoedit: without a
# runtime folder of its own, a release build hands its launch to the installed
# app. Link every other entry (Wayland, PipeWire, D-Bus) so the rest still works.
user_runtime="${XDG_RUNTIME_DIR:-}"
if [ -n "$user_runtime" ] && [ -d "$user_runtime" ]; then
    runtime_dir="$try_dir/runtime"
    rm -rf "$runtime_dir"
    mkdir -p -m 700 "$runtime_dir"
    for entry in "$user_runtime"/* "$user_runtime"/.[!.]*; do
        [ -e "$entry" ] || [ -L "$entry" ] || continue
        [ "$(basename "$entry")" = cresoedit ] && continue
        ln -s "$entry" "$runtime_dir/"
    done
    env_args+=("XDG_RUNTIME_DIR=$runtime_dir")
fi
if [ "$profile" = real ]; then
    echo "    Note: a second instance on the same profile can overwrite sessions and settings"
    echo "    of the running one. Close the installed CresoEdit first if that matters."
fi

echo "==> Starting $binary (log: $log_file)"
env "${env_args[@]}" setsid "$binary" >"$log_file" 2>&1 </dev/null &
echo "==> Started (PID $!). Close the window to quit it."
