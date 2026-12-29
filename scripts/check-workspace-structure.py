"""Guard the size of the workspace coordinator in rustfmt-formatted sources."""

import re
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
    ("Files implementing CresoWorkspace", impl_files, 88),
]:
    print(f"{label}: {count}/{limit}")
    if not 0 < count <= limit:
        raise SystemExit(f"Unexpected {label} count: {count}")
    if count < limit:
        raise SystemExit(f"Lower the {label} limit to {count}")

# Views talk to the chat logic only through commands and changes (creso-chats-client). Its state
# is reachable in one crate, which runs the logic inside the editor and passes on only values.
crates = src.parents[1]
NAMES_LOGIC = re.compile(r"^\s*(?:creso-chats\b(?!-)|.*\bpackage\s*=\s*\"creso-chats\")|dependencies\.creso-chats\]", re.M)
dependents = sorted(
    manifest.parent.name
    for manifest in crates.glob("*/Cargo.toml")
    if NAMES_LOGIC.search(manifest.read_text())
)
if dependents != ["creso-ui-agents"]:
    raise SystemExit(
        f"Only creso-ui-agents may depend on creso-chats, not {dependents}. "
        "Read chats from the copy and change them with commands (creso-chats-client)."
    )
exported = {
    name
    for path in (crates / "creso-ui-agents/src").rglob("*.rs")
    for names in re.findall(r"^\s*pub use creso_chats::([^;]+);", path.read_text(), re.M)
    for name in [names.strip()]
}
VALUES = {"agent_registry::TurnActivity", "agent_registry::targets::Offer"}
if exported != VALUES:
    raise SystemExit(f"creso-ui-agents hands out other parts of creso-chats: {exported ^ VALUES}")
print("Crates with access to the chat logic: creso-ui-agents")
