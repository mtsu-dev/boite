#!/usr/bin/env bash
# The window as an application for Android, with the tools of its SDK alone (docs/internals/rust.md#the-window-on-android):
# `build.sh <out.apk> [aarch64|x86_64]`. LIBRARY names one that is built already.
# KEYSTORE and KEYSTORE_PASSWORD name the key that signs it, KEYSTORE_ALIAS which one when there are several. Without
# them it has the debug key of this computer, and a phone that has the application from another one refuses it as an
# update. BOITE_VERSION is the release it is of, else that of Cargo.toml.
set -euo pipefail
out=$(realpath -m "$1") arch=${2:-aarch64}
root=$(realpath "$(dirname "$0")/../../..")
here=$root/crates/app/android
: "${ANDROID_HOME:?the folder of the Android SDK}"
newest() { printf '%s\n' "$@" | sort -V | tail -1; }
tools=$(newest "$ANDROID_HOME"/build-tools/*/) platform=$(newest "$ANDROID_HOME"/platforms/android-[0-9]*/)android.jar
for tool in bun javac keytool zip; do
  command -v "$tool" > /dev/null || { echo "build.sh: $tool is not there" >&2; exit 2; }
done
case $arch in
  aarch64) abi=arm64-v8a ;;
  x86_64) abi=x86_64 ;;
  *) echo "build.sh: aarch64 or x86_64, not $arch" >&2; exit 2 ;;
esac

library=${LIBRARY:-}
if [ -z "$library" ]; then
  target=$arch-linux-android
  ndk=${ANDROID_NDK_LATEST_HOME:-$(newest "$ANDROID_HOME"/ndk/*)}
  bin=$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)
  linker=CARGO_TARGET_$(tr a-z- A-Z_ <<< "$target")_LINKER
  export "$linker=$bin/${target}33-clang" "CC_${target//-/_}=$bin/${target}33-clang" "CXX_${target//-/_}=$bin/${target}33-clang++" "AR_${target//-/_}=$bin/llvm-ar"
  export CARGO_TARGET_DIR=$(realpath -m "${CARGO_TARGET_DIR:-$root/target}")
  # The code of the window is most of it, and is as fast when it is small.
  (cd "$root" && cargo rustc --locked --release --package boite-app --lib --crate-type cdylib --target "$target" \
    --config 'profile.release.package.boite-app.opt-level="s"')
  library=$CARGO_TARGET_DIR/$target/release/libapp.so
fi

work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
mkdir -p "$work/lib/$abi" "$work/classes" "$work/assets" "$(dirname "$out")"
bun "$root/crates/app/package/licenses.ts" "$work/assets/licenses.txt" "$arch-linux-android"
cp "$root/packages/ui/public/theme-licenses.txt" "$work/assets/"
# The icon is that of the application of today. The rest of what that one has there is of its own library.
icons=$root/apps/mobile/src-tauri/gen/android/app/src/main/res
"$tools/aapt2" compile "$icons"/{drawable,mipmap-*}/ic_launcher* -o "$work/icons.zip"
"$tools/aapt2" compile --dir "$here/res" -o "$work/res.zip"
# Minutes since 2020, as .github/workflows/mobile.yml counts them.
version=${BOITE_VERSION:-$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)}
"$tools/aapt2" link -o "$work/app.apk" -A "$work/assets" -I "$platform" --manifest "$here/AndroidManifest.xml" \
  --version-code $((($(date +%s) - 1577836800) / 60)) \
  --version-name "$version" "$work/icons.zip" "$work/res.zip"
javac -nowarn -Xlint:-options --release 17 -classpath "$platform" -d "$work/classes" "$here"/java/dev/mtsu/boite/window/*.java
"$tools/d8" --release --min-api 33 --lib "$platform" --output "$work" "$work"/classes/dev/mtsu/boite/window/*.class
cp "$library" "$work/lib/$abi/libapp.so"
# The system reads the library where it is in the file: not compressed, and at a page of its own.
(cd "$work" && zip -q app.apk classes.dex && zip -q -0 app.apk "lib/$abi/libapp.so")
"$tools/zipalign" -f -P 16 4 "$work/app.apk" "$work/aligned.apk"

if [ -z "${KEYSTORE:-}" ]; then
  KEYSTORE=$HOME/.android/debug.keystore KEYSTORE_PASSWORD=android
  mkdir -p "$(dirname "$KEYSTORE")"
  [ -e "$KEYSTORE" ] || keytool -genkeypair -keystore "$KEYSTORE" -storepass android -alias androiddebugkey \
    -keyalg RSA -keysize 2048 -validity 10000 -dname 'CN=Android Debug,O=Android,C=US'
fi
export KEYSTORE_PASSWORD
"$tools/apksigner" sign --v4-signing-enabled false --ks "$KEYSTORE" --ks-pass env:KEYSTORE_PASSWORD \
  ${KEYSTORE_ALIAS:+--ks-key-alias "$KEYSTORE_ALIAS"} --out "$out" "$work/aligned.apk"
"$tools/apksigner" verify "$out"
ls -l "$out"
