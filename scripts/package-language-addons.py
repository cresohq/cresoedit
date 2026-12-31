#!/usr/bin/env python3
"""Build language extensions from pinned Cargo or GitHub grammar sources."""

import argparse
import hashlib
import io
import json
import re
import shutil
from pathlib import Path
import subprocess
import tempfile
import tarfile
import tomllib
from urllib.request import urlopen
import zipfile


# After 3.7.0: fish 4 `{ … }` blocks, `^` in words, and `NAME=value command`. crates.io only has
# 3.6.0, which reads the lines after them wrong.
FISH_REVISION = "b7f1d682941e0c62dfcd6bf9ef481638351bab16"
BLOOD_REVISION = "3acea56cbbdad58cfe9e2448a6cac6c38a67c2a9"

# Grammars built from a pinned upstream commit instead of a crate: repository and commit.
GIT_SOURCES = {
    "blood": ("https://github.com/anomalyco/blood", BLOOD_REVISION),
    "fish": ("https://github.com/ram02z/tree-sitter-fish", FISH_REVISION),
}

# Grammar key, source subdirectory, and optional GPUI query directory.
PACKAGES = {
    "bash": ("bash-0.23.3", [("bash", ".", None)]),
    "blood": (f"blood-{BLOOD_REVISION}", [("blood", ".", None)]),
    "c": ("c-0.24.1", [("c", ".", None)]),
    "cmake": ("cmake-0.7.1", [("cmake", ".", None)]),
    "cpp": ("cpp-0.23.4", [("cpp", ".", None)]),
    "csharp": ("c-sharp-0.23.1", [("csharp", ".", None)]),
    "css": ("css-0.23.2", [("css", ".", None)]),
    "dockerfile": ("dockerfile-0.2.0", [("dockerfile", ".", None)]),
    "fish": (f"fish-{FISH_REVISION}", [("fish", ".", None)]),
    "go": ("go-0.23.4", [("go", ".", None)]),
    "hcl": ("hcl-1.1.0", [("hcl", ".", None)]),
    "html": ("html-0.23.2", [("html", ".", "html")]),
    "java": ("java-0.23.5", [("java", ".", None)]),
    "javascript": ("javascript-0.23.1", [("javascript", ".", "javascript")]),
    "json": ("json-0.24.8", [("json", ".", "json")]),
    "kotlin": ("kotlin-sg-0.4.0", [("kotlin", ".", None)]),
    "less": ("less-1.0.0", [("less", ".", None)]),
    "lua": ("lua-0.4.1", [("lua", ".", None)]),
    "make": ("make-1.1.1", [("make", ".", None)]),
    "markdown": ("md-0.5.4", [
        ("markdown", "tree-sitter-markdown", "markdown"),
        ("markdown_inline", "tree-sitter-markdown-inline", "markdown_inline"),
    ]),
    "php": ("php-0.24.2", [("php", "php", "php")]),
    "python": ("python-0.23.6", [("python", ".", None)]),
    "ruby": ("ruby-0.23.1", [("ruby", ".", None)]),
    "rust": ("rust-0.24.2", [("rust", ".", "rust")]),
    "scss": ("scss-1.0.0", [("scss", ".", None)]),
    "sql": ("sequel-0.3.13", [("sql", ".", None)]),
    "swift": ("swift-0.7.0", [("swift", ".", None)]),
    "toml": ("toml-ng-0.7.0", [("toml", ".", None)]),
    "typescript": ("typescript-0.23.2", [
        ("typescript", "typescript", "typescript"), ("tsx", "tsx", None),
    ]),
    "xml": ("xml-0.7.0", [("xml", "xml", None)]),
    "yaml": ("yaml-0.7.2", [("yaml", ".", None)]),
    "zig": ("zig-1.1.2", [("zig", ".", None)]),
}

LOCAL_QUERIES = Path(__file__).resolve().parents[1] / "addons" / "queries"
LOCAL_ICONS = LOCAL_QUERIES.parent / "icons"
RECIPES = LOCAL_QUERIES.parent / "languages"


def register_recipe(path):
    """A single-grammar pack needs only a recipe. The editor reads its language metadata."""
    ident = path.stem
    if not re.fullmatch(r"[a-z][a-z0-9-]{0,47}", ident) or ident in PACKAGES:
        raise ValueError(f"Invalid or duplicate language ID: {ident}")
    recipe = tomllib.loads(path.read_text(encoding="utf-8"))
    revision = recipe["revision"]
    repository = recipe["repository"]
    if not re.fullmatch(r"[0-9a-f]{40}", revision) or not re.fullmatch(
        rf"https://github\.com/[a-zA-Z0-9-]+/tree-sitter-{ident}", repository
    ):
        raise ValueError(f"Expected a pinned GitHub tree-sitter-{ident} repository")
    language = recipe["language"]
    if not language.get("name") or not language.get("extensions"):
        raise ValueError(f"{ident} needs a name and file extensions")
    GIT_SOURCES[ident] = (repository, revision)
    PACKAGES[ident] = (f"{ident}-{revision}", [(ident, ".", None)])
    return language

# Crates published without a license file: the upstream commit that added it, and its name.
# Both grammars are MIT in their Cargo.toml at the pinned revision.
LICENSE_SOURCES = {
    "less": ("929704772ce83aea7ba63736871f866b706d9c75", "LICENSE.md"),
    "scss": ("8f47fa8be72ac299cab4c6aa02668635f2dcd4be", "LICENSE"),
}


def source_license(source, repository, revision, filename="LICENSE"):
    license_file = source / filename
    if license_file.exists():
        return license_file.read_bytes()
    repo = repository.removesuffix(".git").removeprefix("https://github.com/")
    with urlopen(f"https://raw.githubusercontent.com/{repo}/{revision}/{filename}", timeout=30) as response:
        return response.read()


def package_files(ident, crate, grammars, registry, gpui, tmp, version, language=None):
    source = registry / f"tree-sitter-{crate}"
    if ident in GIT_SOURCES:
        repository, revision = GIT_SOURCES[ident]
    else:
        repository = tomllib.loads((source / "Cargo.toml").read_text())["package"]["repository"]
        revision = json.loads((source / ".cargo_vcs_info.json").read_text())["git"]["sha1"]
    manifest = {"schema": 1, "id": ident, "version": version}
    if language:
        manifest["language"] = language
    license_revision, license_name = LICENSE_SOURCES.get(
        ident, (revision, "LICENSE.md" if ident == "lua" else "LICENSE")
    )
    files = {
        "LICENSE": source_license(source, repository, license_revision, license_name),
        "NOTICE": f"Tree-sitter grammar and queries: {repository} at {revision}\n".encode(),
    }
    if ident == "blood":
        # The favicon has a 1024-unit viewBox. Bound its intrinsic raster size in file lists.
        icon = (source / "favicon.svg").read_bytes()
        files["icon.svg"] = icon.replace(b"<svg ", b'<svg width="32" height="32" ', 1)
        files["NOTICE"] += b"Blood file icon from site/public/favicon.svg in the same revision (MIT)\n"
    if ident == "go":
        manifest["extensions"] = ["go"]
    if any(query_dir for _, _, query_dir in grammars):
        files["LICENSE-gpui-component"] = source_license(
            gpui, "https://github.com/longbridge/gpui-kit", "v0.11.0", "LICENSE-APACHE"
        )
        files["NOTICE"] += b"Editor queries also from https://github.com/longbridge/gpui-kit at v0.11.0\n"
    if ident == "cpp":
        c_source = registry / "tree-sitter-c-0.24.1"
        files["LICENSE-tree-sitter-c"] = (c_source / "LICENSE").read_bytes()
        files["NOTICE"] += b"Shared C queries from https://github.com/tree-sitter/tree-sitter-c at v0.24.1\n"
    if ident == "kotlin":
        nvim_revision = "f8ab59861eed4a1c168505e3433462ed800f2bae"
        files["LICENSE-nvim-treesitter"] = source_license(
            source, "https://github.com/nvim-treesitter/nvim-treesitter", nvim_revision, "LICENSE"
        )
        files["NOTICE"] += f"Kotlin highlighting based on https://github.com/nvim-treesitter/nvim-treesitter at {nvim_revision}\n".encode()
    if ident in {"hcl", "less", "scss"}:
        files["NOTICE"] += f"{ident.upper()} highlighting query from CresoEdit\n".encode()
    for key, subdirectory, query_dir in grammars:
        grammar_source = source / subdirectory
        wasm = tmp / f"{key}.wasm"
        subprocess.run(
            ["tree-sitter", "build", "--wasm", "--output", str(wasm), str(grammar_source)],
            check=True,
        )
        files["grammar.wasm" if ident == "go" else wasm.name] = wasm.read_bytes()
        original_queries = source / "queries"
        if ident == "markdown":
            original_queries = grammar_source / "queries"
        elif ident == "xml":
            original_queries = source / "queries" / key
        kinds = ["highlights", "injections", "locals"]
        if language and language.get("symbols"):
            kinds.append("tags")
        for kind in kinds:
            filename = f"{kind}.scm"
            query = original_queries / filename
            gpui_queries = gpui / "src/component/highlighter/languages"
            if not gpui_queries.is_dir():
                gpui_queries = gpui / "src/highlighter/languages"
            override = gpui_queries / (query_dir or "") / filename
            if query_dir and override.is_file():
                query = override
            local_query = LOCAL_QUERIES / key / filename
            if local_query.is_file():
                query = local_query
            if key == "typescript" and kind == "injections":
                query = gpui_queries / "javascript" / filename
            if key in {"markdown_inline", "tsx"} and kind == "injections":
                continue
            if query.is_file() or kind in ("highlights", "tags"):
                content = query.read_bytes()
                if key == "cpp" and kind == "highlights":
                    content = (c_source / "queries" / filename).read_bytes() + b"\n" + content
                files[filename if ident == "go" else f"{key}.{filename}"] = content
    for source_name, archive_name in (
        (f"{ident}.svg", "icon.svg"),
        (f"{ident}-light.svg", "icon-light.svg"),
    ):
        icon = LOCAL_ICONS / source_name
        if icon.is_file():
            files[archive_name] = icon.read_bytes()
    files["manifest.json"] = json.dumps(manifest).encode()
    return files


def fetch_crate(spec, directory):
    name, _ = spec.rsplit("-", 1)
    fetch_archive(f"https://static.crates.io/crates/{name}/{spec}.crate", spec, directory)


def fetch_archive(url, folder, directory):
    """Unpacks a `.tar.gz` whose files are all in `folder`, unless it is already there."""
    if (directory / folder).is_dir():
        return
    with urlopen(url, timeout=30) as response:
        archive = io.BytesIO(response.read())
    with tarfile.open(fileobj=archive, mode="r:gz") as members:
        members.extractall(directory, filter="data")


def fetch_blood(directory, crate):
    """The mirror lags upstream. Generate the missing parser from Blood's own editor sources."""
    destination = directory / f"tree-sitter-{crate}"
    if destination.is_dir():
        return
    _, revision = GIT_SOURCES["blood"]
    base = f"https://raw.githubusercontent.com/anomalyco/blood/{revision}"
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        source = Path(tmp) / "blood"
        for name in ("grammar.js", "tree-sitter.json", "src/scanner.c", "queries/highlights.scm",
                     "LICENSE", "favicon.svg"):
            remote = {"LICENSE": "LICENSE", "favicon.svg": "site/public/favicon.svg"}.get(
                name, f"editors/tree-sitter/{name}"
            )
            target = source / name
            target.parent.mkdir(parents=True, exist_ok=True)
            with urlopen(f"{base}/{remote}", timeout=30) as response:
                target.write_bytes(response.read())
        subprocess.run(["tree-sitter", "generate", "--js-runtime", "native"], cwd=source, check=True)
        source.rename(destination)


def fetch_sources(ident, directory):
    directory.mkdir(parents=True, exist_ok=True)
    crate, grammars = PACKAGES[ident]
    if ident == "blood":
        fetch_blood(directory, crate)
    elif ident in GIT_SOURCES:
        repository, revision = GIT_SOURCES[ident]
        fetch_archive(f"{repository}/archive/{revision}.tar.gz", f"tree-sitter-{crate}", directory)
    else:
        fetch_crate(f"tree-sitter-{crate}", directory)
    if ident == "cpp":
        fetch_crate("tree-sitter-c-0.24.1", directory)
    if any(query_dir for _, _, query_dir in grammars):
        fetch_crate("gpui-component-0.11.0", directory)


def extension_entry(ident, version, archive, output):
    extension_id = f"creso.language-{ident}"
    if not re.fullmatch(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", version):
        raise ValueError(f"Invalid version for {ident}: {version}")
    with zipfile.ZipFile(archive) as package:
        manifest = json.loads(package.read("manifest.json"))
    if manifest["schema"] != 1 or manifest["id"] != ident or manifest["version"] != version:
        raise ValueError(f"Archive does not match {ident} {version}")
    language = manifest.get("language")
    manifest = {
        "id": extension_id,
        "name": language["name"] if language else ident.capitalize(),
        "description": f"Syntax highlighting for {ident}",
        "kind": "language",
        "version": version,
        "api_version": 1,
    }
    asset = output / f"{extension_id}-{version}.zip"
    if archive != asset:
        shutil.copyfile(archive, asset)
    entry = {
        "manifest": manifest,
        "sha256": hashlib.sha256(asset.read_bytes()).hexdigest(),
    }
    if language:
        entry["language"] = language
    asset.with_suffix(".json").write_text(json.dumps(entry), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("registry", type=Path, help="Cargo registry source directory with the pinned crates")
    parser.add_argument("output", type=Path)
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--language")
    selection.add_argument("--recipe", type=Path, help="Local <language-id>.toml to build")
    parser.add_argument("--version", default="1.0.0")
    parser.add_argument("--fetch-sources", action="store_true")
    args = parser.parse_args()
    recipes = {}
    if args.recipe:
        args.language = args.recipe.stem
        recipes[args.language] = register_recipe(args.recipe)
    else:
        for path in sorted(RECIPES.glob("*.toml")):
            if not args.language or path.stem == args.language:
                recipes[path.stem] = register_recipe(path)
    if args.language and args.language not in PACKAGES:
        parser.error(f"unknown language: {args.language}")
    args.output.mkdir(parents=True, exist_ok=True)
    if args.fetch_sources:
        if not args.language:
            parser.error("--fetch-sources requires --language")
        fetch_sources(args.language, args.registry)
    gpui = args.registry / "gpui-component-0.11.0"
    catalog = {"schema": 1, "packages": []}
    with tempfile.TemporaryDirectory() as directory:
        for ident, (crate, grammars) in PACKAGES.items():
            if args.language and ident != args.language:
                continue
            archive = Path(directory) / f"{ident}.zip" if args.language else args.output / f"{ident}.zip"
            files = package_files(ident, crate, grammars, args.registry, gpui, Path(directory),
                                  args.version, recipes.get(ident))
            with zipfile.ZipFile(archive, "w") as package:
                for name, content in files.items():
                    package.writestr(zipfile.ZipInfo(name), content, compress_type=zipfile.ZIP_DEFLATED)
            if args.language:
                extension_entry(ident, args.version, archive, args.output)
                return
            catalog["packages"].append({
                "id": ident, "version": args.version, "sha256": hashlib.sha256(archive.read_bytes()).hexdigest(),
            })
    (args.output / "catalog.json").write_text(json.dumps(catalog, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
