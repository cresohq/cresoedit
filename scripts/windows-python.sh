#!/usr/bin/env bash
# Git Bash can see the Windows Store alias for python3 even when only python
# works. Isolated Python (-I) ignores PYTHONUTF8, so pass UTF-8 mode explicitly.
if [[ "$OSTYPE" == msys* || "$OSTYPE" == cygwin* ]]; then
    if python -X utf8 -c 'import sys; sys.exit(sys.version_info.major != 3)' 2>/dev/null; then
        python3() { command python -X utf8 "$@"; }
    else
        python3() { command python3 -X utf8 "$@"; }
    fi
    export -f python3
fi
