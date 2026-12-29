#!/bin/sh
# Has release.sh look at good and bad APKs. test-release.sh leaves that out, because it
# has no real apps. These are real to Android's tools, but hold next to nothing, and are
# signed with throwaway keys.
#
# It needs ANDROID_HOME and a JDK, as release.sh and Gradle do.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d "${TMPDIR:-/tmp}/clippond-test-phone.XXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT TERM

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
tools=$(ls -d "${ANDROID_HOME:?It says where the tools for Android are.}"/build-tools/* | sort -V | tail -1)
android=$(ls "$ANDROID_HOME"/platforms/*/android.jar | sort -V | tail -1)
key=c29tZWJvZHkncyBwdWJsaWMga2V5LCBtYWRlIHVwLg==
mkdir -p "$work/dist" "$work/before" "$work/lib/arm64-v8a" "$work/scripts" "$work/crates/clippond-update/src"
export CLIPPOND_DIST="$work/dist"

for owner in ours theirs; do
    keytool -genkeypair -keystore "$work/$owner.jks" -storepass made-up -keypass made-up \
        -alias made-up -keyalg EC -validity 2 -dname "CN=Clippond release test" 2>/dev/null
done
# make_apk <file> <versionCode> <versionName> <who signs> <what the program holds>
make_apk() {
    cat >"$work/AndroidManifest.xml" <<END
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="app.clippond"
    android:versionCode="$2" android:versionName="$3">
    <uses-sdk android:minSdkVersion="33" android:targetSdkVersion="36" />
    <application />
</manifest>
END
    "$tools/aapt2" link --manifest "$work/AndroidManifest.xml" -I "$android" -o "$work/unsigned.apk"
    echo "$5" >"$work/lib/arm64-v8a/libclippond_android.so"
    (cd "$work" && zip -q unsigned.apk lib/arm64-v8a/libclippond_android.so)
    "$tools/apksigner" sign --ks "$work/$4.jks" --ks-pass pass:made-up --out "$1" "$work/unsigned.apk" 2>/dev/null
}
# The script without its last part, which reads the command, and then only this check.
{
    sed '/^case "${1:-} \$#" in/,$d' scripts/release.sh
    echo "before='$work/before'; check_phone_app"
} >"$work/scripts/release.sh"
cp Cargo.toml "$work/"
echo "const KEYS: &[&str] = &[\"$key\"];" >"$work/crates/clippond-update/src/source.rs"
phone="$work/dist/clippond-$version-android-arm64.apk"

passes() {
    sh "$work/scripts/release.sh" >"$work/said" 2>&1 || { cat "$work/said"; echo "FAIL  $1"; exit 1; }
    echo "ok    $1"
}
refuses() {
    if sh "$work/scripts/release.sh" >"$work/said" 2>&1; then echo "FAIL  $1"; exit 1; fi
    grep -q "$2" "$work/said" || { cat "$work/said"; echo "FAIL  $1, but not for that"; exit 1; }
    echo "ok    $1"
}

make_apk "$work/before/clippond.apk" 6 0.0.1 ours "$key"
make_apk "$phone" 7 "$version" ours "$key"
passes "takes the next version"
make_apk "$phone" 7 "$version" theirs "$key"
refuses "refuses another signature" "isn't signed like the one that people have"
make_apk "$phone" 6 "$version" ours "$key"
refuses "refuses the same versionCode again" "needs a higher versionCode"
make_apk "$phone" 7 0.0.2 ours "$key"
refuses "refuses another version" "is of another version"
make_apk "$phone" 7 "$version" ours "no key"
refuses "refuses a program without our key" "doesn't know our keys"
