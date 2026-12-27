#!/bin/sh
# Builds the shared Kotlin code as the framework `Shared` for the configuration and device that Xcode
# builds. Xcode runs it before it compiles the app and passes on what Gradle needs to know.
set -eu

if [ "${OVERRIDE_KOTLIN_BUILD_IDE_SUPPORTED:-NO}" = YES ]; then
    echo "The shared code was built outside of Xcode."
    exit 0
fi

# Xcode does not read the shell's profile, so JAVA_HOME is often missing.
if [ -z "${JAVA_HOME:-}" ]; then
    for candidate in \
        "$(/usr/libexec/java_home -v 17+ 2>/dev/null || true)" \
        /opt/homebrew/opt/openjdk@21 \
        /opt/homebrew/opt/openjdk \
        "/Applications/Android Studio.app/Contents/jbr/Contents/Home"; do
        if [ -n "${candidate}" ] && [ -x "${candidate}/bin/java" ]; then
            JAVA_HOME="${candidate}"
            export JAVA_HOME
            break
        fi
    done
fi
if [ -z "${JAVA_HOME:-}" ]; then
    echo "error: no JDK found. Install one (brew install openjdk@21) or set JAVA_HOME; see mobile/README.md." >&2
    exit 1
fi

cd "$(dirname "$0")/.."
exec ./gradlew :shared:embedAndSignAppleFrameworkForXcode
