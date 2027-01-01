#!/usr/bin/env bash
# Source this before building anything for Android. It finds the Android tools and points
# Rust and the C and C++ compiled with it at the NDK's compilers. See
# .claude/docs/android.md.
#
# Set ANDROID_TOOLS to a folder with `jdk` and `sdk`, or keep them in tools/android. A
# worktree with no tools/ of its own uses the main checkout's. Returns 1 if there is none.

_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The main checkout: where the folder of git's own that every worktree shares is.
_main="$(cd "$_root" && git rev-parse --path-format=absolute --git-common-dir 2>/dev/null)"
_main="${_main%/.git}"
if [[ -z "${ANDROID_TOOLS:-}" ]]; then
    for _dir in "$_main/tools/android" "$_root/tools/android"; do
        [[ -d "$_dir/sdk" ]] && ANDROID_TOOLS="$_dir"
    done
fi
if [[ -z "${ANDROID_TOOLS:-}" || ! -d "$ANDROID_TOOLS/sdk" ]]; then
    echo "android-env: no Android tools found; set ANDROID_TOOLS" >&2
    return 1 2>/dev/null || exit 1
fi
# Native Windows tools need a Windows path, not a Git Bash one.
if command -v cygpath >/dev/null 2>&1; then
    ANDROID_TOOLS="$(cygpath -m "$ANDROID_TOOLS")"
fi
export ANDROID_TOOLS
export JAVA_HOME="$ANDROID_TOOLS/jdk"

# What the app is made with. Play says which API level an app is to target; the oldest it
# runs on is Android 10.
export ANDROID_TARGET=36
export ANDROID_MIN=29
export ANDROID_PLATFORM="$ANDROID_TOOLS/sdk/platforms/android-$ANDROID_TARGET/android.jar"
export ANDROID_BUILD_TOOLS="$ANDROID_TOOLS/sdk/build-tools/36.0.0"
export ANDROID_NDK_HOME="$ANDROID_TOOLS/sdk/ndk/29.0.14206865"

_exe=""
_host=linux-x86_64
case "$(uname -s)" in
MINGW* | MSYS* | CYGWIN*) _exe=".exe" _host=windows-x86_64 ;;
Darwin) _host=darwin-x86_64 ;;
esac
export ANDROID_LLVM="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$_host/bin"
export ANDROID_ADB="$ANDROID_TOOLS/sdk/platform-tools/adb$_exe"

# Luau and SQLite are compiled as the Rust is linked: by the NDK's clang, told the system
# and its version. C++'s library goes into ours, as the app holds no other.
for _target in aarch64-linux-android x86_64-linux-android; do
    _name="${_target//-/_}"
    export "CC_$_name=$ANDROID_LLVM/clang$_exe"
    export "CXX_$_name=$ANDROID_LLVM/clang++$_exe"
    export "AR_$_name=$ANDROID_LLVM/llvm-ar$_exe"
    export "RANLIB_$_name=$ANDROID_LLVM/llvm-ranlib$_exe"
    export "CFLAGS_$_name=--target=$_target$ANDROID_MIN"
    export "CXXFLAGS_$_name=--target=$_target$ANDROID_MIN"
    export "CXXSTDLIB_$_name=c++_static"
    _upper="$(tr '[:lower:]' '[:upper:]' <<<"$_name")"
    export "CARGO_TARGET_${_upper}_LINKER=$ANDROID_LLVM/clang$_exe"
    # Rust leaves out the compiler's own library, which has what Luau's code generator tells
    # the processor of new code with. One function that is nowhere fails the build, and not
    # the app as it starts. Play takes only libraries laid out for memory in pages of 16 KB.
    _own="$("$ANDROID_LLVM/clang$_exe" "--target=$_target$ANDROID_MIN" --print-libgcc-file-name)"
    _flags="-Clink-arg=--target=$_target$ANDROID_MIN -Clink-arg=${_own//\\//}"
    _flags+=" -Clink-arg=-Wl,-z,defs -Clink-arg=-Wl,-z,max-page-size=16384"
    export "CARGO_TARGET_${_upper}_RUSTFLAGS=$_flags"
done
unset _root _main _dir _exe _host _target _name _upper _own _flags
