#!/bin/sh
# Builds android/nsh-scanner.aar, the Android library that the packaged app
# carries ([package.metadata.nsh.android] libraries): the camera's Java
# classes from android/java, as its classes.jar, and android/AndroidManifest.xml,
# whose camera features NSH joins to the app's manifest (ADR 0013). Run it
# after changing either and commit the AAR with them: nsh packages jars, dex
# and AARs, never Java sources.
#
# The classes are the same bytes for the same sources only with the same compiler
# and platform, so both are fixed:
# - a JDK of the major version in android/.java-version (JAVA_HOME, else
#   javac on PATH), which CI installs too;
# - the Android SDK's platform of API 35 (ANDROID_HOME or ANDROID_SDK_ROOT,
#   else ~/Android/Sdk or ~/Library/Android/sdk), and its build tools' d8,
#   which checks that the classes dex for the oldest Android NSH runs on
#   (API 26).
# It also checks that the native methods the Java classes declare are the
# ones src/android.rs registers, by name and signature.
#
#   android/build.sh          builds the AAR
#   android/build.sh --check  builds it elsewhere and fails when the committed
#                             AAR's manifest or classes differ (CI)
set -eu

api=35
min_api=26

case "${1:-}" in
"") check=false ;;
--check) check=true ;;
*)
    echo "usage: android/build.sh [--check]" >&2
    exit 2
    ;;
esac

fail() {
    echo "error: $*" >&2
    exit 1
}

here=$(cd "$(dirname "$0")" && pwd)
aar="$here/nsh-scanner.aar"
manifest="$here/AndroidManifest.xml"
rust="$here/../src/android.rs"

sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}
if [ -z "$sdk" ]; then
    for candidate in "$HOME/Android/Sdk" "$HOME/Library/Android/sdk"; do
        if [ -d "$candidate" ]; then
            sdk=$candidate
            break
        fi
    done
fi
[ -n "$sdk" ] || fail "no Android SDK: set ANDROID_HOME"
android_jar="$sdk/platforms/android-$api/android.jar"
[ -f "$android_jar" ] || fail "no API $api platform in '$sdk': sdkmanager \"platforms;android-$api\""
d8=$(ls -d "$sdk"/build-tools/*/d8 2>/dev/null | sort -V | tail -n 1 || true)
[ -n "$d8" ] || fail "no build tools (d8) in '$sdk': sdkmanager \"build-tools;<version>\""

bin=${JAVA_HOME:+$JAVA_HOME/bin/}
wanted=$(tr -d '[:space:]' <"$here/.java-version")
version=$("${bin}javac" -version 2>&1) || fail "no javac: install JDK $wanted, or set JAVA_HOME"
# `javac 27.0.1.1`, `javac 28-ea`: the major version.
major=${version#javac }
major=${major%%[.-]*}
[ "$major" = "$wanted" ] || fail "$version: the AAR is built with JDK $wanted (android/.java-version)"

out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
mkdir "$out/classes" "$out/dex" "$out/aar"

# Java 11 bytecode, as nsh compiles its own; the package's d8 desugars it.
# An argument file, quoted, keeps paths with spaces whole.
find "$here/java" -name '*.java' | sort | sed 's/.*/"&"/' >"$out/sources"
"${bin}javac" --release 11 -encoding UTF-8 -Xlint:all -Werror \
    -cp "$android_jar" -d "$out/classes" @"$out/sources"

# A fixed date and order: the same classes make the same jar.
(cd "$out/classes" && find . -name '*.class' | sort >"$out/list")
(cd "$out/classes" && "${bin}jar" --create --date=2026-01-01T00:00:00Z --no-manifest \
    --file "$out/built.jar" @"$out/list")

"$d8" --release --min-api "$min_api" --lib "$android_jar" --output "$out/dex" "$out/built.jar"

# The natives Java declares and those Rust registers, as `name signature`:
# one that only Java declares is never registered, so calling it throws, and
# one that only Rust registers fails the registration.
class=$(sed -n 's/^const CLASS: &str = "\(.*\)";$/\1/p' "$rust")
[ -n "$class" ] || fail "no \`const CLASS\` in src/android.rs"
"${bin}javap" -s -p -cp "$out/classes" "$class" | awk '
    / native / { name = $0; sub(/\(.*/, "", name); sub(/.* /, "", name); next }
    name != "" && $1 == "descriptor:" { print name, $2; name = "" }
' | sort >"$out/java-natives"
awk '
    match($0, /name: "[^"]*"\.into\(\)/) { name = substr($0, RSTART + 7, RLENGTH - 15); next }
    name != "" && match($0, /sig: "[^"]*"/) { print name, substr($0, RSTART + 6, RLENGTH - 7); name = "" }
' "$rust" | sort >"$out/rust-natives"
if ! diff "$out/java-natives" "$out/rust-natives" >"$out/natives.diff"; then
    sed -e 's/^< /  Java only: /' -e 's/^> /  Rust only: /' -e '/^[0-9]/d' -e '/^---/d' "$out/natives.diff" >&2
    fail "$class's native methods differ from those src/android.rs registers"
fi

# The AAR: its manifest and its classes, at the same fixed date.
cp "$manifest" "$out/aar/AndroidManifest.xml"
cp "$out/built.jar" "$out/aar/classes.jar"
(cd "$out/aar" && "${bin}jar" --create --date=2026-01-01T00:00:00Z --no-manifest \
    --file "$out/built.aar" AndroidManifest.xml classes.jar)

if $check; then
    mkdir "$out/committed" "$out/committed-classes" "$out/fresh"
    (cd "$out/committed" && "${bin}jar" --extract --file "$aar")
    [ -f "$out/committed/classes.jar" ] || fail "android/nsh-scanner.aar has no classes.jar; run android/build.sh"
    cmp -s "$out/committed/AndroidManifest.xml" "$manifest" ||
        fail "android/nsh-scanner.aar's manifest is not android/AndroidManifest.xml; run android/build.sh"
    (cd "$out/committed-classes" && "${bin}jar" --extract --file "$out/committed/classes.jar")
    (cd "$out/fresh" && "${bin}jar" --extract --file "$out/built.jar")
    diff -r "$out/committed-classes" "$out/fresh" >/dev/null ||
        fail "android/nsh-scanner.aar is not built from android/java; run android/build.sh"
    echo "android/nsh-scanner.aar matches android/java and android/AndroidManifest.xml"
else
    cp "$out/built.aar" "$aar"
    echo "built android/nsh-scanner.aar"
fi
