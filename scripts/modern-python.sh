# shellcheck shell=bash
# Sourced by scripts that run Python code needing 3.11 or newer (`tomllib`).
#
# Apps started from the Dock, SSH sessions, and some agents find macOS' Python 3.9 in /usr/bin
# before a newer one. When the `python3` on PATH is too old, this looks for a newer one and puts
# only that `python3` first on PATH, so the order of all other tools stays as it is. Git Bash on
# Windows has none of these folders; windows-python.sh picks the Python there.

creso_python_is_modern() {
    "$1" -I -c 'import sys; sys.exit(sys.version_info < (3, 11))' >/dev/null 2>&1
}

creso_use_modern_python() {
    local dirs dir name candidate shim_dir
    if [[ "${OSTYPE}" == msys* || "${OSTYPE}" == cygwin* ]]; then
        return 0
    fi
    if command -v python3 >/dev/null 2>&1 && creso_python_is_modern python3; then
        return 0
    fi
    local IFS=:
    dirs="${PATH}:/opt/homebrew/bin:/usr/local/bin:/home/linuxbrew/.linuxbrew/bin"
    dirs="${dirs}:${HOME:-}/.local/bin:/Library/Frameworks/Python.framework/Versions/Current/bin"
    for dir in ${dirs}; do
        for name in python3 python3.15 python3.14 python3.13 python3.12 python3.11; do
            candidate="${dir}/${name}"
            if [ "${dir#/}" = "${dir}" ] || [ ! -x "${candidate}" ] \
                || ! creso_python_is_modern "${candidate}"; then
                continue
            fi
            shim_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/target/modern-python"
            mkdir -p "${shim_dir}"
            # Written aside and renamed: parallel runs never see half a file.
            printf '#!/bin/sh\nexec "%s" "$@"\n' "${candidate}" >"${shim_dir}/python3.$$"
            chmod +x "${shim_dir}/python3.$$"
            mv -f "${shim_dir}/python3.$$" "${shim_dir}/python3"
            export PATH="${shim_dir}:${PATH}"
            return 0
        done
    done
    echo "ERROR: Python 3.11 or newer is required, but only $(python3 --version 2>&1 || true) was found." >&2
    echo "       Install one (macOS: brew install python3) and try again." >&2
    return 1
}

creso_use_modern_python
