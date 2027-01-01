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
#   --stand-in <key>   put our own stand-in for Google's billing library in the development app,
#                      which takes no money and signs with this key: .claude/docs/android.md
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

pack="" join="" id=dev.placewright.spike install=0 start=0 profile=release cargo=1 stand_in=""
target=aarch64-linux-android abi=arm64-v8a
while [[ $# -gt 0 ]]; do
    case "$1" in
    --pack) pack="$2" && shift ;;
    --join) join="$2" && shift ;;
    --id) id="$2" && shift ;;
    --stand-in) stand_in="$2" && shift ;;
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
if [[ -z "$pack" && "$join$stand_in$install" != 0 ]]; then
    echo "android-build: --join, --stand-in, --install and --start go with --pack" >&2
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
# what its code is found by is in the rules it brings or goes in keep.pro, and its licence in
# scripts/notices.py. Of its resources only the ids are taken. GameActivity's version is the one
# `android-activity` is made for, whose README names it: they change together. After those two
# is what Google Play's billing library needs, at the versions its POM and AndroidX's ask for, and
# from `credentials` on Google Login's picker, at the versions each asks for of the next. Of
# those in `worded` the words are taken too.
# A class that is reached and is in none of them fails the build.
aars=(
    "androidx/games games-activity 4.4.0 3a8b0887ac55a0a6ab56021ced7353a250539eac811278b74bccd8a5b678d9c9"
    "androidx/core core 1.16.0 6bf03d39dbe3744acce227d3b697374c3625aae1025fbec8ad9fd7bd58bce431"
    "com/android/billingclient billing 9.2.1 6b337b7c7231ac09fa0eb60d7dba45d4f33f1912875192d2a5ec282c136ddbbb"
    "androidx/activity activity 1.2.3 1dce0705c334a6b2ef03382418dc7586f4e57ee23817267b403ea8cfc36c824e"
    "androidx/arch/core core-runtime 2.2.0 a1be5e0caa2b07623862af6ae21b3ab0718123245184d0e30dea81b53f990a47"
    "com/google/firebase firebase-encoders-json 18.0.0 80aece7e1ef58957ca2fc1957bc9208ec92a3a9528201331d3c63e3182570f97"
    "androidx/lifecycle lifecycle-livedata-core 2.3.1 e55d38c372460f0a03997ddc950c67227511340fd74f8634d99d29653cd81ab1"
    "androidx/lifecycle lifecycle-runtime 2.6.2 4867fd5279742fba8388821930cb2affe06d81a52814e7e41e70392ea0ef887c"
    "androidx/lifecycle lifecycle-viewmodel 2.3.1 b6db4c274a12ff85a4747e1e6669c7e98aefa2571ace9d1f1a6fa6be417ce838"
    "androidx/lifecycle lifecycle-viewmodel-savedstate 2.3.1 97137a8af6a31776a14e4866ab808c7c0a791b484bdbc788bbd83e66407564c0"
    "androidx/savedstate savedstate 1.1.0 d60bbe44c2c08083a17c5dc678a6d6b4d0a2d664858016ab5c049cbea90a63b7"
    "androidx/tracing tracing 1.2.0 6faa90390d1fdbf0adb9a99bf99de67b94c6c6f35aea9510593a9d17973736a2"
    "com/google/android/datatransport transport-api 3.0.0 4e6983c0703b357df6f1c6ceacb1b5dfc2c5006a789c799fec2298b2b5337466"
    "com/google/android/datatransport transport-backend-cct 3.1.8 e17edd1ef7fd475c90baa4e39422332f27087d34bcb46cb48ce86af9a54a612e"
    "com/google/android/datatransport transport-runtime 3.1.8 cb9353ef1791ae17097d878ca711e25a9c32cec9042adc49b00cadfee1a7290b"
    "androidx/versionedparcelable versionedparcelable 1.1.1 57e8d93260d18d5b9007c9eed3c64ad159de90c8609ebfc74a347cbd514535a4"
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
# Those that are plain JARs, of the same repository or of Maven Central.
google=https://dl.google.com/dl/android/maven2
central=https://repo1.maven.org/maven2
plain=(
    "$google androidx/annotation annotation-jvm 1.8.1 9aab326d9492800991854360ac248f493ce7f7c3183519309b78ace9e240f6f6"
    "$google androidx/collection collection-jvm 1.4.2 984ce9bd780055eafb8a105aca3f514686bf7b1b6272ec7c645a98ce40fc7db4"
    "$google androidx/arch/core core-common 2.2.0 65308a06b1c00ee186cb9e19321383f043b993813f1522c47f4a3e3303bdba41"
    "$google com/google/firebase firebase-encoders 17.0.0 282a5a703f9b7eb56508dde97ea918e95d73318b157050f457f7a86dca750150"
    "$google com/google/firebase firebase-encoders-proto 16.0.0 293db96a0d1d43f033167881b638d8fde844e4e5495f5101cf52295765295e0e"
    "$central javax/inject javax.inject 1 91c77044a50c481636c32d916fd89c9118a72195390452c81065080f957de7ff"
    "$central org/jetbrains/kotlin kotlin-stdlib 2.1.20 1bcc74e8ce84e2c25eaafde10f1248349cce3062b6e36978cbeec610db1e930a"
    "$google androidx/lifecycle lifecycle-common 2.6.2 f34831b6c71cd844e1d35d1be49d5e79447c5ab856346531b1e8676fda7374b1"
    "$central com/google/guava listenablefuture 1.0 e4ad7607e5c0477c6f890ef26a49cb8d1bb4dffb650bab4502afee64644e3069"
)
# Downloads one that is not there yet, and sees that it is the file expected.
fetch() { # address, file, SHA-256
    if [[ ! -f "$2" ]]; then
        curl -fsSL --retry 3 -o "$2.$$.part" "$1"
        mv "$2.$$.part" "$2"
    fi
    if ! echo "$3 *$2" | sha256sum --check --quiet; then
        echo "android-build: $2 is not the file expected" >&2
        exit 1
    fi
}
jars=() names=() rules=()
for aar in "${aars[@]}"; do
    read -r group name version sum <<<"$aar"
    file="$libraries/$name-$version.aar"
    fetch "$google/$group/$name/$version/$name-$version.aar" "$file" "$sum"
    rm -rf "${out:?}/$name" && mkdir -p "$out/$name"
    (cd "$out/$name" && "$JAVA_HOME/bin/jar" xf "$file" \
        classes.jar R.txt AndroidManifest.xml proguard.txt res/values/values.xml)
    [[ -n "$stand_in" && "$name" == billing ]] || jars+=("$out/$name/classes.jar")
    [[ ! -f "$out/$name/proguard.txt" ]] || rules+=(--pg-conf "$out/$name/proguard.txt")
    # The package its code looks for the class of its ids in.
    names+=("$(sed -n 's/.*package="\([^"]*\)".*/\1/p' "$out/$name/AndroidManifest.xml" | head -1)")
done
for jar in "${plain[@]}"; do
    read -r from group name version sum <<<"$jar"
    file="$libraries/$name-$version.jar"
    fetch "$from/$group/$name/$version/$name-$version.jar" "$file" "$sum"
    jars+=("$file")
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
    $(find "$source/java" "$out/java" ${stand_in:+"$source/stand-in/com"} -name '*.java')
"$JAVA_HOME/bin/jar" cf "$out/own.jar" -C "$out/classes" .
"$java" -cp "$ANDROID_BUILD_TOOLS/lib/d8.jar" com.android.tools.r8.R8 --release \
    --min-api "$ANDROID_MIN" --lib "$ANDROID_PLATFORM" --pg-conf "$source/keep.pro" \
    "${rules[@]}" \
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
# One with the stand-in is never what a game is made from.
if [[ -n "$stand_in" ]]; then
    rm -f "$out/template.apk"
else
    assemble "$out/template-base.apk" "$out/template.apk" "${parts[@]}"
    echo "android-build: $out/template.apk, $(($(wc -c <"$out/template.apk") >> 20)) MB"
fi
[[ -n "$pack" ]] || exit 0

link "$out/development-base.apk" --debug-mode --rename-manifest-package "$id"
parts+=(assets/game.pwpack "$pack")
[[ -z "$join" ]] || parts+=(assets/join.toml "$join")
[[ -z "$stand_in" ]] || parts+=(assets/stand-in.key "$stand_in")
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
