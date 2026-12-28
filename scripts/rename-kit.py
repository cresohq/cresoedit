#!/usr/bin/env python3
"""Turns the GPUI crates in vendor/ into the creso-kit crates in kit/ (#736).

One-off: run it on a clean checkout, then `cargo fmt --all` (which skips the four kit crates whose test
files are missing). It can be repeated after a rebase: reset
to the commit before the renaming and run it again.

- Moves every crate to kit/<new name>. Files keep their names.
- Writes the manifests: new package and library names, path dependencies, no crates.io fields.
  Inside the kit the crates keep importing each other by the names they have upstream
  (`gpui`, `gpui_base`, …), through the names of the dependencies, so upstream fixes still apply.
- Renames `gpui_kit` and `gpui-kit` in our code and in the kit, but not in links to upstream.
"""

import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parents[1]

# Old package name -> new one.
NAMES = {
    "gpui-kit": "creso-kit",
    "gpui-kit-assets": "creso-kit-assets",
    "gpui-pre-macros": "creso-kit-macros",
    "gpui-base": "creso-kit-base",
    "gpui-component": "creso-kit-component",
    "gpui-fast": "creso-kit-engine",
    "gpui-fast-apple": "creso-kit-apple",
    "gpui-fast-d3d11": "creso-kit-d3d11",
    "gpui-fast-linux": "creso-kit-linux",
    "gpui-fast-macos": "creso-kit-macos",
    "gpui-fast-macros": "creso-kit-engine-macros",
    "gpui-fast-platform": "creso-kit-platform",
    "gpui-fast-scheduler": "creso-kit-scheduler",
    "gpui-fast-wgpu": "creso-kit-wgpu",
    "gpui-fast-windows": "creso-kit-windows",
    "gpui_derive_refineable": "creso-kit-derive-refineable",
    "gpui_refineable": "creso-kit-refineable",
    "gpui_shared_string": "creso-kit-shared-string",
    "gpui_sum_tree": "creso-kit-sum-tree",
    "gpui_util": "creso-kit-util",
}
DESCRIPTIONS = {
    "creso-kit": "A native desktop UI kit: engine, controls, and icons as one dependency.",
    "creso-kit-assets": "The icons of creso-kit.",
    "creso-kit-macros": "The macros of creso-kit for programs that depend only on creso-kit.",
    "creso-kit-base": "Behavior and state under the controls of creso-kit: editor, text, lists, popups.",
    "creso-kit-component": "The styled controls of creso-kit.",
    "creso-kit-engine": "The engine of creso-kit: windows, elements, layout, and retained rendering.",
    "creso-kit-apple": "The Metal renderer and the text system of creso-kit for macOS.",
    "creso-kit-d3d11": "The Direct3D 11 renderer of creso-kit for Windows.",
    "creso-kit-linux": "The Linux platform layer of creso-kit (Wayland and X11).",
    "creso-kit-macos": "The macOS platform layer of creso-kit.",
    "creso-kit-engine-macros": "The macros of the engine of creso-kit.",
    "creso-kit-platform": "Picks the platform layer of creso-kit for the target.",
    "creso-kit-scheduler": "The task scheduler of creso-kit.",
    "creso-kit-wgpu": "The wgpu renderer and the text system of creso-kit for Linux.",
    "creso-kit-windows": "The Windows platform layer of creso-kit.",
    "creso-kit-derive-refineable": "The derive macro of creso-kit-refineable.",
    "creso-kit-refineable": "Structs whose fields can be overridden one by one, such as styles.",
    "creso-kit-shared-string": "The immutable string type of creso-kit.",
    "creso-kit-sum-tree": "The B+ tree with summaries of creso-kit.",
    "creso-kit-util": "Small helpers of creso-kit.",
}


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


def inline(value):
    if isinstance(value, dict):
        return "{ " + ", ".join(f"{key} = {inline(item)}" for key, item in value.items()) + " }"
    if isinstance(value, list):
        return "[" + ", ".join(map(inline, value)) + "]"
    return json.dumps(value, ensure_ascii=False)


def listed(key, values):
    line = f"{key} = {inline(values)}"
    if len(line) <= 100:
        return line
    return f"{key} = [\n" + "".join(f"    {inline(value)},\n" for value in values) + "]"


def dependency(key, value):
    value = {"version": value} if isinstance(value, str) else dict(value)
    name = value.get("package", key)
    if name in NAMES:
        new = NAMES[name]
        spec = {"path": f"../{new}"}
        if key.replace("_", "-") != new:
            spec["package"] = new
        value.pop("version", None)
        value.pop("package", None)
        value = {**spec, **value}
    if set(value) == {"version"}:
        return f"{key} = {inline(value['version'])}"
    line = f"{key} = {inline(value)}"
    if len(line) > 100 and "features" in value:
        features = value.pop("features")
        head = inline(value)[:-2]
        line = f"{key} = {head}, features = [\n" + "".join(f"    {inline(f)},\n" for f in features) + "] }"
    return line


def manifest(old, new, data):
    library = {"name": new.replace("-", "_"), **{k: v for k, v in data["lib"].items() if k != "name"}}
    out = ["[package]", f'name = "{new}"', 'version = "0.1.0"', 'edition = "2024"',
           f'description = "{DESCRIPTIONS[new]}"', 'license = "Apache-2.0"',
           f'repository = {inline(data["package"]["repository"])}', "publish = false"]
    if data["package"].get("edition", "2024") != "2024":
        out[3] = f'edition = "{data["package"]["edition"]}"'
    if "links" in data["package"]:
        out.append(f'links = "{new}"')
    if "test" in data:
        out.append("autotests = false")
    out += ["", "[lib]"] + [f"{key} = {inline(value)}" for key, value in library.items()]
    for test in data.get("test", []):
        out += ["", "[[test]]"] + [listed(key, value) if isinstance(value, list) else f"{key} = {inline(value)}"
                                   for key, value in test.items()]
    if data.get("features"):
        out += ["", "[features]"] + [listed(key, value) for key, value in data["features"].items()]

    def tables(prefix, table):
        for kind in ("dependencies", "build-dependencies", "dev-dependencies"):
            if table.get(kind):
                out.extend(["", f"[{prefix}{kind}]"])
                out.extend(dependency(key, value) for key, value in table[kind].items())

    tables("", data)
    for target, table in data.get("target", {}).items():
        tables(f"target.'{target}'.", table)
    lints = data.get("lints", {})
    for tool, rules in lints.items():
        out += ["", f"[lints.{tool}]"] + [f"{key} = {inline(value)}" for key, value in rules.items()]
    return "\n".join(out) + "\n"


def rename(path, rules):
    try:
        old = path.read_text(encoding="utf-8")
    except UnicodeDecodeError:
        return
    text = old
    for pattern, replacement in rules:
        text = re.sub(pattern, replacement, text)
    if text != old:
        path.write_text(text, encoding="utf-8")


# Names of the facade. Links to upstream (`longbridge/gpui-kit#…`, `gpui-kit.com`) stay.
FACADE = [(r"\bgpui_kit\b", "creso_kit"), (r"(?<![\w/.-])gpui-kit(?!\.com|[\w-]|/issues|#)", "creso-kit")]
PATHS = [(rf"\bvendor/{old}(?![\w-])", f"kit/{new}") for old, new in NAMES.items()]


def main():
    for old, new in NAMES.items():
        (ROOT / "kit").mkdir(exist_ok=True)
        git("mv", f"vendor/{old}", f"kit/{new}")
        path = ROOT / "kit" / new / "Cargo.toml"
        path.write_text(manifest(old, new, tomllib.loads(path.read_text())))

    # The tests of a crate are a crate of their own and see its library under the new name.
    for new, library in (("base", "gpui_base"), ("component", "gpui_component"),
                         ("assets", "gpui_kit_assets")):
        for path in (ROOT / f"kit/creso-kit-{new}/tests").rglob("*.rs"):
            rename(path, [(rf"\b{library}\b", f"creso_kit_{new}")])
    for path in (ROOT / "kit").rglob("*.rs"):
        rename(path, FACADE + PATHS + [(r"\bDEP_GPUI_ROOT\b", "DEP_CRESO_KIT_ENGINE_ROOT")])

    for name in git("ls-files", "crates", "extensions").splitlines():
        path = ROOT / name
        if path.suffix in (".rs", ".toml"):
            rename(path, FACADE + PATHS + [
                (r"\bgpui_platform_linux\b", "creso_kit_linux"),
                (r"\bgpui-fast-linux\b", "creso-kit-linux"),
                (r"(?<![\w/.-])gpui-fast-windows\b", "creso-kit-windows"),
                (r"(?<![\w/.-])gpui-fast(?![\w-])", "creso-kit-engine"),
                (r"(?<![\w/.-])gpui-base(?![\w-])", "creso-kit-base"),
                (r"(?<![\w/.-])gpui-component(?![\w-])", "creso-kit-component"),
                (r'"gpui::(Window::prompt|App::set_prompt_builder)"', r'"creso_kit_engine::\1"'),
                (r'creso-kit-linux = \{ version = "[^"]*", ', "creso-kit-linux = { workspace = true, "),
            ])

    # Renamed in the lock file as well, so that Cargo keeps every version it holds.
    path = ROOT / "Cargo.lock"
    text = path.read_text()
    for old, new in NAMES.items():
        text = re.sub(rf'^(name = | )"{old}"', rf'\1"{new}"', text, flags=re.M)
        text = re.sub(rf'(name = "{new}"\nversion = )"[^"]*"', r'\1"0.1.0"', text)
    path.write_text(text)

    path = ROOT / "Cargo.toml"
    text = path.read_text()
    text = re.sub(r'gpui-kit = \{ version = "1.1", ',
                  'creso-kit = { path = "kit/creso-kit", ', text)
    text = text.replace('creso-kit = { path = "kit/creso-kit", ',
                        'creso-kit-linux = { path = "kit/creso-kit-linux", default-features = false }\n'
                        'creso-kit = { path = "kit/creso-kit", ')
    text = re.sub(r"^gpui[-_\w]* = \{ path = \"vendor/.*\n", "", text, flags=re.M)
    members = "".join(f'    "kit/{new}",\n' for new in sorted(NAMES.values()))
    text = text.replace('    "extensions/joplin",\n', members + '    "extensions/joplin",\n')
    path.write_text(text)

    # Cargo adds what the tests of the new workspace members need. It also moves three packages to
    # another windows-sys; put that back.
    subprocess.run(["cargo", "metadata", "--format-version", "1"], cwd=ROOT, check=True,
                   stdout=subprocess.DEVNULL)
    path = ROOT / "Cargo.lock"
    packages = path.read_text().split("\n\n")
    for index, package in enumerate(packages):
        if re.search(r'^name = "(anstyle-query|anstyle-wincon|dirs-sys)"$', package, re.M):
            packages[index] = package.replace('"windows-sys 0.101.0"', '"windows-sys 0.61.2"')
    path.write_text("\n\n".join(packages))


if __name__ == "__main__":
    main()
