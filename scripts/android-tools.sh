#!/usr/bin/env bash
# Downloads what the Android app is built with, each part at one version and checked against
# its SHA-256. On Windows in Git Bash, and on Linux, both x86-64.
#
#   android-tools.sh                     say what is missing, and download nothing
#   android-tools.sh --accept-licence    download what is missing of it into tools/android of
#                                        the main checkout: the SDK, the NDK and a JDK, 2 GB;
#                                        bundletool, for android-check.py, in tools/bundletool
#   --bundletool         download bundletool alone, which is under the Apache License 2.0
#   --sdk <folder>       put what is missing of the SDK and the NDK there, with no JDK, phone
#                        tools or bundletool, as GitHub's runners have an SDK of their own
#   --archives <folder>  keep the downloads there, and take them from there if they are there
#
# Google's SDK and NDK are under the Android Software Development Kit License Agreement,
# https://developer.android.com/studio/terms. Who gives --accept-licence accepts it.
# scripts/android-env.sh finds what this puts there, and has the same versions.
set -euo pipefail
cd "$(dirname "$0")/.."

accept=0 only="" sdk="" archives=""
while [[ $# -gt 0 ]]; do
    case "$1" in
    --accept-licence) accept=1 ;;
    --bundletool) accept=1 only=1 ;;
    --sdk) shift && sdk="${1:?--sdk needs a folder}" ;;
    --archives) shift && archives="${1:?--archives needs a folder}" ;;
    *)
        echo "android-tools: unknown option $1" >&2
        exit 2
        ;;
    esac
    shift
done

google=https://dl.google.com/android/repository
temurin=https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2
case "$(uname -s)" in
MINGW* | MSYS* | CYGWIN*)
    ndk=(android-ndk-r29-windows.zip 4f83a1a87ea0d33ae2b43812ce27b768be949bc78acf90b955134d19e3068f1c)
    build=(build-tools_r36_windows.zip aa1095cb14d83e483818a748a2c06faaeb8e601561b06a356a119a1b2ca280d3)
    phone=(platform-tools_r37.0.4-win.zip 03970b47fa3fa4115287c1ed1a47226bbee4d7af467abf42b31ddcdbac02722a)
    jdk=(OpenJDK21U-jdk_x64_windows_hotspot_21.0.13.1_2.zip bbebea1469996b276683c9299c227b294f85c847039c82633218186a4ad4fbf2)
    ;;
Linux)
    ndk=(android-ndk-r29-linux.zip 4abbbcdc842f3d4879206e9695d52709603e52dd68d3c1fff04b3b5e7a308ecf)
    build=(build-tools_r36_linux.zip 5d9ac77fb6ff43d9da518a337b4fcf8f9097113df531d99ccefe80ef7ce8250b)
    phone=(platform-tools_r37.0.4-linux.zip dc3b78d8707b2163a510bc6a4715315e7735df71282d5112544fceeb96ad9ec8)
    jdk=(OpenJDK21U-jdk_x64_linux_hotspot_21.0.13.1_2.tar.gz bb8a93f9ae6e7a693b2b721e85dbeff26ae1a77447985a8d7afcdd9c7cf6222e)
    ;;
*)
    echo "android-tools: only for Windows and Linux" >&2
    exit 1
    ;;
esac
platform=(platform-36_r02.zip 37607369a28c5b640b3a7998868d45898ebcb777565a0e85f9acf36f29631d2e)
bundletool=(bundletool-all-1.18.3.jar a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29)

common="$(git rev-parse --path-format=absolute --git-common-dir)"
tools="${common%/.git}/tools"
# Each part: what it is, the folder it is, its archive's address and its SHA-256.
parts=()
part() { [[ -e "$2" ]] || parts+=("$1" "$2" "$3" "$4"); }
of="${sdk:-$tools/android/sdk}"
if [[ -z "$only" ]]; then
    part "the NDK" "$of/ndk/29.0.14206865" "$google/${ndk[0]}" "${ndk[1]}"
    part "the SDK's build tools" "$of/build-tools/36.0.0" "$google/${build[0]}" "${build[1]}"
    part "the SDK's platform" "$of/platforms/android-36" "$google/${platform[0]}" "${platform[1]}"
fi
if [[ -z "$sdk$only" ]]; then
    part "the SDK's phone tools" "$of/platform-tools" "$google/${phone[0]}" "${phone[1]}"
    part "a JDK" "$tools/android/jdk" "$temurin/${jdk[0]}" "${jdk[1]}"
fi
if [[ -z "$sdk" ]]; then
    part "bundletool" "$tools/bundletool/${bundletool[0]}" \
        "https://github.com/google/bundletool/releases/download/1.18.3/${bundletool[0]}" "${bundletool[1]}"
fi

if [[ ${#parts[@]} == 0 ]]; then
    echo "android-tools: nothing is missing"
    exit 0
fi
if [[ "$accept" == 0 ]]; then
    for ((i = 0; i < ${#parts[@]}; i += 4)); do
        echo "android-tools: missing: ${parts[i]}, ${parts[i + 1]}"
    done
    echo "android-tools: to download it, read Google's licence for its SDK and NDK," \
        "https://developer.android.com/studio/terms, and if you accept it run" \
        "bash scripts/android-tools.sh --accept-licence"
    exit 1
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
keep="${archives:-$work}"
mkdir -p "$keep"
for ((i = 0; i < ${#parts[@]}; i += 4)); do
    to="${parts[i + 1]}" address="${parts[i + 2]}"
    file="$keep/${address##*/}"
    echo "android-tools: ${parts[i]}, ${address##*/}"
    if [[ ! -f "$file" ]]; then
        curl -fsSL --retry 3 -o "$file.part" "$address"
        mv "$file.part" "$file"
    fi
    if ! echo "${parts[i + 3]} *$file" | sha256sum --check --quiet; then
        echo "android-tools: $file is not the file expected" >&2
        exit 1
    fi
    mkdir -p "$(dirname "$to")"
    if [[ "$file" == *.jar ]]; then
        cp "$file" "$to"
        continue
    fi
    # Unpacked beside its place, and put there once whole. Each holds one folder.
    rm -rf "$to.part" && mkdir "$to.part"
    case "$file" in
    *.zip) unzip -q "$file" -d "$to.part" ;;
    *) tar -xzf "$file" -C "$to.part" ;;
    esac
    mv "$to.part"/* "$to"
    rmdir "$to.part"
done
echo "android-tools: done"
