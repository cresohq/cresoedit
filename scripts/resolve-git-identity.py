#!/usr/bin/env python3
"""Resolve the active CresoEdit Git profile identity for this repository.

Prints `name<TAB>email` for the identity bound to the current repo root.
Prefers local `git config` (what the Git profile picker writes). If local
identity is unset, falls back to the binding in CresoEdit's `config.toml`.

Exit codes:
  0 — identity resolved (and optionally applied with --apply)
  1 — no active profile for this repo; select one in CresoEdit first
  2 — usage / environment error
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
from pathlib import Path


def run_git(*args: str, cwd: Path | None = None) -> str | None:
    try:
        completed = subprocess.run(
            ["git", *args],
            cwd=cwd,
            check=False,
            capture_output=True,
            text=True,
        )
    except OSError as err:
        print(f"error: failed to run git: {err}", file=sys.stderr)
        return None
    if completed.returncode != 0:
        return None
    return completed.stdout.strip()


def repo_root() -> Path | None:
    raw = run_git("rev-parse", "--show-toplevel")
    return Path(raw).resolve() if raw else None


def local_identity(root: Path) -> tuple[str, str] | None:
    name = run_git("config", "--local", "--get", "user.name", cwd=root) or ""
    email = run_git("config", "--local", "--get", "user.email", cwd=root) or ""
    name, email = name.strip(), email.strip()
    if name and email:
        return name, email
    return None


def creso_config_path() -> Path:
    override = os.environ.get("CRESO_CONFIG_PATH", "").strip()
    if override:
        return Path(override).expanduser()
    if sys.platform == "darwin":
        base = Path.home() / "Library" / "Application Support"
    elif sys.platform == "win32":
        base = Path(os.environ.get("APPDATA", str(Path.home())))
    else:
        base = Path(os.environ.get("XDG_CONFIG_HOME", str(Path.home() / ".config")))
    return base / "cresoedit" / "config.toml"


def load_toml(path: Path) -> dict:
    try:
        import tomllib
    except ModuleNotFoundError:
        try:
            import tomli as tomllib  # type: ignore[no-redef]
        except ModuleNotFoundError as err:
            raise RuntimeError(
                "Python 3.11+ (tomllib) or the tomli package is required"
            ) from err
    with path.open("rb") as handle:
        return tomllib.load(handle)


def bound_identity(root: Path, config_path: Path) -> tuple[str, str] | None:
    if not config_path.is_file():
        return None
    data = load_toml(config_path)
    bindings = data.get("git_profile_bindings") or {}
    if not isinstance(bindings, dict):
        return None
    root_key = str(root)
    profile_id = bindings.get(root_key)
    if not isinstance(profile_id, str) or not profile_id:
        # Tolerate trailing-slash / symlink differences.
        for key, value in bindings.items():
            if not isinstance(key, str) or not isinstance(value, str):
                continue
            try:
                if Path(key).resolve() == root:
                    profile_id = value
                    break
            except OSError:
                continue
    if not isinstance(profile_id, str) or not profile_id:
        return None
    profiles = data.get("git_profiles") or []
    if not isinstance(profiles, list):
        return None
    for profile in profiles:
        if not isinstance(profile, dict):
            continue
        if profile.get("id") != profile_id:
            continue
        name = str(profile.get("name", "")).strip()
        email = str(profile.get("email", "")).strip()
        if name and email:
            return name, email
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--apply",
        action="store_true",
        help="Write the resolved identity into this repo's local git config",
    )
    args = parser.parse_args()

    root = repo_root()
    if root is None:
        print("error: not inside a git repository", file=sys.stderr)
        return 2

    identity = local_identity(root)
    source = "local-git-config"
    if identity is None:
        try:
            identity = bound_identity(root, creso_config_path())
            source = "cresoedit-profile-binding"
        except RuntimeError as err:
            print(f"error: {err}", file=sys.stderr)
            return 2

    if identity is None:
        print(
            "error: no active Git profile for this repository. "
            "Select one in CresoEdit (Git profile picker), then retry.",
            file=sys.stderr,
        )
        return 1

    name, email = identity
    if args.apply:
        set_name = subprocess.run(
            ["git", "config", "--local", "user.name", name],
            cwd=root,
            check=False,
            capture_output=True,
            text=True,
        )
        set_email = subprocess.run(
            ["git", "config", "--local", "user.email", email],
            cwd=root,
            check=False,
            capture_output=True,
            text=True,
        )
        if set_name.returncode != 0 or set_email.returncode != 0:
            detail = (set_name.stderr or set_email.stderr).strip()
            print(f"error: failed to apply local identity: {detail}", file=sys.stderr)
            return 2

    print(f"{name}\t{email}")
    print(f"# source={source}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
