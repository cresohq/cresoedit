#!/usr/bin/env python3
"""Checks Windows x64 executables before they go into a package.

For every file: it is an x64 PE image, and every DLL it loads (normal and delay-load imports)
ships with Windows or is another FILE in the same folder, so the package runs on a clean
system. API sets (api-ms-win-*, ext-ms-*) are part of Windows. The Visual C++ runtime (vcruntime,
msvcp, the debug CRT) is not: the package links the C runtime statically.

    check-windows-binary.py [--subsystem gui|console] [--optional DLL] FILE...
    check-windows-binary.py --set-gui-subsystem CONSOLE_EXE GUI_EXE

A `.zip` is a native extension package: its `plugin` is checked. `--subsystem` applies to the files
after it, and so does `--optional`: these files are only loaded where that DLL exists.
`--set-gui-subsystem` writes a copy of a console program for the Windows subsystem, like
`editbin /SUBSYSTEM:WINDOWS`.
"""

import argparse
import os
import struct
import sys
import zipfile
from pathlib import Path

MACHINE_AMD64 = 0x8664
SUBSYSTEMS = {"gui": 2, "console": 3}
# Never part of Windows, even when a copy sits in System32 because some installer put it there.
REDISTRIBUTABLE_PREFIXES = ("vcruntime", "msvcp", "vcomp", "concrt", "ucrtbased", "msvcr")


class PeError(ValueError):
    pass


def subsystem_offset(data):
    """Offset of the subsystem field in the optional header of a PE32+ image."""
    if data[:2] != b"MZ" or len(data) < 0x40:
        raise PeError("not a PE file")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        raise PeError("no PE signature")
    optional = pe + 24
    if struct.unpack_from("<H", data, optional)[0] != 0x20B:
        raise PeError("not a PE32+ image")
    return optional + 68


def set_gui_subsystem(source, dest):
    data = bytearray(Path(source).read_bytes())
    offset = subsystem_offset(data)
    if struct.unpack_from("<H", data, offset)[0] != SUBSYSTEMS["console"]:
        raise PeError(f"{source} is not a console program")
    struct.pack_into("<H", data, offset, SUBSYSTEMS["gui"])
    Path(dest).write_bytes(bytes(data))


def read_pe(data):
    """Machine, subsystem, and the DLL names of the import and delay-import tables."""
    if data[:2] != b"MZ" or len(data) < 0x40:
        raise PeError("not a PE file")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        raise PeError("no PE signature")
    machine, sections, _, _, _, optional_size, _ = struct.unpack_from("<HHIIIHH", data, pe + 4)
    optional = pe + 24
    if struct.unpack_from("<H", data, optional)[0] != 0x20B:
        raise PeError("not a PE32+ image")
    subsystem = struct.unpack_from("<H", data, optional + 68)[0]
    directories = optional + 112
    section_table = optional + optional_size
    spans = []
    for index in range(sections):
        entry = section_table + index * 40
        virtual_size, virtual_address, raw_size, raw_pointer = struct.unpack_from("<IIII", data, entry + 8)
        spans.append((virtual_address, max(virtual_size, raw_size), raw_pointer))

    def offset(rva):
        for start, size, raw in spans:
            if start <= rva < start + size:
                return raw + rva - start
        raise PeError(f"address {rva:#x} is in no section")

    def name_at(rva):
        start = offset(rva)
        end = data.index(b"\0", start)
        return data[start:end].decode("ascii")

    def directory(index):
        return struct.unpack_from("<II", data, directories + index * 8)

    names = []
    import_rva, _ = directory(1)
    if import_rva:
        entry = offset(import_rva)
        while True:
            name_rva = struct.unpack_from("<I", data, entry + 12)[0]
            if not name_rva:
                break
            names.append(name_at(name_rva))
            entry += 20
    delay_rva, _ = directory(13)
    if delay_rva:
        entry = offset(delay_rva)
        while True:
            name_rva = struct.unpack_from("<I", data, entry + 4)[0]
            if not name_rva:
                break
            names.append(name_at(name_rva))
            entry += 32
    return machine, subsystem, names


def is_windows_dll(name, system_dir):
    lower = name.lower()
    if lower.startswith(REDISTRIBUTABLE_PREFIXES):
        return False
    if lower.startswith(("api-ms-win-", "ext-ms-")):
        return True
    return (system_dir / name).is_file()


def read_program(path):
    """The bytes of an executable, or of the `plugin` in an extension package."""
    if Path(path).suffix.lower() != ".zip":
        return Path(path).read_bytes()
    try:
        with zipfile.ZipFile(path) as package:
            return package.read("plugin")
    except (zipfile.BadZipFile, KeyError) as err:
        raise PeError(f"not a native extension package: {err}") from err


def check(path, subsystem, optional, files, system_dir):
    machine, actual, names = read_pe(read_program(path))
    problems = []
    if machine != MACHINE_AMD64:
        problems.append(f"machine {machine:#x} is not x64")
    if subsystem and actual != SUBSYSTEMS[subsystem]:
        problems.append(f"subsystem {actual} is not {subsystem} ({SUBSYSTEMS[subsystem]})")
    for name in sorted(set(names), key=str.lower):
        packaged = str(Path(path).with_name(name)).lower() in files
        if not packaged and name.lower() != optional and not is_windows_dll(name, system_dir):
            problems.append(f"loads {name}, which does not ship with Windows")
    return problems, sorted(set(names), key=str.lower)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    raw = sys.argv[1:]
    if not raw or raw[0] in ("-h", "--help"):
        print(__doc__)
        return 0 if raw else 2
    if raw[0] == "--set-gui-subsystem":
        if len(raw) != 3:
            parser.error("--set-gui-subsystem needs CONSOLE_EXE and GUI_EXE")
        try:
            set_gui_subsystem(raw[1], raw[2])
        except (OSError, PeError, struct.error) as err:
            print(f"{raw[1]}: {err}", file=sys.stderr)
            return 1
        return 0
    system_dir = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32"
    subsystem = optional = None
    failed = checked = False
    index = 0
    files = {str(Path(item)).lower() for item in raw}
    while index < len(raw):
        item = raw[index]
        if item == "--subsystem":
            subsystem = raw[index + 1] if index + 1 < len(raw) else None
            if subsystem not in SUBSYSTEMS:
                parser.error(f"unknown subsystem {subsystem}")
            index += 2
            continue
        if item == "--optional":
            optional = raw[index + 1].lower() if index + 1 < len(raw) else ""
            if not optional.endswith(".dll") or Path(optional).name != optional:
                parser.error("--optional needs the name of a DLL")
            index += 2
            continue
        try:
            problems, names = check(item, subsystem, optional, files, system_dir)
        except (OSError, PeError, struct.error, ValueError) as err:
            problems, names = [str(err)], []
        if problems:
            failed = True
            for problem in problems:
                print(f"{item}: {problem}", file=sys.stderr)
        else:
            print(f"{item}: ok ({len(names)} DLLs)")
        index += 1
        checked = True
    if not checked:
        parser.error("no files to check")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
