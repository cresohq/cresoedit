"""Guard the size of the workspace coordinator in rustfmt-formatted sources."""

import re
import tomllib
from pathlib import Path

src = Path(__file__).resolve().parents[1] / "crates/creso-ui/src"
workspace = (src / "workspace.rs").read_text()
body = workspace.split("struct CresoWorkspace {", 1)[1].split("\n}", 1)[0]
fields = len(re.findall(r"^    (?:pub(?:\([^)]*\))? )?\w+:", body, re.M))
impl_files = sum(
    bool(re.search(r"^impl CresoWorkspace\s*\{", path.read_text(), re.M))
    for path in src.rglob("*.rs")
)
for label, count, limit in [
    ("CresoWorkspace fields", fields, 33),
    ("Files implementing CresoWorkspace", impl_files, 86),
]:
    print(f"{label}: {count}/{limit}")
    if not 0 < count <= limit:
        raise SystemExit(f"Unexpected {label} count: {count}")
    if count < limit:
        raise SystemExit(f"Lower the {label} limit to {count}")

# Views talk to the chat logic only through commands and changes (creso-chats-client): it runs in
# the chat manager, which is the app or cresocli started in another way. creso-ui-agents runs it in
# the same process for tests only.
crates = src.parents[1]
LOGIC = "creso-chats"


def dependents(crates: Path) -> dict[str, bool]:
    """The crates whose programs have the chat logic, and whether that is only for tests."""
    found = {}
    for path in sorted(crates.glob("*/Cargo.toml")):
        manifest = tomllib.loads(path.read_text())
        tables = [manifest, *manifest.get("target", {}).values()]
        uses = [
            dependency
            for table in tables
            for kind in ("dependencies", "build-dependencies")
            for name, dependency in table.get(kind, {}).items()
            if LOGIC in (name, isinstance(dependency, dict) and dependency.get("package"))
        ]
        if uses:
            optional = all(isinstance(use, dict) and use.get("optional") for use in uses)
            features = manifest.get("features", {})
            turned_on = {
                feature
                for feature, parts in features.items()
                if any(part.split("/")[0].rstrip("?") in (LOGIC, f"dep:{LOGIC}") for part in parts)
            }
            found[path.parent.name] = optional and turned_on <= {"test-support"}
    return found


users = dependents(crates)
if users != {"creso-app": False, "creso-cli": False, "creso-ui-agents": True}:
    raise SystemExit(
        f"Only creso-app, creso-cli, and the tests of creso-ui-agents may use creso-chats, not {users}. "
        "Read chats from the copy and change them with commands (creso-chats-client)."
    )
print("Programs with the chat logic: the chat manager in creso-app and creso-cli")
