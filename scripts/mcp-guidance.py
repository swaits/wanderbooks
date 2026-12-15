"""Inventory the model's written instructions without opening any books."""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MCP = ROOT / "crates/ledger-mcp"
NAME = re.compile(r"\bbooks\.[a-z0-9_]+\b")
TOOL = re.compile(r'^\s*name\s*=\s*"(books\.[a-z0-9_]+)"', re.M)


def check(condition, reason):
    if not condition:
        raise SystemExit(reason)


def read(path):
    return path.read_text(encoding="utf-8")


def compact(value):
    return len(json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode())


def check_review(names, document):
    rows = re.findall(r"^\| \d+ \| `(books\.[a-z0-9_]+)` \|", document, re.M)
    check(set(rows) == names and len(rows) == len(names),
          f"missing, extra or repeated tool rows: {sorted(names ^ set(rows))}")


def inventory():
    tools = [n for path in (MCP / "src/tools").glob("*.rs")
             for n in TOOL.findall(read(path))]
    names = set(tools)
    table = read(MCP / "src/scopes.rs").split("pub const TABLE:", 1)[1].split("\n];", 1)[0]
    scopes = set(NAME.findall(table))
    check(names and len(names) == len(tools) and names == scopes,
          f"tool declarations and scopes disagree or repeat: {sorted(names ^ scopes)}")
    spec = read(ROOT / "docs/mcp-interface.md")
    missing = names - set(NAME.findall(spec))
    check(not missing, f"missing in the interface spec: {sorted(missing)}")
    for report in ("tool-review", "workflows"):
        check_review(names, read(ROOT / f"docs/mcp-{report}.md"))
    print(f"{len(names)} names in both the scope table and the interface spec")
    for group, source in [("handbook", "handbook.rs"), ("prompts", "tools/prompts.rs")]:
        files = sorted((MCP / group).glob("*.md"))
        source_text = read(MCP / "src" / source)
        registered = re.findall(rf'include_str!\("(?:\.\./)+{group}/([^"]+)"\)', source_text)
        check(sorted(registered) == [p.name for p in files], f"check {group} registration")
        mentioned = set()
        index = []
        total = 0
        print("\nSource | UTF-8 bytes | Distinct tool references\n---|---:|---:")
        for path in files:
            text = read(path)
            refs = set(NAME.findall(text))
            check(refs <= names, f"{path.name}: unknown references {sorted(refs - names)}")
            mentioned.update(refs)
            size = len(text.encode())
            total += size
            print(f"{group}/{path.stem} | {size} | {len(refs)}")
            index.append(dict(id=path.stem, title=text.splitlines()[0].lstrip("#").strip()))
        print(f"**{len(files)} {group}** | **{total}** | **{len(mentioned)}**")
        if group == "handbook":
            print(f"\nSection index array in start: {compact(index)} bytes")
            print("No literal handbook reference:", ", ".join(sorted(names - mentioned)))


if __name__ == "__main__":
    inventory()
