#!/usr/bin/env python3
"""Checks that Linux programs run on the distributions they are meant for.

    python scripts/linux-needs.py <program>...

Reads what each asks of the system it is started on, and fails if that is a newer C or
C++ library than the oldest system we name has, or a library that a system may be
without. Works on any machine: it reads the file, and does not run it.
"""

import re
import struct
import sys

# What AlmaLinux 8 has, where scripts/linux-build.sh links them. Debian 10, Ubuntu 20.04
# and RHEL 8 have these or newer.
NEWEST = {"GLIBC": (2, 28), "GLIBCXX": (3, 4, 25), "CXXABI": (1, 3, 11), "GCC": (8, 0, 0)}

# The C and C++ libraries, which every system has.
ANYWHERE = {
    "libc.so.6", "libm.so.6", "libdl.so.2", "librt.so.1", "libpthread.so.0",
    "ld-linux-x86-64.so.2", "libgcc_s.so.1", "libstdc++.so.6",
}
# A desktop's sound and its devices, which the player alone may ask for.
DESKTOP = {"libasound.so.2", "libudev.so.1"}


def needs(data):
    """The libraries an ELF file asks for, and the (library, version) pairs."""
    if data[:6] != b"\x7fELF\x02\x01":
        raise ValueError("not a 64-bit Linux program")
    offset, = struct.unpack_from("<Q", data, 40)
    size, count = struct.unpack_from("<HH", data, 58)
    sections = [struct.unpack_from("<IIQQQQIIQQ", data, offset + i * size) for i in range(count)]

    def text(strings, at):
        start = sections[strings][4] + at
        return data[start:data.index(b"\0", start)].decode()

    libraries, versions = set(), set()
    for _, kind, _, _, at, length, link, info, _, _ in sections:
        if kind == 6:  # SHT_DYNAMIC
            for entry in range(at, at + length, 16):
                tag, value = struct.unpack_from("<QQ", data, entry)
                if tag == 1:  # DT_NEEDED
                    libraries.add(text(link, value))
        elif kind == 0x6FFFFFFE:  # SHT_GNU_verneed
            for _ in range(info):
                _, names, file, first, following = struct.unpack_from("<HHIII", data, at)
                name = at + first
                for _ in range(names):
                    _, _, _, version, further = struct.unpack_from("<IHHII", data, name)
                    versions.add((text(link, file), text(link, version)))
                    name += further
                at += following
    return libraries, versions


def faults(path):
    with open(path, "rb") as file:
        libraries, versions = needs(file.read())
    if not libraries:
        return ["asks for no library at all, so this check does not read it rightly"]
    found = []
    allowed = ANYWHERE | (DESKTOP if "player" in re.split(r"[\\/]", path)[-1] else set())
    for library in sorted(libraries - allowed):
        found.append(f"needs {library}, which a system may be without")
    newest = {}
    for library, version in versions:
        match = re.fullmatch(r"([A-Z]+)_([0-9.]+)", version)
        if not match or match[1] not in NEWEST:
            if library in ANYWHERE:
                found.append(f"needs {version} of {library}, which is not one we know")
            continue
        number = tuple(int(part) for part in match[2].split("."))
        newest[match[1]] = max(newest.get(match[1], (0,)), number)
        if number > NEWEST[match[1]]:
            most = ".".join(map(str, NEWEST[match[1]]))
            found.append(f"needs {version} of {library}, newer than {most}")
    said = ", ".join(f"{name} {'.'.join(map(str, n))}" for name, n in sorted(newest.items()))
    print(f"linux-needs: {path}: {said}; {' '.join(sorted(libraries))}")
    return found


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    failed = False
    for path in sys.argv[1:]:
        for fault in faults(path):
            failed = True
            print(f"linux-needs: {path} {fault}", file=sys.stderr)
    if failed:
        sys.exit("linux-needs: build them with scripts/linux-build.sh")


if __name__ == "__main__":
    main()
