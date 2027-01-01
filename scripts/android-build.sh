#!/usr/bin/env bash
# Builds the Android app every game is made from, and for development an app with a game in
# it. Needs the tools scripts/android-env.sh names, Python 3 and no Gradle.
#
#   android-build.sh [options]                 build target/android/template.apk
#   android-build.sh [options] --pack <pack>   and target/android/development.apk: the same
#                                              with this .pwpack file, signed with a key made
#                                              here, and open to a debugger
#
#   --join <file>      put this join.toml in the development app, which makes it a client
#   --id <id>          the development app's id (default: dev.placewright.spike)
#   --install          install the development app on the phone that is connected
#   --start            install it and start it
#   --profile <name>   the cargo profile (default: release). `dist` is what a release ships:
#                      as fast as the compiler makes it, at many times the build time
#   --x86_64           for an emulator, in place of a phone's processor
#   --no-cargo         take the library that was built last
#
# The library in the app is stripped. What a crash is read with is kept apart, in
# target/android/symbols.zip, and fits that build of the library alone.
#
# The app is described in .claude/docs/android.md.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/android-env.sh

pack="" join="" id=dev.placewright.spike install=0 start=0 profile=release cargo=1
target=aarch64-linux-android abi=arm64-v8a
while [[ $# -gt 0 ]]; do
    case "$1" in
    --pack) pack="$2" && shift ;;
    --join) join="$2" && shift ;;
    --id) id="$2" && shift ;;
    --install) install=1 ;;
    --start) install=1 start=1 ;;
    --profile) profile="$2" && shift ;;
    --x86_64) target=x86_64-linux-android abi=x86_64 ;;
    --no-cargo) cargo=0 ;;
    *)
        echo "android-build: unknown option $1" >&2
        exit 2
        ;;
    esac
    shift
done
if [[ -z "$pack" && "$join$install" != 0 ]]; then
    echo "android-build: --join, --install and --start go with --pack" >&2
    exit 2
fi

PYTHON=""
for candidate in python3 python py; do
    if "$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 6))' 2>/dev/null; then
        PYTHON=$candidate
        break
    fi
done
[[ -n "$PYTHON" ]] || { echo "android-build: needs Python 3" >&2 && exit 1; }

if [[ "$cargo" == 1 ]] && ! rustc --print target-libdir --target "$target" | xargs -d '\n' test -d; then
    echo "android-build: Rust cannot build for it yet: rustup target add $target" >&2
    exit 1
fi

source=crates/player/android
out=target/android
libraries="$ANDROID_LIBRARIES"
java="$JAVA_HOME/bin/java"
aapt2="$ANDROID_BUILD_TOOLS/aapt2"
mkdir -p "$out" "$libraries"

# Google's libraries that are in the app, each an AAR of their Maven repository: its group,
# name, version and SHA-256. Another goes here; what its own manifest asks for goes in ours,
# what its code is found by goes in keep.pro, and its licence in scripts/notices.py. Of its
# resources only the ids are taken, and the words of those in `worded`. GameActivity's version
# is the one `android-activity` is made for, whose README names it: they change together. From
# `credentials` on they are Google Login's picker, at the versions each asks for of the next.
aars=(
    "androidx/games games-activity 4.4.0 3a8b0887ac55a0a6ab56021ced7353a250539eac811278b74bccd8a5b678d9c9"
    "androidx/core core 1.16.0 6bf03d39dbe3744acce227d3b697374c3625aae1025fbec8ad9fd7bd58bce431"
    "androidx/credentials credentials 1.6.0 9051922592ee3c92370ce3f942d66661f1e9050ac5b370932c71f0a380acf227"
    "androidx/credentials credentials-play-services-auth 1.6.0 837a0a01988f93182bbe3e01007cbcc2a9ac9185c934153a136b37ac1bd8cc48"
    "com/google/android/libraries/identity/googleid googleid 1.2.1 e164e1a20ba98a08e7f5280bf73c22db7fa69a2380ecc0e783c2e7ded158dfe5"
    "com/google/android/gms play-services-auth 21.1.1 d73155e83e97875e93634ca9fd27d0159e2218f3347c53aeaaf0faa2efaa280f"
    "com/google/android/gms play-services-identity-credentials 16.0.0-alpha08 8d001d314c54d6c7c011415c4df74a55d2fec3c2a7fc9d5fff59a8d882ff941e"
    "com/google/android/gms play-services-base 18.5.0 59a5c0c2da12311d75d965ce1f419498536b1a167fb28ff7dfc2dfd9cefa4157"
    "com/google/android/gms play-services-basement 18.5.0 a3df6efb29beb2ff78fb7cde712ac773bd6cdcdfc9833c901895804f609c995e"
    "com/google/android/gms play-services-tasks 18.2.0 7f2aaa8f502068eaf54356ca92aec04271d6e7c416c52c45c0d23440fcbd1654"
)
# Those whose words the system may have to show, in English: that Google's services are missing
# or old.
worded=(play-services-base play-services-basement)
# What those need that is a plain JAR, each with the repository it is in.
plain=(
    "https://dl.google.com/dl/android/maven2 androidx/collection collection-jvm 1.4.2 984ce9bd780055eafb8a105aca3f514686bf7b1b6272ec7c645a98ce40fc7db4"
    "https://repo1.maven.org/maven2 org/jetbrains/kotlin kotlin-stdlib 2.1.20 1bcc74e8ce84e2c25eaafde10f1248349cce3062b6e36978cbeec610db1e930a"
)
fetch() { # repository, group, name, version, kind, SHA-256; sets `file`
    file="$libraries/$3-$4.$5"
    if [[ ! -f "$file" ]]; then
        curl -fsSL --retry 3 -o "$file.$$.part" "$1/$2/$3/$4/$3-$4.$5"
        mv "$file.$$.part" "$file"
    fi
    if ! echo "$6 *$file" | sha256sum --check --quiet; then
        echo "android-build: $file is not the file expected" >&2
        exit 1
    fi
}
jars=() names=()
for jar in "${plain[@]}"; do
    read -r repository group name version sum <<<"$jar"
    fetch "$repository" "$group" "$name" "$version" jar "$sum"
    jars+=("$file")
done
for aar in "${aars[@]}"; do
    read -r group name version sum <<<"$aar"
    fetch https://dl.google.com/dl/android/maven2 "$group" "$name" "$version" aar "$sum"
    rm -rf "${out:?}/$name" && mkdir -p "$out/$name"
    (cd "$out/$name" && "$JAVA_HOME/bin/jar" xf "$file" classes.jar R.txt AndroidManifest.xml \
        res/values/values.xml)
    jars+=("$out/$name/classes.jar")
    # The package its code looks for the class of its ids in.
    names+=("$(sed -n 's/.*package="\([^"]*\)".*/\1/p' "$out/$name/AndroidManifest.xml" | head -1)")
done

# The player, as the library the app loads.
if [[ "$profile" == dist ]]; then
    # File and line for each address, in the symbols alone.
    export CARGO_PROFILE_DIST_DEBUG=line-tables-only
fi
if [[ "$cargo" == 1 ]]; then
    cargo rustc --locked -p placewright-player --lib --crate-type cdylib \
        --profile "$profile" --target "$target"
fi
folder="$profile"
[[ "$profile" == dev ]] && folder=debug
library=libplacewright_player.so
built="target/$target/$folder/$library"
"$ANDROID_LLVM/llvm-strip" -o "$out/$library" "$built"
# Laid out as ndk-stack and the Play Console want it: a folder for the processor.
rm -rf "$out/symbols" "$out/symbols.zip" && mkdir -p "$out/symbols/$abi"
"$ANDROID_LLVM/llvm-objcopy" --only-keep-debug "$built" "$out/symbols/$abi/$library"
"$JAVA_HOME/bin/jar" cfM "$out/symbols.zip" -C "$out/symbols" .

# The app without its game: the icon and the manifest, and the Java. AndroidX tags what it
# has seen of a window with numbers of its own, which aapt2 writes as a class. Of its resources
# the app takes no more: the rest is pictures and words for notifications.
link() { # out, more options
    local to="$1"
    shift
    "$aapt2" link -o "$to" -I "$ANDROID_PLATFORM" --manifest "$source/AndroidManifest.xml" \
        --min-sdk-version "$ANDROID_MIN" --target-sdk-version "$ANDROID_TARGET" \
        "$@" "$out/resources.zip"
}
rm -rf "$out/res" && cp -r "$source/res" "$out/res" && mkdir -p "$out/res/values"
{
    echo "<resources>"
    for aar in "${aars[@]}"; do
        read -r _ name _ <<<"$aar"
        sed -n 's/^int id \([^ ]*\) .*/<item type="id" name="\1" \/>/p' "$out/$name/R.txt"
    done | LC_ALL=C sort -u
    echo "</resources>"
} >"$out/res/values/ids.xml"
for name in "${worded[@]}"; do
    {
        echo '<resources xmlns:xliff="urn:oasis:names:tc:xliff:document:1.2">'
        grep '^<string ' "$out/$name/res/values/values.xml"
        echo "</resources>"
    } >"$out/res/values/$name.xml"
done
"$aapt2" compile --dir "$out/res" -o "$out/resources.zip"
rm -rf "$out/java" "$out/classes" && mkdir -p "$out/java" "$out/classes"
link "$out/template-base.apk" --java "$out/java" --extra-packages "$(IFS=: && echo "${names[*]}")"
between="$("$PYTHON" -c 'import os; print(os.pathsep, end="")')"
"$JAVA_HOME/bin/javac" -nowarn -Xlint:-options --release 17 -d "$out/classes" \
    -cp "$ANDROID_PLATFORM$(printf "$between%s" "${jars[@]}")" \
    $(find "$source/java" "$out/java" -name '*.java')
"$JAVA_HOME/bin/jar" cf "$out/own.jar" -C "$out/classes" .
"$java" -cp "$ANDROID_BUILD_TOOLS/lib/d8.jar" com.android.tools.r8.R8 --release \
    --min-api "$ANDROID_MIN" --lib "$ANDROID_PLATFORM" --pg-conf "$source/keep.pro" \
    --output "$out" "$out/own.jar" "${jars[@]}"

# Puts the rest in an app made by aapt2, laid out as the system maps it: what is read where it
# lies is stored as it is, the library from the start of a page of memory.
assemble() { # base, out, then a name in the app and its file for each
    local base="$1" to="$2"
    shift 2
    "$PYTHON" - "$base" "$to.unaligned" "$@" <<'PYTHON'
import shutil, sys, zipfile
base, out, *pairs = sys.argv[1:]
shutil.copyfile(base, out)
with zipfile.ZipFile(out, "a") as app:
    for name, path in zip(pairs[::2], pairs[1::2]):
        # One time for every file, so that the same parts always make the same app.
        entry = zipfile.ZipInfo(name, (1981, 1, 1, 1, 1, 2))
        entry.compress_type = zipfile.ZIP_DEFLATED if name.endswith(".dex") else zipfile.ZIP_STORED
        with open(path, "rb") as file, app.open(entry, "w", force_zip64=False) as into:
            shutil.copyfileobj(file, into, 1 << 20)
PYTHON
    "$ANDROID_BUILD_TOOLS/zipalign" -f -P 16 4 "$to.unaligned" "$to"
    rm "$to.unaligned"
}
parts=(classes.dex "$out/classes.dex" "lib/$abi/$library" "$out/$library")
assemble "$out/template-base.apk" "$out/template.apk" "${parts[@]}"
echo "android-build: $out/template.apk, $(($(wc -c <"$out/template.apk") >> 20)) MB"
[[ -n "$pack" ]] || exit 0

link "$out/development-base.apk" --debug-mode --rename-manifest-package "$id"
parts+=(assets/game.pwpack "$pack")
[[ -z "$join" ]] || parts+=(assets/join.toml "$join")
assemble "$out/development-base.apk" "$out/development.apk" "${parts[@]}"
key="$ANDROID_TOOLS/development.keystore"
if [[ ! -f "$key" ]]; then
    "$JAVA_HOME/bin/keytool" -genkeypair -keystore "$key" -storepass android -alias development \
        -keyalg EC -groupname secp256r1 -validity 10000 -dname "CN=PlaceWright development"
fi
"$java" -jar "$ANDROID_BUILD_TOOLS/lib/apksigner.jar" sign --ks "$key" --ks-pass pass:android \
    --min-sdk-version "$ANDROID_MIN" "$out/development.apk"
echo "android-build: $out/development.apk, $(($(wc -c <"$out/development.apk") >> 20)) MB"

if [[ "$install" == 1 ]]; then
    "$ANDROID_ADB" install -r "$out/development.apk"
fi
if [[ "$start" == 1 ]]; then
    "$ANDROID_ADB" shell am start -n "$id/dev.placewright.player.PlayerActivity"
fi
