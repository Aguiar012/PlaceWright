#!/usr/bin/env python3
"""Makes the template the packager's Android outputs are made from, out of a built APK:
python scripts/android-template.py <in.apk> <template.zip> --aapt2 <aapt2>

The APK may be signed or not. The template holds both forms of what an APK and a bundle
write differently, the manifest and the resources, and one copy of all the rest; its
layout is in .claude/docs/android.md. Needs Google's `aapt2`. The same APK gives the same
bytes.
"""

import argparse
import subprocess
import tempfile
import zipfile
from pathlib import Path


def entries(path):
    with zipfile.ZipFile(path) as file:
        return {i.filename: file.read(i) for i in file.infolist() if not i.is_dir()}


def main():
    options = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    options.add_argument("apk", type=Path)
    options.add_argument("template", type=Path)
    options.add_argument("--aapt2", required=True, type=Path)
    given = options.parse_args()

    with tempfile.TemporaryDirectory() as folder:
        proto = Path(folder) / "proto.apk"
        command = [given.aapt2, "convert", "--output-format", "proto", "-o", proto, given.apk]
        subprocess.run(command, check=True, stdout=subprocess.DEVNULL)
        binary, proto = entries(given.apk), entries(proto)

    template = {}
    for name, data in binary.items():
        if name.startswith("META-INF/"):
            continue
        if name in ("AndroidManifest.xml", "resources.arsc") or name.startswith("res/"):
            template["apk/" + name] = data
        elif name.startswith(("lib/", "assets/")):
            template[name] = data
        elif "/" not in name and name.endswith(".dex"):
            template["dex/" + name] = data
        else:
            template["root/" + name] = data
    for name, data in proto.items():
        if name in ("AndroidManifest.xml", "resources.pb") or name.startswith("res/"):
            template["aab/" + name] = data

    with zipfile.ZipFile(given.template, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as out:
        for name in sorted(template):
            entry = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.create_system = 0
            out.writestr(entry, template[name])


if __name__ == "__main__":
    main()
