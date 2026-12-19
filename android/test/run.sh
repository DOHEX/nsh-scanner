#!/bin/sh
set -eu

api=35
min_api=26
package=nsh.scanner.test

fail() {
    echo "error: $*" >&2
    exit 1
}

here=$(cd "$(dirname "$0")" && pwd)
android=$(cd "$here/.." && pwd)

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
tools=$(ls -d "$sdk"/build-tools/*/ 2>/dev/null | sort -V | tail -n 1 || true)
[ -n "$tools" ] || fail "no build tools in '$sdk': sdkmanager \"build-tools;<version>\""
for tool in aapt2 d8 zipalign apksigner; do
    [ -x "$tools$tool" ] || fail "no $tool in '$tools'"
done
adb="$sdk/platform-tools/adb"
[ -x "$adb" ] || adb=$(command -v adb) || fail "no adb: sdkmanager platform-tools"

ndk=${ANDROID_NDK_HOME:-${ANDROID_NDK_LATEST_HOME:-}}
if [ -z "$ndk" ]; then
    ndk=$(ls -d "$sdk"/ndk/*/ 2>/dev/null | sort -V | tail -n 1 || true)
fi
[ -n "$ndk" ] && [ -d "$ndk" ] || fail "no NDK: set ANDROID_NDK_HOME, or sdkmanager \"ndk;<version>\""

bin=${JAVA_HOME:+$JAVA_HOME/bin/}
"${bin}javac" -version >/dev/null 2>&1 || fail "no javac: install a JDK, or set JAVA_HOME"

"$adb" get-state >/dev/null 2>&1 || fail "no device: start an emulator, or plug a phone in"
abi=$("$adb" shell getprop ro.product.cpu.abi | tr -d '\r')
case $abi in
x86_64) triple=x86_64-linux-android ;;
arm64-v8a) triple=aarch64-linux-android ;;
x86) triple=i686-linux-android ;;
armeabi-v7a) triple=armv7a-linux-androideabi ;;
*) fail "the device's ABI, '$abi', is not one the NDK builds for" ;;
esac
clang=$(ls "$ndk"/toolchains/llvm/prebuilt/*/bin/"$triple$min_api"-clang 2>/dev/null | head -n 1 || true)
[ -n "$clang" ] || fail "no clang for $triple$min_api in '$ndk'"

out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
mkdir -p "$out/classes" "$out/dex" "$out/apk/lib/$abi"

find "$android/java" "$here/java" -name '*.java' | sort | sed 's/.*/"&"/' >"$out/sources"
"${bin}javac" --release 11 -encoding UTF-8 -Xlint:all -Werror \
    -cp "$android_jar" -d "$out/classes" @"$out/sources"
(cd "$out/classes" && "${bin}jar" --create --file "$out/classes.jar" .)
"$tools/d8" --debug --min-api "$min_api" --lib "$android_jar" --output "$out/dex" "$out/classes.jar"

"$clang" -shared -fPIC -O2 -Wall -Wextra -Werror \
    -o "$out/apk/lib/$abi/libscannertest.so" "$here/jni/natives.c"

"$tools/aapt2" link -I "$android_jar" --manifest "$here/AndroidManifest.xml" -o "$out/unsigned.apk"
cp "$out/dex/classes.dex" "$out/apk/"
(cd "$out/apk" && zip -q -r "$out/unsigned.apk" classes.dex lib)
"$tools/zipalign" -p -f 4 "$out/unsigned.apk" "$out/aligned.apk"
"${bin}keytool" -genkeypair -keystore "$out/test.keystore" -storepass android -keypass android \
    -alias test -keyalg RSA -keysize 2048 -validity 1 -dname "CN=nsh-scanner tests" >/dev/null 2>&1
"$tools/apksigner" sign --ks "$out/test.keystore" --ks-pass pass:android --key-pass pass:android \
    --out "$out/tests.apk" "$out/aligned.apk"

"$adb" uninstall "$package" >/dev/null 2>&1 || true
"$adb" install -r -t -g "$out/tests.apk" >/dev/null
"$adb" logcat -c || true
"$adb" shell am instrument -w -r "$package/.Runner" | tr -d '\r' >"$out/result"
cat "$out/result"
if grep -q '^OK (' "$out/result" && grep -q '^INSTRUMENTATION_CODE: -1$' "$out/result"; then
    exit 0
fi
echo "--- logcat" >&2
"$adb" logcat -d -v brief nsh-scanner:V nsh-scanner-test:V AndroidRuntime:E CameraDevice-JV:V CameraService:V ActivityTaskManager:I '*:S' >&2 || true
fail "the camera's tests failed"
