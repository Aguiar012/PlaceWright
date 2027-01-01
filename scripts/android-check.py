#!/usr/bin/env python3
"""Checks the Android outputs with Google's own tools:
python scripts/android-check.py [--large] [--phone <serial>] [--save]

It builds the small app in crates/apk/tests/template, makes it a template, puts a pack in
it as an APK and as a bundle, and has `zipalign`, `apksigner`, `aapt2`, `jarsigner` and
`bundletool` check them. `bundletool` also makes the APKs a phone would get from Google
Play out of the bundle. Nothing here is needed to use PlaceWright or to run its tests.

--large  with packs of 210 MB, which goes in an asset pack, and of 1.5 GB, which goes in
         two: some 6 GB of disk while it runs
--phone  installs the outputs on the phone with this serial as dev.placewright.apktest,
         starts each for two seconds, reads what it says of its pack, and removes it
--save   writes the template the tests use, crates/apk/tests/fixtures/template.zip
--outputs <folder>  builds nothing, and has the tools check every APK and bundle that is in
         this folder, such as the `android` of a game's build

Needs, in tools/ of this checkout or the main one, what scripts/android-tools.sh puts
there: android/jdk, android/sdk with build-tools, the platform and the NDK, and bundletool,
whose SHA-256 is checked. With no android/ there, the SDK that ANDROID_HOME names and the
JDK of JAVA_HOME_21_X64 or JAVA_HOME are used. Everything it writes is under
<target>/android-check.
"""

import argparse
import array
import hashlib
import os
import re
import shutil
import struct
import subprocess
import sys
import time
import zipfile
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
WORK = TARGET / "android-check"
SOURCE = ROOT / "crates/apk/tests/template"
FIXTURE = ROOT / "crates/apk/tests/fixtures/template.zip"
ID = "dev.placewright.apktest"
BUNDLETOOL = "bundletool-all-1.18.3.jar"
BUNDLETOOL_SHA256 = "a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29"
EXE = ".exe" if os.name == "nt" else ""
PAGE = 16384


def tools():
    common = ["git", "-C", str(ROOT), "rev-parse", "--path-format=absolute", "--git-common-dir"]
    main = Path(subprocess.check_output(common, text=True).strip()).parent
    for root in (ROOT, main):
        if (root / "tools/android").is_dir():
            return root / "tools", root / "tools/android/sdk", root / "tools/android/jdk"
    sdk = os.environ.get("ANDROID_HOME")
    jdk = os.environ.get("JAVA_HOME_21_X64") or os.environ.get("JAVA_HOME")
    if not sdk or not jdk:
        sys.exit("android-check: there are no Android tools: see scripts/android-tools.sh")
    return main / "tools", Path(sdk), Path(jdk)


# The versions scripts/android-env.sh has: a runner has newer ones too.
TOOLS, SDK, JDK = tools()
BUILD = SDK / "build-tools/36.0.0"
PLATFORM = SDK / "platforms/android-36/android.jar"
AAPT2 = BUILD / f"aapt2{EXE}"
ADB = SDK / f"platform-tools/adb{EXE}"


def run(*command, **options):
    done = subprocess.run(
        [str(part) for part in command],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        encoding="utf-8",
        errors="replace",
        **options,
    )
    if done.returncode:
        sys.exit(f"android-check: {' '.join(map(str, command))}\n{done.stdout[-4000:]}")
    return done.stdout


def java(jar, *given):
    return run(JDK / f"bin/java{EXE}", "-jar", jar, *given)


def want(text, *parts):
    for part in parts:
        if part not in text:
            sys.exit(f"android-check: no `{part}` in\n{text[:4000]}")


def png(path, side, at):
    """A PNG of `side` pixels, each the colour `at(x, y)` gives."""
    rows = b"".join(
        b"\0" + b"".join(bytes(at(x, y)) for x in range(side)) for y in range(side)
    )
    chunk = lambda kind, data: (
        struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    )
    head = struct.pack(">IIBBBBB", side, side, 8, 6, 0, 0, 0)
    path.parent.mkdir(parents=True, exist_ok=True)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows, 9))
    path.write_bytes(data + chunk(b"IEND", b""))


def template():
    """Builds the small app and makes it a template."""
    work = WORK / "template"
    res = work / "res"
    shutil.copytree(SOURCE / "res", res)
    grey = lambda x, y: (128, 128, 128, 255)
    png(res / "drawable-xxxhdpi/icon_foreground.png", 8, grey)
    png(res / "mipmap-xxxhdpi/icon.png", 8, grey)
    run(AAPT2, "compile", "--dir", res, "-o", work / "res.zip")
    apk = work / "template.apk"
    manifest = SOURCE / "AndroidManifest.xml"
    run(AAPT2, "link", "-I", PLATFORM, "--manifest", manifest, "-o", apk, work / "res.zip")
    java_files = sorted((SOURCE / "java").rglob("*.java"))
    classes = work / "classes"
    run(JDK / f"bin/javac{EXE}", "--release", "11", "-cp", PLATFORM, "-d", classes, *java_files)
    d8 = [JDK / f"bin/java{EXE}", "-cp", BUILD / "lib/d8.jar", "com.android.tools.r8.D8"]
    d8 += ["--release", "--min-api", "29", "--lib", PLATFORM, "--output", work]
    run(*d8, *sorted(classes.rglob("*.class")))
    clang = next(SDK.glob(f"ndk/29.*/toolchains/llvm/prebuilt/*/bin/clang{EXE}"))
    flags = ["--target=aarch64-linux-android29", "-shared", "-s", "-Os"]
    flags += ["-Wl,-z,max-page-size=16384", "-Wl,--build-id=none"]
    run(clang, *flags, SOURCE / "proof.c", "-o", work / "libproof.so")
    with zipfile.ZipFile(apk, "a") as out:
        out.write(work / "classes.dex", "classes.dex")
        out.write(work / "libproof.so", "lib/arm64-v8a/libproof.so")
        out.writestr("assets/own.txt", "the template's own asset\n")
    made = WORK / "template.zip"
    run(sys.executable, ROOT / "scripts/android-template.py", apk, made, "--aapt2", AAPT2)
    return made


def pack(path, size):
    """A pack with, at every eighth byte, its own place."""
    step = 1 << 23
    with open(path, "wb") as out:
        for at in range(0, size, step):
            array.array("Q", range(at, min(at + step, size), 8)).tofile(out)


def check_apk(apk, size):
    want(run(BUILD / f"zipalign{EXE}", "-c", "-P", "16", "-v", "4", apk), "Verification successful")
    said = java(BUILD / "lib/apksigner.jar", "verify", "--verbose", "--print-certs", apk)
    want(said, "Verified using v3 scheme (APK Signature Scheme v3): true")
    want(said, "certificate DN: CN=Proof Game", "key algorithm: RSA", "key size (bits): 4096")
    if "WARNING" in said:
        sys.exit(f"android-check: apksigner warns\n{said}")
    # It looks at scheme 2 only for the versions of Android that read no later one.
    older = ["--min-sdk-version", "24", "--max-sdk-version", "27"]
    said = java(BUILD / "lib/apksigner.jar", "verify", "--verbose", *older, apk)
    want(said, "Verified using v2 scheme (APK Signature Scheme v2): true")
    said = run(AAPT2, "dump", "badging", apk)
    want(said, f"package: name='{ID}' versionCode='42' versionName='1.2.3'")
    want(said, "application-label:'Proof Gamé'", "launchable-activity: name='dev.placewright.proof.Main'")
    said = run(AAPT2, "dump", "xmltree", "--file", "AndroidManifest.xml", apk)
    want(said, f"{ID}.files;{ID}.more", f'"{ID}.OWN"')
    want(run(AAPT2, "dump", "resources", apk), f"Package name={ID} id=7f")
    places = offsets(apk)
    at, length = places["assets/game.pwpack"]
    if at % PAGE or length != size or places["lib/arm64-v8a/libproof.so"][0] % PAGE:
        sys.exit(f"android-check: out of place: {places}")


def offsets(path):
    """Where each stored entry of a zip lies, and its length."""
    places = {}
    with zipfile.ZipFile(path) as file, open(path, "rb") as raw:
        for entry in file.infolist():
            if entry.compress_type == zipfile.ZIP_STORED:
                raw.seek(entry.header_offset + 26)
                name, extra = struct.unpack("<HH", raw.read(4))
                places[entry.filename] = (entry.header_offset + 30 + name + extra, entry.file_size)
    return places


def phone_apks(aab, folder):
    """Has `jarsigner` and `bundletool` check a bundle; gives the folder of the APKs that a
    phone would get of it."""
    signed = run(JDK / f"bin/jarsigner{EXE}", "-verify", aab)
    want(signed, "jar verified.")
    if "unsigned entries" in signed:
        sys.exit(f"android-check: {signed}")
    jar = TOOLS / "bundletool" / BUNDLETOOL
    java(jar, "validate", f"--bundle={aab}")
    spec = folder / "phone.json"
    spec.write_text(
        '{"supportedAbis": ["arm64-v8a"], "supportedLocales": ["en-GB"],'
        ' "screenDensity": 450, "sdkVersion": 36}'
    )
    apks = folder / "phone.apks"
    signing = [f"--ks={WORK / 'play.p12'}", "--ks-key-alias=play", "--ks-pass=pass:no-secret"]
    given = [f"--bundle={aab}", f"--output={apks}", f"--device-spec={spec}", *signing]
    java(jar, "build-apks", *given)
    splits = folder / "splits"
    with zipfile.ZipFile(apks) as file:
        file.extractall(splits)
    return splits


def check_aab(aab, size, pieces, folder):
    splits = phone_apks(aab, folder)
    found = {}
    for apk in sorted(splits.rglob("*.apk")):
        places = offsets(apk)
        for name, (at, length) in places.items():
            if "game.pwpack" in name and not name.endswith(".pieces"):
                found[name] = length
                print(f"    {apk.name}: {name}, {length} bytes, {at % PAGE} past a page")
            if name.endswith(".so") and at % PAGE:
                sys.exit(f"android-check: {name} in {apk.name} is out of place")
    names = ["assets/game.pwpack"]
    if pieces > 1:
        names = [f"assets/game.pwpack.{n + 1}" for n in range(pieces)]
    elif pieces:
        names = ["assets/game.pwpack.1"]
    if sorted(found) != names or sum(found.values()) != size:
        sys.exit(f"android-check: the phone would get {found}")
    master = next(splits.rglob("base-master.apk"))
    said = run(AAPT2, "dump", "badging", master)
    want(said, f"package: name='{ID}' versionCode='42' versionName='1.2.3'", "Proof Gamé")
    want(run(AAPT2, "dump", "xmltree", "--file", "AndroidManifest.xml", master), f"{ID}.files")


def phone(serial, install, size, pieces):
    """Installs with `install`, starts the app, reads what it says, and removes it."""
    adb = [ADB, "-s", serial]
    try:
        install()
        run(*adb, "logcat", "-c")
        run(*adb, "shell", "am", "start", "-W", "-n", f"{ID}/dev.placewright.proof.Main")
        for _ in range(20):
            said = run(*adb, "logcat", "-d", "-s", "ApkProof:I")
            if "GOOD" in said or "FAILED" in said:
                break
            time.sleep(0.5)
        want(said, f"GOOD {ID}, label Proof Gamé, pack {size} in {max(pieces, 1)}", "join = true")
        print("    the phone:", re.search("GOOD .*", said)[0])
    finally:
        run(*adb, "uninstall", ID)


def case(made, size, pieces, serial):
    print(f"  a pack of {size} bytes, {pieces} asset packs")
    folder = WORK / f"pack-{size}"
    folder.mkdir()
    pack(folder / "pack", size)
    apk, aab = folder / "game.apk", folder / "game.aab"
    example = TARGET / f"release/examples/android_outputs{EXE}"
    icon = WORK / "icon.png"
    said = run(example, made, folder / "pack", ID, icon, WORK / "key", apk, aab)
    print("    " + said.strip().replace("\n", "\n    "))
    (folder / "pack").unlink()
    with ThreadPoolExecutor() as at_once:
        both = [at_once.submit(check_apk, apk, size)]
        both.append(at_once.submit(check_aab, aab, size, pieces, folder))
        for one in both:
            one.result()
    if serial:
        adb = [ADB, "-s", serial]
        if size < 1 << 24:
            phone(serial, lambda: run(*adb, "install", "--no-streaming", apk), size, 1)
        splits = sorted((folder / "splits").rglob("*.apk"))
        phone(serial, lambda: run(*adb, "install-multiple", *splits), size, pieces)
    shutil.rmtree(folder)


def check_outputs(given):
    """Checks outputs made elsewhere, of which nothing is known but their form."""
    apks, aabs = sorted(given.rglob("*.apk")), sorted(given.rglob("*.aab"))
    if not apks or not aabs:
        sys.exit(f"android-check: {given} lacks an APK or a bundle")
    for apk in apks:
        zipalign = run(BUILD / f"zipalign{EXE}", "-c", "-P", "16", "-v", "4", apk)
        want(zipalign, "Verification successful")
        said = java(BUILD / "lib/apksigner.jar", "verify", "--verbose", "--print-certs", apk)
        want(said, "Verified using v3 scheme (APK Signature Scheme v3): true")
        if "WARNING" in said:
            sys.exit(f"android-check: apksigner warns\n{said}")
        print(f"  {apk.name}: {looks(apk)}")
    for at, aab in enumerate(aabs):
        folder = WORK / f"bundle-{at}"
        folder.mkdir()
        splits = phone_apks(aab, folder)
        print(f"  {aab.name}: {looks(next(splits.rglob('base-master.apk')))}")
        shutil.rmtree(folder)


def looks(apk):
    """What `aapt2` says an APK is, its libraries being where a phone can map them."""
    said = run(AAPT2, "dump", "badging", apk)
    want(said, "launchable-activity: name=", "application-label:")
    for name, (at, _) in offsets(apk).items():
        if name.endswith(".so") and at % PAGE:
            sys.exit(f"android-check: {name} in {apk.name} is out of place")
    return said.splitlines()[0]


def play_key():
    """The key that stands in for Google Play's own."""
    keytool = [JDK / f"bin/keytool{EXE}", "-genkeypair", "-keystore", WORK / "play.p12"]
    keytool += ["-alias", "play", "-keyalg", "RSA", "-storepass", "no-secret", "-dname", "CN=Play"]
    run(*keytool, "-validity", "10000")


def main():
    options = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    options.add_argument("--large", action="store_true")
    options.add_argument("--phone")
    options.add_argument("--save", action="store_true")
    options.add_argument("--outputs", type=Path)
    given = options.parse_args()
    os.environ["JAVA_HOME"] = str(JDK)
    sys.stdout.reconfigure(encoding="utf-8")
    jar = TOOLS / "bundletool" / BUNDLETOOL
    if hashlib.sha256(jar.read_bytes()).hexdigest() != BUNDLETOOL_SHA256:
        sys.exit(f"android-check: {jar} is not the one it should be")

    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir(parents=True)
    play_key()
    if given.outputs:
        check_outputs(given.outputs)
        print("android-check: all is well")
        return
    made = template()
    if given.save:
        FIXTURE.parent.mkdir(exist_ok=True)
        shutil.copy(made, FIXTURE)
    print("the template is made")
    cargo = ["cargo", "build", "--release", "-p", "placewright-apk", "--example", "android_outputs"]
    run(*cargo, cwd=ROOT)
    png(WORK / "icon.png", 512, lambda x, y: (x // 2, y // 2, 255 * ((x // 64 + y // 64) % 2), 255))
    case(made, 1 << 20, 0, given.phone)
    if given.large:
        case(made, 210_000_000, 1, given.phone)
        case(made, 1_500_000_000, 2, given.phone)
    print("android-check: all is well")


if __name__ == "__main__":
    main()
