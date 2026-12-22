#!/usr/bin/env bash
# Sourced before native extensions are built. On Windows they link the C runtime statically, like
# the app (package-windows.sh), so they start without the Visual C++ Redistributable.
if [[ "$OSTYPE" == msys* || "$OSTYPE" == cygwin* ]]; then
    export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="${CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS:+$CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS }-C target-feature=+crt-static"
fi
