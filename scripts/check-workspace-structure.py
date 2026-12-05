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
    ("CresoWorkspace fields", fields, 34),
    ("Files implementing CresoWorkspace", impl_files, 110),
]:
    print(f"{label}: {count}/{limit}")
    if not 0 < count <= limit:
        raise SystemExit(f"Unexpected {label} count: {count}")
    if count < limit:
        raise SystemExit(f"Lower the {label} limit to {count}")
