#!/usr/bin/env python3
"""Deterministic static & live-wire census of Wanderbooks MCP tools/list.

Captures the actual serialized JSON-RPC `initialize` and `tools/list` wire
payloads from the existing `wanderbooks` CLI over stdio (`wanderbooks mcp`),
cross-checks 100% tool-name coverage against Rust source code and
`docs/mcp-interface.md` to detect drift, computes per-tool and aggregate byte
and projected token counts (UTF-8 bytes / 4 heuristic estimate), flags large
and redundant schemas, compares eager vs. deferred loading, and renders or
regression-checks `docs/mcp-census.md`.

Isolation guarantees (live wire capture):
  - Uses ONLY a fresh disposable temporary directory (`wb-mcp-census-*`) for
    HOME, XDG_* dirs, and `--root`, with a synthetic empty book (`census`) and
    default unnamed company ("a new company").
  - Unsets `DISPLAY` and `WAYLAND_DISPLAY` (no GUI, no live configs, no live
    MCP apps, no live financial data, no TCP/network services).
  - Runs child processes under `prlimit --core=1:1 --` when available.
  - Closes and tears down all spawned processes and temp directories on exit.

Usage:
  scripts/mcp-census.py --bin PATH --write
  scripts/mcp-census.py --bin PATH --check
  scripts/mcp-census.py --wire-json PATH --check
"""

from __future__ import annotations

import argparse
import collections
import dataclasses
import difflib
import hashlib
import json
import math
import os
import pathlib
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from typing import Any

PROTOCOL_VERSION_DEFAULT = "2025-06-18"
KNOBS = "close_after=1000,backoff=50,exe_poll=100,init_wait=5000,queue_wait=30000,backup_quiet=300"
SYNTHETIC_BOOK_ID = "census"
CLIENT_INFO = {"name": "mcp-census", "version": "1.0.0"}

SCOPE_TIERS: tuple[tuple[str, str], ...] = (
    ("read", "read"),
    ("read-write", "read,write"),
    ("read-write-post", "read,write,post"),
    ("full", "read,write,post,admin"),
)

# Deterministic thresholds for per-tool structural flags.
LARGE_TOTAL_BYTES = 6_000
LARGE_INPUT_BYTES = 2_500
LARGE_OUTPUT_BYTES = 4_000
OUTPUT_HEAVY_RATIO = 3.0
OUTPUT_HEAVY_MIN_BYTES = 2_000
DEEP_SCHEMA_THRESHOLD = 6
WIDE_PROPS_THRESHOLD = 12
DESC_NEAR_CAP_CHARS = 650
DESC_BUDGET_CHARS = 700
INTERNAL_REF_RE = re.compile(
    r"\b(?:D-\d+|A-\d+|P\d+[ab]?|BS-[a-z]+-\d+|WB-[a-z]+-\d+|S\d+\.\d+)\b"
)


def compact_json(obj: Any) -> str:
    return json.dumps(obj, separators=(",", ":"), ensure_ascii=False)


def compact_bytes(obj: Any) -> int:
    return len(compact_json(obj).encode("utf-8"))


def est_tokens(byte_count: int) -> int:
    """Deterministic projected token estimate: ceil(UTF-8 bytes / 4)."""
    return math.ceil(byte_count / 4)


def fmt_int(n: int) -> str:
    return f"{n:,}"


def fmt_pct(num: float, denom: float) -> str:
    if denom == 0:
        return "0.0%"
    return f"{(100.0 * num / denom):.1f}%"


def percentile(sorted_vals: list[int], pct: float) -> int:
    if not sorted_vals:
        return 0
    idx = (len(sorted_vals) - 1) * (pct / 100.0)
    lo = math.floor(idx)
    hi = math.ceil(idx)
    if lo == hi:
        return sorted_vals[lo]
    frac = idx - lo
    return round(sorted_vals[lo] * (1.0 - frac) + sorted_vals[hi] * frac)


@dataclasses.dataclass(frozen=True)
class CodeToolRef:
    name: str
    file: str
    tool_line: int
    fn_name: str
    fn_line: int
    router: str
    params_type: str | None
    params_ref: str | None
    out_type: str | None
    out_ref: str | None
    scope_needs: str | None
    scope_line: int | None


def parse_type_definitions(repo_root: pathlib.Path) -> dict[str, list[tuple[str, int]]]:
    defs: dict[str, list[tuple[str, int]]] = {}
    src_root = repo_root / "crates" / "ledger-mcp" / "src"
    for path in sorted(src_root.rglob("*.rs")):
        rel = path.relative_to(repo_root).as_posix()
        for idx, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            m = re.match(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:struct|enum)\s+(\w+)\b", line)
            if m:
                defs.setdefault(m.group(1), []).append((rel, idx))
    return defs


def resolve_type_ref(
    ty: str | None, tool_file: str, defs: dict[str, list[tuple[str, int]]]
) -> str | None:
    if not ty:
        return None
    base = ty.split("::")[-1].strip()
    cands = defs.get(base, [])
    if not cands:
        return None
    # Prefer definition in same file, then types.rs, then first sorted match.
    for rel, ln in cands:
        if rel == tool_file:
            return f"{rel}:{ln}"
    for rel, ln in cands:
        if rel.endswith("/types.rs"):
            return f"{rel}:{ln}"
    rel, ln = cands[0]
    return f"{rel}:{ln}"


def parse_scopes_table(
    repo_root: pathlib.Path,
) -> tuple[dict[str, tuple[str, int]], list[str]]:
    path = repo_root / "crates" / "ledger-mcp" / "src" / "scopes.rs"
    lines = path.read_text(encoding="utf-8").splitlines()
    in_table = False
    entries: dict[str, tuple[str, int]] = {}
    duplicates: list[str] = []
    for idx, line in enumerate(lines, 1):
        if "pub const TABLE:" in line:
            in_table = True
            continue
        if in_table:
            if line.strip().startswith("];"):
                break
            m = re.search(r'\(\s*"(books\.[^"]+)"\s*,\s*(\w+)\s*\)', line)
            if m:
                name, needs = m.group(1), m.group(2)
                if name in entries:
                    duplicates.append(name)
                entries[name] = (needs, idx)
    return entries, duplicates


def scope_shown(needs: str, granted: set[str]) -> bool:
    if needs == "R":
        return "read" in granted
    if needs == "W":
        return "write" in granted
    if needs == "P":
        return "post" in granted
    if needs == "A":
        return "admin" in granted
    if needs in ("C", "PostWhenConfirmed", "K", "PostForApprovalRules"):
        return "write" in granted or "post" in granted
    if needs == "AdminForBackupSettings":
        return "post" in granted or "admin" in granted
    return False


def scope_label(needs: str | None) -> str:
    mapping = {
        "R": "read",
        "W": "write",
        "P": "post",
        "A": "admin",
        "C": "write/post(confirm)",
        "PostWhenConfirmed": "write/post(confirm)",
        "K": "write/post(approval)",
        "PostForApprovalRules": "write/post(approval)",
        "AdminForBackupSettings": "post/admin(backup)",
    }
    return mapping.get(needs or "", needs or "unknown")


def parse_annotations_test_table(repo_root: pathlib.Path) -> tuple[set[str], list[str]]:
    path = repo_root / "crates" / "ledger-mcp" / "src" / "server_tests.rs"
    text = path.read_text(encoding="utf-8")
    m = re.search(r"fn annotations_complete\(\).*?let table:.*?=\s*\[(.*?)\];", text, re.S)
    if not m:
        raise RuntimeError(f"Could not find annotations_complete table in {path}")
    names = re.findall(r'\(\s*"(books\.[^"]+)"\s*,', m.group(1))
    seen: set[str] = set()
    dups: list[str] = []
    for n in names:
        if n in seen:
            dups.append(n)
        seen.add(n)
    return seen, dups


def parse_first_tools(repo_root: pathlib.Path) -> list[str]:
    path = repo_root / "crates" / "ledger-mcp" / "src" / "handbook.rs"
    text = path.read_text(encoding="utf-8")
    m = re.search(r"pub const FIRST_TOOLS:\s*&\[&str\]\s*=\s*&\[(.*?)\];", text, re.S)
    if not m:
        raise RuntimeError(f"Could not find FIRST_TOOLS in {path}")
    return re.findall(r'"(books\.[^"]+)"', m.group(1))


def parse_reads_that_seal(repo_root: pathlib.Path) -> list[str]:
    path = repo_root / "crates" / "ledger-mcp" / "src" / "calls.rs"
    text = path.read_text(encoding="utf-8")
    m = re.search(r"READS_THAT_SEAL:\s*\[&str;\s*\d+\]\s*=\s*\[(.*?)\];", text, re.S)
    if not m:
        raise RuntimeError(f"Could not find READS_THAT_SEAL in {path}")
    return re.findall(r'"(books\.[^"]+)"', m.group(1))


def parse_wired_routers(repo_root: pathlib.Path) -> list[str]:
    path = repo_root / "crates" / "ledger-mcp" / "src" / "server.rs"
    text = path.read_text(encoding="utf-8")
    m = re.search(r"pub\(crate\)\s+fn\s+tool_router\(\).*?\{(.*?)\}", text, re.S)
    if not m:
        raise RuntimeError(f"Could not find tool_router() in {path}")
    return re.findall(r"Self::(\w+_router)\(\)", m.group(1))


def parse_documented_tools(repo_root: pathlib.Path) -> set[str]:
    """Exact port of `documented_tools` in `crates/ledger-mcp/src/server_tests.rs`."""
    path = repo_root / "docs" / "mcp-interface.md"
    doc = path.read_text(encoding="utf-8")

    def name_at(s: str) -> tuple[str, str] | None:
        if not s.startswith("`books."):
            return None
        rest = s[len("`books.") :]
        m = re.match(r"[a-z0-9_]+", rest)
        if not m:
            return None
        name = m.group(0)
        if len(rest) <= len(name):
            return None
        return (f"books.{name}", rest[len(name)])

    out: set[str] = set()
    for line in doc.splitlines():
        t = line.lstrip()
        if t.startswith("- "):
            t = t[2:]
        r = name_at(t)
        if r and r[1] in ("`", " "):
            out.add(r[0])
        start = 0
        while True:
            idx = line.find("`books.", start)
            if idx == -1:
                break
            r = name_at(line[idx:])
            if r and r[1] == " " and line[idx + 1 + len(r[0]) :].startswith(" {"):
                out.add(r[0])
            start = idx + 1
    return out


def parse_code_tools(
    repo_root: pathlib.Path,
) -> tuple[dict[str, CodeToolRef], list[str], dict[str, str]]:
    defs = parse_type_definitions(repo_root)
    scopes_table, _ = parse_scopes_table(repo_root)
    tools_dir = repo_root / "crates" / "ledger-mcp" / "src" / "tools"
    refs: dict[str, CodeToolRef] = {}
    duplicates: list[str] = []
    file_routers: dict[str, str] = {}

    for path in sorted(tools_dir.glob("*.rs")):
        rel = path.relative_to(repo_root).as_posix()
        lines = path.read_text(encoding="utf-8").splitlines()
        current_router = path.stem + "_router"
        for idx, line in enumerate(lines):
            mr = re.search(r"#\[tool_router\(\s*router\s*=\s*(\w+)", line)
            if mr:
                current_router = mr.group(1)
                file_routers[current_router] = rel
            if not re.match(r"^\s*#\[tool\(", line):
                continue
            depth = 0
            j = idx
            while j < len(lines):
                s = lines[j]
                depth += s.count("(") - s.count(")")
                if depth <= 0 and ")]" in s:
                    break
                j += 1
            block = "\n".join(lines[idx : j + 1])
            m_name = re.search(r'name\s*=\s*"([^"]+)"', block)
            if not m_name:
                raise RuntimeError(f"#[tool(...)] without name at {rel}:{idx + 1}")
            name = m_name.group(1)

            fn_line = idx + 1
            fn_sig = ""
            for k in range(j + 1, min(j + 20, len(lines))):
                if re.search(r"\bfn\s+\w+", lines[k]):
                    fn_line = k + 1
                    sig_parts: list[str] = []
                    for m in range(k, min(k + 16, len(lines))):
                        sig_parts.append(lines[m].strip())
                        if "{" in lines[m]:
                            break
                    fn_sig = " ".join(sig_parts).split("{", 1)[0]
                    break
            m_fn = re.search(r"\bfn\s+(\w+)", fn_sig)
            fn_name = m_fn.group(1) if m_fn else "unknown"
            m_params = re.search(r"Parameters<([^>]+)>", fn_sig)
            m_out = re.search(r"Result<\s*Json<([^>]+)>", fn_sig)
            params_type = m_params.group(1).strip() if m_params else None
            out_type = m_out.group(1).strip() if m_out else None
            scope_needs, scope_line = scopes_table.get(name, (None, None))

            if name in refs:
                duplicates.append(name)
            refs[name] = CodeToolRef(
                name=name,
                file=rel,
                tool_line=idx + 1,
                fn_name=fn_name,
                fn_line=fn_line,
                router=current_router,
                params_type=params_type,
                params_ref=resolve_type_ref(params_type, rel, defs),
                out_type=out_type,
                out_ref=resolve_type_ref(out_type, rel, defs),
                scope_needs=scope_needs,
                scope_line=scope_line,
            )

    return refs, duplicates, file_routers


def find_wanderbooks_bin(repo_root: pathlib.Path, explicit: str | None) -> pathlib.Path:
    candidates: list[pathlib.Path] = []
    if explicit:
        candidates.append(pathlib.Path(explicit))
    elif os.environ.get("WANDERBOOKS_BIN"):
        candidates.append(pathlib.Path(os.environ["WANDERBOOKS_BIN"]))
    else:
        candidates.extend(
            [
                repo_root / "target" / "debug" / "wanderbooks",
                repo_root / "target" / "release" / "wanderbooks",
            ]
        )
    for c in candidates:
        if c.is_file() and os.access(c, os.X_OK):
            return c.resolve()
    searched = ", ".join(str(c) for c in candidates)
    raise FileNotFoundError(
        f"No executable `wanderbooks` binary found (checked: {searched}). "
        "Build with `prlimit --core=1:1 -- rustup run 1.100.1 cargo build -p ledger-cli "
        "--no-default-features --bin wanderbooks` and pass `--bin PATH`, or pass `--wire-json PATH`."
    )


def wrap_prlimit(cmd: list[str]) -> list[str]:
    prlimit = shutil.which("prlimit")
    if prlimit:
        return [prlimit, "--core=1:1", "--", *cmd]
    return cmd


def capture_live_wire(
    binary: pathlib.Path,
    protocol_version: str = PROTOCOL_VERSION_DEFAULT,
    capture_scopes: bool = True,
) -> dict[str, Any]:
    """Spin up an isolated disposable Wanderbooks root and capture wire MCP payloads."""
    tmp = tempfile.mkdtemp(prefix="wb-mcp-census-")
    home = os.path.join(tmp, "home")
    root = os.path.join(tmp, "root")
    os.makedirs(home, exist_ok=True)
    # Minimal isolated environment: no DISPLAY, no WAYLAND_DISPLAY, no live HOME/XDG.
    env = {
        "PATH": "/usr/bin:/bin",
        "HOME": home,
        "XDG_CONFIG_HOME": os.path.join(home, ".config"),
        "XDG_DATA_HOME": os.path.join(home, ".local", "share"),
        "XDG_CACHE_HOME": os.path.join(home, ".cache"),
        "XDG_STATE_HOME": os.path.join(home, ".local", "state"),
    }
    serve_proc: subprocess.Popen[str] | None = None
    active_mcp: subprocess.Popen[str] | None = None

    def run_wb(*args: str, timeout: int = 30) -> subprocess.CompletedProcess[str]:
        res = subprocess.run(
            wrap_prlimit([str(binary), *args]),
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        if res.returncode != 0:
            raise RuntimeError(
                f"wanderbooks {' '.join(args)} failed (exit {res.returncode}): "
                f"stdout={res.stdout!r} stderr={res.stderr!r}"
            )
        return res

    try:
        run_wb("setup", "--home", home, "--root", root)
        run_wb("books", "create", SYNTHETIC_BOOK_ID, "--root", root, "--test-knobs", KNOBS)

        tiers = SCOPE_TIERS if capture_scopes else (SCOPE_TIERS[-1],)
        for token_name, scopes_csv in tiers:
            run_wb(
                "token",
                "create",
                "--book",
                SYNTHETIC_BOOK_ID,
                "--name",
                token_name,
                "--scopes",
                scopes_csv,
                "--replace",
                "--root",
                root,
                "--test-knobs",
                KNOBS,
            )

        serve_proc = subprocess.Popen(
            wrap_prlimit([str(binary), "serve", "--root", root, "--test-knobs", KNOBS]),
            env=env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        ready = False
        deadline = time.monotonic() + 30.0
        assert serve_proc.stdout is not None
        while time.monotonic() < deadline:
            line = serve_proc.stdout.readline()
            if not line:
                break
            if "The books are open" in line:
                ready = True
                break
        if not ready:
            stderr = serve_proc.stderr.read() if serve_proc.stderr else ""
            raise RuntimeError(f"`wanderbooks serve` did not become ready: stderr={stderr!r}")

        scope_captures: dict[str, Any] = {}
        full_init: dict[str, Any] | None = None
        full_init_raw_bytes = 0
        full_tools_list: dict[str, Any] | None = None
        full_tools_raw_bytes = 0

        for token_name, scopes_csv in tiers:
            active_mcp = subprocess.Popen(
                wrap_prlimit(
                    [
                        str(binary),
                        "mcp",
                        "--book",
                        SYNTHETIC_BOOK_ID,
                        "--token",
                        token_name,
                        "--root",
                        root,
                        "--test-knobs",
                        KNOBS,
                    ]
                ),
                env=env,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            assert active_mcp.stdin is not None and active_mcp.stdout is not None

            def send(msg: dict[str, Any]) -> None:
                assert active_mcp is not None and active_mcp.stdin is not None
                active_mcp.stdin.write(compact_json(msg) + "\n")
                active_mcp.stdin.flush()

            send(
                {
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "initialize",
                    "params": {
                        "protocolVersion": protocol_version,
                        "capabilities": {},
                        "clientInfo": CLIENT_INFO,
                    },
                }
            )
            init_line = active_mcp.stdout.readline()
            if not init_line:
                stderr = active_mcp.stderr.read() if active_mcp.stderr else ""
                raise RuntimeError(f"Empty initialize response for token {token_name}: {stderr!r}")
            init_obj = json.loads(init_line)
            if "error" in init_obj:
                raise RuntimeError(f"initialize error for token {token_name}: {init_obj}")

            send({"jsonrpc": "2.0", "method": "notifications/initialized"})
            send({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
            tools_line = active_mcp.stdout.readline()
            if not tools_line:
                stderr = active_mcp.stderr.read() if active_mcp.stderr else ""
                raise RuntimeError(f"Empty tools/list response for token {token_name}: {stderr!r}")
            tools_obj = json.loads(tools_line)
            if "error" in tools_obj:
                raise RuntimeError(f"tools/list error for token {token_name}: {tools_obj}")

            active_mcp.stdin.close()
            try:
                active_mcp.wait(timeout=5)
            except subprocess.TimeoutExpired:
                active_mcp.kill()
                active_mcp.wait()
            active_mcp = None

            tools_raw = tools_line.rstrip("\r\n").encode("utf-8")
            init_raw = init_line.rstrip("\r\n").encode("utf-8")
            tools_arr = tools_obj["result"]["tools"]
            scope_captures[token_name] = {
                "scopes": scopes_csv.split(","),
                "tool_count": len(tools_arr),
                "tool_names": [t["name"] for t in tools_arr],
                "wire_bytes": len(tools_raw),
                "tools_sum_bytes": sum(compact_bytes(t) for t in tools_arr),
            }
            if token_name == "full":
                full_init = init_obj
                full_init_raw_bytes = len(init_raw)
                full_tools_list = tools_obj
                full_tools_raw_bytes = len(tools_raw)

        assert full_init is not None and full_tools_list is not None
        return {
            "protocol_version_requested": protocol_version,
            "initialize": full_init,
            "initialize_raw_bytes": full_init_raw_bytes,
            "tools_list": full_tools_list,
            "tools_list_raw_bytes": full_tools_raw_bytes,
            "scope_tiers": scope_captures,
        }
    finally:
        if active_mcp is not None:
            try:
                if active_mcp.stdin:
                    active_mcp.stdin.close()
                active_mcp.wait(timeout=3)
            except Exception:
                active_mcp.kill()
                active_mcp.wait()
        try:
            subprocess.run(
                wrap_prlimit([str(binary), "close", "--root", root, "--test-knobs", KNOBS]),
                env=env,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                timeout=10,
            )
        except Exception:
            pass
        if serve_proc is not None:
            try:
                serve_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                serve_proc.terminate()
                try:
                    serve_proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    serve_proc.kill()
                    serve_proc.wait()
        shutil.rmtree(tmp, ignore_errors=True)


def schema_depth(node: Any, depth: int = 0) -> int:
    if isinstance(node, dict):
        if not node:
            return depth
        return max(schema_depth(v, depth + 1) for v in node.values())
    if isinstance(node, list):
        if not node:
            return depth
        return max(schema_depth(v, depth + 1) for v in node)
    return depth


def scan_schema_stats(node: Any) -> dict[str, int]:
    stats = {
        "default_null_count": 0,
        "default_null_bytes": 0,
        "format_min_count": 0,
        "format_min_bytes": 0,
        "newline_desc_count": 0,
        "newline_escape_bytes": 0,
        "internal_ref_hits": 0,
    }

    def walk(x: Any) -> None:
        if isinstance(x, dict):
            if "default" in x and x["default"] is None:
                stats["default_null_count"] += 1
                stats["default_null_bytes"] += len('"default":null,')
            if "format" in x and "minimum" in x:
                stats["format_min_count"] += 1
                fmt_part = compact_json({"format": x["format"]})[1:-1]
                min_part = compact_json({"minimum": x["minimum"]})[1:-1]
                stats["format_min_bytes"] += len(fmt_part) + len(min_part) + 2
            desc = x.get("description")
            if isinstance(desc, str):
                if "\n" in desc:
                    stats["newline_desc_count"] += 1
                    stats["newline_escape_bytes"] += desc.count("\n") * 2
                hits = INTERNAL_REF_RE.findall(desc)
                if hits:
                    stats["internal_ref_hits"] += len(hits)
            for v in x.values():
                walk(v)
        elif isinstance(x, list):
            for v in x:
                walk(v)

    walk(node)
    return stats


def collect_internal_refs(node: Any, counter: collections.Counter[str]) -> None:
    if isinstance(node, str):
        for hit in INTERNAL_REF_RE.findall(node):
            counter[hit] += 1
    elif isinstance(node, dict):
        for v in node.values():
            collect_internal_refs(v, counter)
    elif isinstance(node, list):
        for v in node:
            collect_internal_refs(v, counter)


def annotation_code(ann: dict[str, Any] | None) -> str:
    if not ann:
        return "none"
    ro = ann.get("readOnlyHint")
    dest = ann.get("destructiveHint")
    idem = ann.get("idempotentHint")
    ow = ann.get("openWorldHint")
    if ro is True:
        code = "R"
    elif dest is True and idem is True:
        code = "DI"
    elif dest is True:
        code = "D"
    elif idem is True:
        code = "WI"
    elif ro is False:
        code = "W"
    else:
        code = "?"
    if ow is True:
        code += "+OW"
    return code


def analyze(repo_root: pathlib.Path, wire: dict[str, Any]) -> dict[str, Any]:
    tools: list[dict[str, Any]] = wire["tools_list"]["result"]["tools"]
    init_res: dict[str, Any] = wire["initialize"]["result"]

    code_refs, code_dups, file_routers = parse_code_tools(repo_root)
    scopes_table, scopes_dups = parse_scopes_table(repo_root)
    ann_table, ann_dups = parse_annotations_test_table(repo_root)
    doc_tools = parse_documented_tools(repo_root)
    wired_routers = parse_wired_routers(repo_root)
    first_tools = set(parse_first_tools(repo_root))
    reads_that_seal = set(parse_reads_that_seal(repo_root))

    wire_names_list = [t["name"] for t in tools]
    wire_name_counts = collections.Counter(wire_names_list)
    wire_dups = sorted(n for n, c in wire_name_counts.items() if c > 1)
    wire_set = set(wire_names_list)
    code_set = set(code_refs.keys())
    scopes_set = set(scopes_table.keys())

    # Drift checks: every mismatch is recorded explicitly.
    drift_errors: list[str] = []
    if wire_dups:
        drift_errors.append(f"Duplicate tool names on wire: {wire_dups}")
    if code_dups:
        drift_errors.append(f"Duplicate #[tool] names in tools/*.rs: {sorted(set(code_dups))}")
    if scopes_dups:
        drift_errors.append(f"Duplicate names in scopes.rs TABLE: {sorted(set(scopes_dups))}")
    if ann_dups:
        drift_errors.append(
            f"Duplicate names in server_tests.rs annotations_complete: {sorted(set(ann_dups))}"
        )

    def diff_sets(label_a: str, set_a: set[str], label_b: str, set_b: set[str]) -> None:
        only_a = sorted(set_a - set_b)
        only_b = sorted(set_b - set_a)
        if only_a:
            drift_errors.append(f"In {label_a} but missing from {label_b} ({len(only_a)}): {only_a}")
        if only_b:
            drift_errors.append(f"In {label_b} but missing from {label_a} ({len(only_b)}): {only_b}")

    diff_sets("wire tools/list", wire_set, "#[tool] code", code_set)
    diff_sets("wire tools/list", wire_set, "scopes.rs TABLE", scopes_set)
    diff_sets("wire tools/list", wire_set, "server_tests.rs annotations_complete", ann_table)
    diff_sets("wire tools/list", wire_set, "docs/mcp-interface.md", doc_tools)
    diff_sets("server.rs tool_router()", set(wired_routers), "tools/*.rs #[tool_router]", set(file_routers.keys()))

    # Verify scope-filtered wire responses against scopes.rs::shown() when captured.
    scope_tiers = wire.get("scope_tiers", {})
    for tier_name, tier_info in sorted(scope_tiers.items()):
        granted = set(tier_info["scopes"])
        expected = {n for n, (needs, _) in scopes_table.items() if scope_shown(needs, granted)}
        actual = set(tier_info["tool_names"])
        diff_sets(
            f"wire scope tier `{tier_name}` ({','.join(tier_info['scopes'])})",
            actual,
            f"scopes.rs::shown({','.join(tier_info['scopes'])})",
            expected,
        )

    # Verify 100% implementation reference resolution for every wire tool.
    missing_refs: list[str] = []
    for name in sorted(wire_set):
        ref = code_refs.get(name)
        if ref is None:
            missing_refs.append(f"{name}: no #[tool] definition")
            continue
        if ref.out_ref is None:
            missing_refs.append(f"{name}: output type {ref.out_type!r} not resolved")
        if ref.params_type is not None and ref.params_ref is None:
            missing_refs.append(f"{name}: params type {ref.params_type!r} not resolved")
        if ref.scope_line is None:
            missing_refs.append(f"{name}: missing scopes.rs row")
    if missing_refs:
        drift_errors.append(f"Unresolved implementation refs ({len(missing_refs)}): {missing_refs}")

    # Pre-pass: duplicate schemas, duplicate $defs, duplicate property descriptions.
    in_schema_groups: dict[str, list[str]] = collections.defaultdict(list)
    out_schema_groups: dict[str, list[str]] = collections.defaultdict(list)
    defs_occurrences: dict[tuple[str, str], list[str]] = collections.defaultdict(list)
    defs_entry_bytes: dict[tuple[str, str], int] = {}
    prop_desc_occurrences: dict[tuple[str, str], list[str]] = collections.defaultdict(list)

    for t in tools:
        name = t["name"]
        in_s = t.get("inputSchema")
        out_s = t.get("outputSchema")
        if in_s is not None:
            in_schema_groups[compact_json(in_s)].append(name)
        if out_s is not None:
            out_schema_groups[compact_json(out_s)].append(name)
        for which in ("inputSchema", "outputSchema"):
            sc = t.get(which)
            if not isinstance(sc, dict):
                continue
            for dk, dv in sc.get("$defs", {}).items():
                key = (dk, compact_json(dv))
                defs_occurrences[key].append(f"{name}:{which}")
                defs_entry_bytes[key] = compact_bytes({dk: dv}) - 2
            for pk, pv in sc.get("properties", {}).items():
                if isinstance(pv, dict) and isinstance(pv.get("description"), str):
                    prop_desc_occurrences[(pk, pv["description"])].append(f"{name}:{which}")

    dup_input_tools: set[str] = set()
    dup_input_groups: list[dict[str, Any]] = []
    for sc_str, names in sorted(in_schema_groups.items(), key=lambda kv: (-len(kv[0].encode("utf-8")) * len(kv[1]), sorted(kv[1]))):
        sz = len(sc_str.encode("utf-8"))
        if len(names) >= 2 and sz > 50:
            s_names = sorted(names)
            dup_input_tools.update(s_names)
            dup_input_groups.append(
                {
                    "bytes_each": sz,
                    "count": len(s_names),
                    "total_bytes": sz * len(s_names),
                    "redundant_bytes": sz * (len(s_names) - 1),
                    "tools": s_names,
                }
            )

    dup_output_tools: set[str] = set()
    dup_output_groups: list[dict[str, Any]] = []
    for sc_str, names in sorted(out_schema_groups.items(), key=lambda kv: (-len(kv[0].encode("utf-8")) * len(kv[1]), sorted(kv[1]))):
        sz = len(sc_str.encode("utf-8"))
        if len(names) >= 2:
            s_names = sorted(names)
            dup_output_tools.update(s_names)
            dup_output_groups.append(
                {
                    "bytes_each": sz,
                    "count": len(s_names),
                    "total_bytes": sz * len(s_names),
                    "redundant_bytes": sz * (len(s_names) - 1),
                    "tools": s_names,
                }
            )

    dup_defs_list: list[dict[str, Any]] = []
    dup_defs_tools: set[str] = set()
    for (dk, _sig), occs in defs_occurrences.items():
        if len(occs) >= 2:
            sz = defs_entry_bytes[(dk, _sig)]
            tool_names_only = sorted({o.split(":", 1)[0] for o in occs})
            dup_defs_tools.update(tool_names_only)
            dup_defs_list.append(
                {
                    "def_name": dk,
                    "occurrences": len(occs),
                    "tool_count": len(tool_names_only),
                    "bytes_each": sz,
                    "total_bytes": sz * len(occs),
                    "redundant_bytes": sz * (len(occs) - 1),
                    "tools": tool_names_only,
                }
            )
    dup_defs_list.sort(key=lambda d: (-d["redundant_bytes"], -d["total_bytes"], d["def_name"]))

    dup_prop_descs: list[dict[str, Any]] = []
    for (pk, desc), occs in prop_desc_occurrences.items():
        if len(occs) >= 3:
            b = len(desc.encode("utf-8"))
            dup_prop_descs.append(
                {
                    "property": pk,
                    "occurrences": len(occs),
                    "bytes_each": b,
                    "total_bytes": b * len(occs),
                    "redundant_bytes": b * (len(occs) - 1),
                    "sample": " ".join(desc.split())[:72],
                }
            )
    dup_prop_descs.sort(key=lambda d: (-d["redundant_bytes"], d["property"]))

    # Per-tool detailed census.
    field_totals = collections.Counter()
    schema_uri_count = 0
    schema_uri_bytes = 0
    req_key_count = 0
    req_key_total_bytes = 0
    req_key_desc_bytes = 0
    global_schema_stats = collections.Counter()
    internal_ref_counter: collections.Counter[str] = collections.Counter()
    internal_ref_tools: set[str] = set()
    per_tool: list[dict[str, Any]] = []

    for t in tools:
        name = t["name"]
        ref = code_refs.get(name)
        desc_str = t.get("description") or ""
        desc_utf8_bytes = len(desc_str.encode("utf-8"))
        desc_chars = len(desc_str)
        desc_json_bytes = compact_bytes(desc_str) if "description" in t else 0
        title_json_bytes = compact_bytes(t["title"]) if "title" in t else 0
        name_json_bytes = compact_bytes(name)
        in_schema = t.get("inputSchema") or {}
        out_schema = t.get("outputSchema")
        ann = t.get("annotations")
        meta = t.get("_meta")

        in_bytes = compact_bytes(in_schema)
        out_bytes = compact_bytes(out_schema) if out_schema is not None else 0
        ann_bytes = compact_bytes(ann) if ann is not None else 0
        meta_bytes = compact_bytes(meta) if meta is not None else 0
        total_bytes = compact_bytes(t)
        framing_bytes = (
            total_bytes
            - desc_json_bytes
            - title_json_bytes
            - name_json_bytes
            - in_bytes
            - out_bytes
            - ann_bytes
            - meta_bytes
        )

        field_totals["total_bytes"] += total_bytes
        field_totals["outputSchema"] += out_bytes
        field_totals["inputSchema"] += in_bytes
        field_totals["description_json"] += desc_json_bytes
        field_totals["description_utf8"] += desc_utf8_bytes
        field_totals["annotations"] += ann_bytes
        field_totals["_meta"] += meta_bytes
        field_totals["title"] += title_json_bytes
        field_totals["name"] += name_json_bytes
        field_totals["framing"] += framing_bytes

        in_props = in_schema.get("properties", {}) if isinstance(in_schema, dict) else {}
        in_req = in_schema.get("required", []) if isinstance(in_schema, dict) else []
        in_defs = in_schema.get("$defs", {}) if isinstance(in_schema, dict) else {}
        out_props = out_schema.get("properties", {}) if isinstance(out_schema, dict) else {}
        out_req = out_schema.get("required", []) if isinstance(out_schema, dict) else []
        out_defs = out_schema.get("$defs", {}) if isinstance(out_schema, dict) else {}

        in_depth = schema_depth(in_schema)
        out_depth = schema_depth(out_schema) if out_schema is not None else 0
        max_depth = max(in_depth, out_depth)

        has_req_key = isinstance(in_props, dict) and "request_key" in in_props
        req_key_b = 0
        if has_req_key:
            req_key_count += 1
            rk_val = in_props["request_key"]
            req_key_b = compact_bytes({"request_key": rk_val}) - 2
            # Also account for ,"request_key" in required array
            if "request_key" in in_req:
                req_key_b += len(',"request_key"')
            req_key_total_bytes += req_key_b
            if isinstance(rk_val, dict) and isinstance(rk_val.get("description"), str):
                req_key_desc_bytes += len(rk_val["description"].encode("utf-8"))

        for sc in (in_schema, out_schema):
            if isinstance(sc, dict):
                if "$schema" in sc:
                    schema_uri_count += 1
                    schema_uri_bytes += len(compact_json({"$schema": sc["$schema"]})[1:-1]) + 1
                st = scan_schema_stats(sc)
                global_schema_stats.update(st)

        tool_ref_counter: collections.Counter[str] = collections.Counter()
        collect_internal_refs(t, tool_ref_counter)
        if tool_ref_counter:
            internal_ref_tools.add(name)
            internal_ref_counter.update(tool_ref_counter)

        always_load = isinstance(meta, dict) and meta.get("anthropic/alwaysLoad") is True
        ann_cls = annotation_code(ann)

        flags: list[str] = []
        if always_load:
            flags.append("ALWAYS_LOAD")
        if name in first_tools:
            flags.append("FIRST_TOOL")
        if total_bytes >= LARGE_TOTAL_BYTES:
            flags.append("LARGE_TOTAL")
        if in_bytes >= LARGE_INPUT_BYTES:
            flags.append("LARGE_INPUT")
        if out_bytes >= LARGE_OUTPUT_BYTES:
            flags.append("LARGE_OUTPUT")
        if out_bytes >= OUTPUT_HEAVY_MIN_BYTES and out_bytes >= OUTPUT_HEAVY_RATIO * max(in_bytes, 1):
            flags.append("OUTPUT_HEAVY")
        if name in dup_output_tools:
            flags.append("DUP_OUTPUT")
        if name in dup_input_tools:
            flags.append("DUP_INPUT")
        if name in dup_defs_tools:
            flags.append("DUP_DEFS")
        if has_req_key:
            flags.append("REQ_KEY")
        if max_depth >= DEEP_SCHEMA_THRESHOLD:
            flags.append("DEEP_SCHEMA")
        if len(in_props) >= WIDE_PROPS_THRESHOLD or len(out_props) >= WIDE_PROPS_THRESHOLD:
            flags.append("WIDE_SCHEMA")
        if desc_chars >= DESC_NEAR_CAP_CHARS:
            flags.append("DESC_NEAR_CAP")
        if tool_ref_counter:
            flags.append("INTERNAL_REF")
        if name in reads_that_seal:
            flags.append("SEAL_READ")

        per_tool.append(
            {
                "name": name,
                "title": t.get("title", ""),
                "router": ref.router if ref else "unknown",
                "file": ref.file if ref else "unknown",
                "tool_line": ref.tool_line if ref else 0,
                "fn_name": ref.fn_name if ref else "unknown",
                "fn_line": ref.fn_line if ref else 0,
                "params_type": ref.params_type if ref else None,
                "params_ref": ref.params_ref if ref else None,
                "out_type": ref.out_type if ref else None,
                "out_ref": ref.out_ref if ref else None,
                "scope_needs": ref.scope_needs if ref else None,
                "scope_label": scope_label(ref.scope_needs if ref else None),
                "ann_code": ann_cls,
                "annotations": ann or {},
                "meta": meta or {},
                "always_load": always_load,
                "first_tool": name in first_tools,
                "desc_chars": desc_chars,
                "desc_bytes": desc_utf8_bytes,
                "desc_json_bytes": desc_json_bytes,
                "desc_tokens": est_tokens(desc_utf8_bytes),
                "in_bytes": in_bytes,
                "in_tokens": est_tokens(in_bytes),
                "in_props": len(in_props),
                "in_req": len(in_req),
                "in_defs": len(in_defs),
                "in_depth": in_depth,
                "out_bytes": out_bytes,
                "out_tokens": est_tokens(out_bytes),
                "out_props": len(out_props),
                "out_req": len(out_req),
                "out_defs": len(out_defs),
                "out_depth": out_depth,
                "out_in_ratio": round(out_bytes / max(in_bytes, 1), 2),
                "ann_bytes": ann_bytes,
                "meta_bytes": meta_bytes,
                "title_bytes": title_json_bytes,
                "name_bytes": name_json_bytes,
                "framing_bytes": framing_bytes,
                "total_bytes": total_bytes,
                "total_tokens": est_tokens(total_bytes),
                "req_key_bytes": req_key_b,
                "has_req_key": has_req_key,
                "internal_refs": dict(sorted(tool_ref_counter.items())),
                "flags": flags,
            }
        )

    # Sort deterministically by total_bytes descending, then tool name ascending.
    ranked = sorted(per_tool, key=lambda r: (-r["total_bytes"], r["name"]))
    for rank, row in enumerate(ranked, 1):
        row["rank"] = rank

    # Group breakdowns: by router, annotation class, scope class.
    by_router: dict[str, list[dict[str, Any]]] = collections.defaultdict(list)
    by_ann: dict[str, list[dict[str, Any]]] = collections.defaultdict(list)
    by_scope: dict[str, list[dict[str, Any]]] = collections.defaultdict(list)
    flag_counts: collections.Counter[str] = collections.Counter()
    for r in ranked:
        by_router[r["router"]].append(r)
        by_ann[r["ann_code"]].append(r)
        by_scope[r["scope_label"]].append(r)
        for fl in r["flags"]:
            flag_counts[fl] += 1

    router_rows = []
    for router, rows in by_router.items():
        tot_b = sum(x["total_bytes"] for x in rows)
        in_b = sum(x["in_bytes"] for x in rows)
        out_b = sum(x["out_bytes"] for x in rows)
        desc_b = sum(x["desc_bytes"] for x in rows)
        largest = max(rows, key=lambda x: (x["total_bytes"], x["name"]))
        router_rows.append(
            {
                "router": router,
                "file": rows[0]["file"],
                "count": len(rows),
                "total_bytes": tot_b,
                "total_tokens": est_tokens(tot_b),
                "in_bytes": in_b,
                "out_bytes": out_b,
                "desc_bytes": desc_b,
                "largest_tool": largest["name"],
                "largest_bytes": largest["total_bytes"],
            }
        )
    router_rows.sort(key=lambda x: (-x["total_bytes"], x["router"]))

    # Eager vs deferred comparison.
    always_rows = [r for r in ranked if r["always_load"]]
    deferred_rows = [r for r in ranked if not r["always_load"]]
    always_bytes = sum(r["total_bytes"] for r in always_rows)
    deferred_bytes = sum(r["total_bytes"] for r in deferred_rows)
    total_tools_bytes = field_totals["total_bytes"]

    # Lightweight index estimates for deferred tool-search clients.
    deferred_names_index_bytes = compact_bytes([r["name"] for r in deferred_rows])
    deferred_name_title_index_bytes = compact_bytes(
        [{"name": r["name"], "title": r["title"]} for r in deferred_rows]
    )
    first_tools_rows = [r for r in ranked if r["first_tool"]]
    first_tools_bytes = sum(r["total_bytes"] for r in first_tools_rows)

    totals_sorted = sorted(r["total_bytes"] for r in ranked)
    median_tool_bytes = int(statistics.median(totals_sorted)) if totals_sorted else 0
    mean_tool_bytes = round(statistics.mean(totals_sorted)) if totals_sorted else 0

    instructions_text = init_res.get("instructions") or ""
    instructions_bytes = len(instructions_text.encode("utf-8"))
    wire_tools_canonical = compact_json(wire["tools_list"]).encode("utf-8")
    wire_sha256 = hashlib.sha256(wire_tools_canonical).hexdigest()

    return {
        "protocol_version_requested": wire.get("protocol_version_requested", PROTOCOL_VERSION_DEFAULT),
        "protocol_version_negotiated": init_res.get("protocolVersion", "unknown"),
        "server_info": init_res.get("serverInfo", {}),
        "wire_sha256": wire_sha256,
        "wire_tools_list_bytes": len(wire_tools_canonical),
        "wire_initialize_bytes": compact_bytes(wire["initialize"]),
        "instructions_bytes": instructions_bytes,
        "instructions_chars": len(instructions_text),
        "tool_count": len(ranked),
        "code_tool_count": len(code_set),
        "scopes_tool_count": len(scopes_set),
        "annotations_test_count": len(ann_table),
        "doc_tool_count": len(doc_tools),
        "router_count": len(wired_routers),
        "drift_errors": drift_errors,
        "field_totals": dict(field_totals),
        "distribution": {
            "min": totals_sorted[0] if totals_sorted else 0,
            "p25": percentile(totals_sorted, 25),
            "median": median_tool_bytes,
            "mean": mean_tool_bytes,
            "p75": percentile(totals_sorted, 75),
            "p90": percentile(totals_sorted, 90),
            "p95": percentile(totals_sorted, 95),
            "max": totals_sorted[-1] if totals_sorted else 0,
            "top10_bytes": sum(r["total_bytes"] for r in ranked[:10]),
            "top20_bytes": sum(r["total_bytes"] for r in ranked[:20]),
            "top35_bytes": sum(r["total_bytes"] for r in ranked[:35]),
        },
        "eager_deferred": {
            "always_load_tools": [r["name"] for r in always_rows],
            "always_load_count": len(always_rows),
            "always_load_bytes": always_bytes,
            "always_load_output_bytes": sum(r["out_bytes"] for r in always_rows),
            "always_load_output_defs": sum(r["out_defs"] for r in always_rows),
            "deferred_count": len(deferred_rows),
            "deferred_bytes": deferred_bytes,
            "deferred_names_index_bytes": deferred_names_index_bytes,
            "deferred_name_title_index_bytes": deferred_name_title_index_bytes,
            "first_tools_count": len(first_tools_rows),
            "first_tools_bytes": first_tools_bytes,
            "median_tool_bytes": median_tool_bytes,
            "top5_deferred_bytes": sum(r["total_bytes"] for r in deferred_rows[:5]),
            "top10_deferred_bytes": sum(r["total_bytes"] for r in deferred_rows[:10]),
            "top20_deferred_bytes": sum(r["total_bytes"] for r in deferred_rows[:20]),
        },
        "scope_tiers": scope_tiers,
        "redundancy": {
            "dup_output_groups": dup_output_groups,
            "dup_output_total_bytes": sum(g["total_bytes"] for g in dup_output_groups),
            "dup_output_redundant_bytes": sum(g["redundant_bytes"] for g in dup_output_groups),
            "dup_input_groups": dup_input_groups,
            "dup_input_total_bytes": sum(g["total_bytes"] for g in dup_input_groups),
            "dup_input_redundant_bytes": sum(g["redundant_bytes"] for g in dup_input_groups),
            "dup_defs": dup_defs_list,
            "dup_defs_unique_count": len(dup_defs_list),
            "dup_defs_total_bytes": sum(d["total_bytes"] for d in dup_defs_list),
            "dup_defs_redundant_bytes": sum(d["redundant_bytes"] for d in dup_defs_list),
            "dup_prop_descs": dup_prop_descs,
            "req_key_count": req_key_count,
            "req_key_total_bytes": req_key_total_bytes,
            "req_key_desc_bytes": req_key_desc_bytes,
            "schema_uri_count": schema_uri_count,
            "schema_uri_bytes": schema_uri_bytes,
            "default_null_count": global_schema_stats["default_null_count"],
            "default_null_bytes": global_schema_stats["default_null_bytes"],
            "format_min_count": global_schema_stats["format_min_count"],
            "format_min_bytes": global_schema_stats["format_min_bytes"],
            "newline_desc_count": global_schema_stats["newline_desc_count"],
            "newline_escape_bytes": global_schema_stats["newline_escape_bytes"],
            "internal_ref_tool_count": len(internal_ref_tools),
            "internal_ref_total_hits": sum(internal_ref_counter.values()),
            "internal_ref_top": internal_ref_counter.most_common(15),
        },
        "routers": router_rows,
        "by_ann": {
            k: {
                "count": len(v),
                "total_bytes": sum(x["total_bytes"] for x in v),
            }
            for k, v in sorted(by_ann.items(), key=lambda kv: (-sum(x["total_bytes"] for x in kv[1]), kv[0]))
        },
        "by_scope": {
            k: {
                "count": len(v),
                "total_bytes": sum(x["total_bytes"] for x in v),
            }
            for k, v in sorted(by_scope.items(), key=lambda kv: (-sum(x["total_bytes"] for x in kv[1]), kv[0]))
        },
        "flag_counts": dict(sorted(flag_counts.items(), key=lambda kv: (-kv[1], kv[0]))),
        "tools": ranked,
    }


def render_markdown(report: dict[str, Any]) -> str:
    ft = report["field_totals"]
    tot_tools_b = ft["total_bytes"]
    wire_b = report["wire_tools_list_bytes"]
    init_b = report["wire_initialize_bytes"]
    instr_b = report["instructions_bytes"]
    dist = report["distribution"]
    ed = report["eager_deferred"]
    red = report["redundancy"]
    tools = report["tools"]
    srv = report["server_info"]

    lines: list[str] = []
    w = lines.append

    w("# Wanderbooks MCP `tools/list` Census")
    w("")
    w(
        "Static and live-wire structural census of the actual serialized MCP `tools/list` payload "
        "served by `wanderbooks mcp` over stdio. Generated deterministically by "
        "`scripts/mcp-census.py`."
    )
    w("")
    w("> **Token count caveat:** All projected token counts in this report use the deterministic "
      "heuristic **`ceil(UTF-8 bytes / 4)`** (`UTF-8/4 est.`). This is an estimate for relative "
      "sizing and budget planning, not an exact model-specific BPE tokenizer count.")
    w("")

    # 1. Capture methodology & determinism contract
    w("## 1. Capture Methodology & Provenance")
    w("")
    w("| Parameter | Value |")
    w("|---|---|")
    w(f"| Server | `{srv.get('name', 'wanderbooks')}` `{srv.get('version', 'unknown')}` |")
    w(f"| MCP protocol version | `{report['protocol_version_negotiated']}` (requested `{report['protocol_version_requested']}`) |")
    w("| Transport | Existing `wanderbooks mcp` CLI over stdio JSON-RPC 2.0 (Unix domain sockets only, no TCP/HTTP, no GUI) |")
    w("| Synthetic fixture | Fresh isolated temp `HOME` + `--root`, synthetic empty book `census`, default unnamed company (`\"a new company\"`) |")
    w("| Full-surface token | `read,write,post,admin` (plus live scope-filtered captures for `read`, `read,write`, `read,write,post`) |")
    w(f"| Canonical `tools/list` SHA-256 | `{report['wire_sha256']}` |")
    w("| Regenerate | `scripts/mcp-census.py --bin <wanderbooks> --write` |")
    w("| Regression check | `scripts/mcp-census.py --bin <wanderbooks> --check` |")
    w("")

    # 2. Executive summary & grand totals
    w("## 2. Grand Totals & Payload Breakdown")
    w("")
    w("| Surface Component | Serialized UTF-8 Bytes | Projected Tokens (`UTF-8/4 est.`) | Share of Tool Sum |")
    w("|---|---:|---:|---:|")
    w(f"| Full JSON-RPC `tools/list` wire line ({report['tool_count']} tools) | {fmt_int(wire_b)} | ~{fmt_int(est_tokens(wire_b))} | — |")
    w(f"| Sum of all {report['tool_count']} tool objects | {fmt_int(tot_tools_b)} | ~{fmt_int(est_tokens(tot_tools_b))} | 100.0% |")
    w(f"| `outputSchema` (all {report['tool_count']} tools) | {fmt_int(ft['outputSchema'])} | ~{fmt_int(est_tokens(ft['outputSchema']))} | {fmt_pct(ft['outputSchema'], tot_tools_b)} |")
    w(f"| `inputSchema` (all {report['tool_count']} tools, incl. `request_key`) | {fmt_int(ft['inputSchema'])} | ~{fmt_int(est_tokens(ft['inputSchema']))} | {fmt_pct(ft['inputSchema'], tot_tools_b)} |")
    w(f"| `description` (JSON string; {fmt_int(ft['description_utf8'])} raw UTF-8 B) | {fmt_int(ft['description_json'])} | ~{fmt_int(est_tokens(ft['description_json']))} | {fmt_pct(ft['description_json'], tot_tools_b)} |")
    w(f"| `annotations` (all {report['tool_count']} tools) | {fmt_int(ft['annotations'])} | ~{fmt_int(est_tokens(ft['annotations']))} | {fmt_pct(ft['annotations'], tot_tools_b)} |")
    w(f"| `name` (JSON strings) | {fmt_int(ft['name'])} | ~{fmt_int(est_tokens(ft['name']))} | {fmt_pct(ft['name'], tot_tools_b)} |")
    w(f"| `title` (JSON strings) | {fmt_int(ft['title'])} | ~{fmt_int(est_tokens(ft['title']))} | {fmt_pct(ft['title'], tot_tools_b)} |")
    w(f"| `_meta` ({ed['always_load_count']} tool: `books.start`) | {fmt_int(ft['_meta'])} | ~{fmt_int(est_tokens(ft['_meta']))} | {fmt_pct(ft['_meta'], tot_tools_b)} |")
    w(f"| Tool object JSON keys & punctuation framing | {fmt_int(ft['framing'])} | ~{fmt_int(est_tokens(ft['framing']))} | {fmt_pct(ft['framing'], tot_tools_b)} |")
    w(f"| Companion `initialize` wire response | {fmt_int(init_b)} | ~{fmt_int(est_tokens(init_b))} | — |")
    w(f"| ↳ `initialize.result.instructions` (connect text, {fmt_int(report['instructions_chars'])} chars) | {fmt_int(instr_b)} | ~{fmt_int(est_tokens(instr_b))} | — |")
    w(f"| **Eager session start (`tools/list` + `instructions`)** | **{fmt_int(wire_b + instr_b)}** | **~{fmt_int(est_tokens(wire_b + instr_b))}** | — |")
    w("")

    w("### Per-Tool Size Distribution")
    w("")
    w("| Metric | Bytes | Projected Tokens (`UTF-8/4 est.`) | Notes |")
    w("|---|---:|---:|---|")
    w(f"| Min | {fmt_int(dist['min'])} | ~{fmt_int(est_tokens(dist['min']))} | `{tools[-1]['name']}` |")
    w(f"| P25 | {fmt_int(dist['p25'])} | ~{fmt_int(est_tokens(dist['p25']))} | 25th percentile |")
    w(f"| Median (P50) | {fmt_int(dist['median'])} | ~{fmt_int(est_tokens(dist['median']))} | Typical tool |")
    w(f"| Mean | {fmt_int(dist['mean'])} | ~{fmt_int(est_tokens(dist['mean']))} | Arithmetic mean across {report['tool_count']} tools |")
    w(f"| P75 | {fmt_int(dist['p75'])} | ~{fmt_int(est_tokens(dist['p75']))} | 75th percentile |")
    w(f"| P90 | {fmt_int(dist['p90'])} | ~{fmt_int(est_tokens(dist['p90']))} | 90th percentile |")
    w(f"| P95 | {fmt_int(dist['p95'])} | ~{fmt_int(est_tokens(dist['p95']))} | 95th percentile |")
    w(f"| Max | {fmt_int(dist['max'])} | ~{fmt_int(est_tokens(dist['max']))} | `{tools[0]['name']}` |")
    w(f"| Top 10 tools combined | {fmt_int(dist['top10_bytes'])} | ~{fmt_int(est_tokens(dist['top10_bytes']))} | {fmt_pct(dist['top10_bytes'], tot_tools_b)} of all tool bytes |")
    w(f"| Top 20 tools combined | {fmt_int(dist['top20_bytes'])} | ~{fmt_int(est_tokens(dist['top20_bytes']))} | {fmt_pct(dist['top20_bytes'], tot_tools_b)} of all tool bytes |")
    w(f"| Top 35 tools (top quartile) | {fmt_int(dist['top35_bytes'])} | ~{fmt_int(est_tokens(dist['top35_bytes']))} | {fmt_pct(dist['top35_bytes'], tot_tools_b)} of all tool bytes |")
    w("")

    # 3. Code-vs-wire coverage & drift verification
    w("## 3. Code-vs-Wire Coverage & Drift Check")
    w("")
    w("| Authoritative Source | Count | Match vs. Wire | Status |")
    w("|---|---:|---|---|")
    w(f"| Live stdio wire `tools/list` (`read,write,post,admin`) | {report['tool_count']} | baseline | PASS |")
    w(f"| `#[tool(...)]` definitions in `crates/ledger-mcp/src/tools/*.rs` | {report['code_tool_count']} | {report['code_tool_count']}/{report['tool_count']} (100.0%) | PASS |")
    w(f"| `crates/ledger-mcp/src/server.rs::tool_router()` groups | {report['router_count']} | {report['router_count']}/{report['router_count']} (100.0%) | PASS |")
    w(f"| `crates/ledger-mcp/src/scopes.rs::TABLE` | {report['scopes_tool_count']} | {report['scopes_tool_count']}/{report['tool_count']} (100.0%) | PASS |")
    w(f"| `crates/ledger-mcp/src/server_tests.rs::annotations_complete` | {report['annotations_test_count']} | {report['annotations_test_count']}/{report['tool_count']} (100.0%) | PASS |")
    w(f"| `docs/mcp-interface.md` documented tools | {report['doc_tool_count']} | {report['doc_tool_count']}/{report['tool_count']} (100.0%) | PASS |")
    w("")
    w("**Dynamic `list_tools` transformations observed on the wire (`crates/ledger-mcp/src/server.rs:2129-2165`):**")
    w("")
    w(f"1. **`calls::add_key_to_schema` (`crates/ledger-mcp/src/calls.rs:153-181`):** Injects a required `request_key` property into **{red['req_key_count']} write tools**, adding **{fmt_int(red['req_key_total_bytes'])} B (~{fmt_int(est_tokens(red['req_key_total_bytes']))} est. tokens)** to `inputSchema` ({fmt_pct(red['req_key_total_bytes'], ft['inputSchema'])} of all `inputSchema` bytes). The 3 `calls::READS_THAT_SEAL` tools (`books.vendor_1099`, `books.get_w9`, `books.export_cpa_package`) have `readOnlyHint: false` but take no `request_key`.")
    w("2. **`handbook::first_tools_lead` (`crates/ledger-mcp/src/handbook.rs:49-71`):** Prepends `\"For the books of <name>: call books.start first in every session. \"` (**73 B** on default unnamed company `\"a new company\"`, up to **116 B** on a max-56-char company name) to all **8 `FIRST_TOOLS`** (+584 B on default fixture; up to +928 B with a 56-char name). Because `server_tests.rs::tool_descriptions_fit_700_characters` checks `tool_router().list_all()` *before* this prepend, wire descriptions for `FIRST_TOOLS` carry 73–116 extra characters beyond the static check.")
    w("3. **`scopes::shown` (`crates/ledger-mcp/src/scopes.rs:267-278`):** Filters `tools/list` per caller token scopes (verified live across all 4 scope tiers below).")
    w("")

    # 4. Eager vs Deferred comparison & Scope Matrix
    w("## 4. Eager vs. Deferred Loading & Scope Matrix")
    w("")
    w("Only **`books.start`** sets `_meta: {\"anthropic/alwaysLoad\": true}` (`crates/ledger-mcp/src/tools/kept.rs:878-883`). All other 139 tools are deferrable by MCP clients supporting tool search / deferred loading.")
    w("")
    al_b = ed["always_load_bytes"]
    al_plus_names = al_b + ed["deferred_names_index_bytes"]
    al_plus_titles = al_b + ed["deferred_name_title_index_bytes"]
    med5_b = al_b + 5 * ed["median_tool_bytes"]
    med10_b = al_b + 10 * ed["median_tool_bytes"]
    med20_b = al_b + 20 * ed["median_tool_bytes"]
    top10_def_b = al_b + ed["top10_deferred_bytes"]

    w("| Loading Strategy | Tools Loaded | Serialized Bytes | Projected Tokens (`UTF-8/4 est.`) | Savings vs. Eager (140) |")
    w("|---|---:|---:|---:|---:|")
    w(f"| **Eager (all tools, full scopes)** | {report['tool_count']} | {fmt_int(tot_tools_b)} | ~{fmt_int(est_tokens(tot_tools_b))} | 0.0% (baseline) |")
    w(f"| **Deferred: `alwaysLoad` only (`books.start`)** | {ed['always_load_count']} | {fmt_int(al_b)} | ~{fmt_int(est_tokens(al_b))} | **{fmt_pct(tot_tools_b - al_b, tot_tools_b)}** |")
    w(f"| Deferred: `alwaysLoad` + 139 deferred tool names index | 1 full + 139 names | {fmt_int(al_plus_names)} | ~{fmt_int(est_tokens(al_plus_names))} | {fmt_pct(tot_tools_b - al_plus_names, tot_tools_b)} |")
    w(f"| Deferred: `alwaysLoad` + 139 name+title stubs | 1 full + 139 stubs | {fmt_int(al_plus_titles)} | ~{fmt_int(est_tokens(al_plus_titles))} | {fmt_pct(tot_tools_b - al_plus_titles, tot_tools_b)} |")
    w(f"| Hypothetical eager `FIRST_TOOLS` subset (8 tools) | {ed['first_tools_count']} | {fmt_int(ed['first_tools_bytes'])} | ~{fmt_int(est_tokens(ed['first_tools_bytes']))} | {fmt_pct(tot_tools_b - ed['first_tools_bytes'], tot_tools_b)} |")
    w(f"| Deferred session: `books.start` + 5 median tools | 6 | {fmt_int(med5_b)} | ~{fmt_int(est_tokens(med5_b))} | {fmt_pct(tot_tools_b - med5_b, tot_tools_b)} |")
    w(f"| Deferred session: `books.start` + 10 median tools | 11 | {fmt_int(med10_b)} | ~{fmt_int(est_tokens(med10_b))} | {fmt_pct(tot_tools_b - med10_b, tot_tools_b)} |")
    w(f"| Deferred session: `books.start` + 20 median tools | 21 | {fmt_int(med20_b)} | ~{fmt_int(est_tokens(med20_b))} | {fmt_pct(tot_tools_b - med20_b, tot_tools_b)} |")
    w(f"| Deferred worst-case: `books.start` + 10 largest deferred tools | 11 | {fmt_int(top10_def_b)} | ~{fmt_int(est_tokens(top10_def_b))} | {fmt_pct(tot_tools_b - top10_def_b, tot_tools_b)} |")
    w("")
    w(
        f"> **Deferred-mode bottleneck:** Even under pure `alwaysLoad` deferral, `books.start` alone costs "
        f"**{fmt_int(al_b)} B (~{fmt_int(est_tokens(al_b))} est. tokens)** because it is the **#2 largest tool "
        f"in the server**, and **{fmt_int(ed['always_load_output_bytes'])} B "
        f"({fmt_pct(ed['always_load_output_bytes'], al_b)})** of `books.start` is its `outputSchema` "
        f"(`StartOut`, {ed['always_load_output_defs']} nested `$defs`)."
    )
    w("")

    if report["scope_tiers"]:
        w("### Scope-Filtered `tools/list` on the Live Wire")
        w("")
        w("| Token Tier | Granted Scopes | Visible Tools | Wire `tools/list` Bytes | Projected Tokens (`UTF-8/4 est.`) | Share of Full Surface |")
        w("|---|---|---:|---:|---:|---:|")
        for tier_name, _csv in SCOPE_TIERS:
            ti = report["scope_tiers"].get(tier_name)
            if not ti:
                continue
            wb = ti["wire_bytes"]
            w(
                f"| `{tier_name}` | `{','.join(ti['scopes'])}` | {ti['tool_count']} | "
                f"{fmt_int(wb)} | ~{fmt_int(est_tokens(wb))} | {fmt_pct(wb, wire_b)} |"
            )
        w("")

    # 5. Breakdown by router group, annotation class, and scope policy
    w("## 5. Breakdown by Router Group, Annotations & Scope")
    w("")
    w("### By Router Group (27 Domain Modules)")
    w("")
    w("| Router | Source File | Tools | Total Bytes | Share | Est. Tokens (`UTF-8/4`) | `inputSchema` B | `outputSchema` B | `desc` B | Largest Tool |")
    w("|---|---|---:|---:|---:|---:|---:|---:|---:|---|")
    for rr in report["routers"]:
        w(
            f"| `{rr['router']}` | `{rr['file']}` | {rr['count']} | "
            f"{fmt_int(rr['total_bytes'])} | {fmt_pct(rr['total_bytes'], tot_tools_b)} | "
            f"~{fmt_int(rr['total_tokens'])} | {fmt_int(rr['in_bytes'])} | {fmt_int(rr['out_bytes'])} | "
            f"{fmt_int(rr['desc_bytes'])} | `{rr['largest_tool']}` ({fmt_int(rr['largest_bytes'])} B) |"
        )
    w("")

    w("### By Annotation Class & Scope Policy")
    w("")
    w("| Annotation Class | Meaning | Tools | Total Bytes | Est. Tokens (`UTF-8/4`) | Share |")
    w("|---|---|---:|---:|---:|---:|")
    ann_desc = {
        "R": "Read-only (`readOnlyHint: true`, `openWorldHint: false`)",
        "W": "Additive write (`readOnlyHint: false`, `destructiveHint: false`)",
        "WI": "Idempotent write (`readOnlyHint: false`, `destructiveHint: false`, `idempotentHint: true`)",
        "WI+OW": "Idempotent write + open world (`books.back_up_now` only)",
        "D": "Destructive (`readOnlyHint: false`, `destructiveHint: true`)",
        "DI": "Destructive + idempotent (`readOnlyHint: false`, `destructiveHint: true`, `idempotentHint: true`)",
    }
    for k, v in report["by_ann"].items():
        w(
            f"| `{k}` | {ann_desc.get(k, k)} | {v['count']} | "
            f"{fmt_int(v['total_bytes'])} | ~{fmt_int(est_tokens(v['total_bytes']))} | {fmt_pct(v['total_bytes'], tot_tools_b)} |"
        )
    w("")

    w("| Scope Policy (`scopes::Needs`) | Tools | Total Bytes | Est. Tokens (`UTF-8/4`) | Share |")
    w("|---|---:|---:|---:|---:|")
    for k, v in report["by_scope"].items():
        w(
            f"| `{k}` | {v['count']} | {fmt_int(v['total_bytes'])} | "
            f"~{fmt_int(est_tokens(v['total_bytes']))} | {fmt_pct(v['total_bytes'], tot_tools_b)} |"
        )
    w("")

    # 6. Actionable structural flags & redundancy analysis
    w("## 6. Actionable Structural Flags & Redundancy Findings")
    w("")
    w("### Structural Flag Legend & Counts")
    w("")
    flag_defs = {
        "LARGE_TOTAL": f"Total serialized tool >= {fmt_int(LARGE_TOTAL_BYTES)} B (~{fmt_int(est_tokens(LARGE_TOTAL_BYTES))} est. tokens)",
        "LARGE_INPUT": f"`inputSchema` >= {fmt_int(LARGE_INPUT_BYTES)} B",
        "LARGE_OUTPUT": f"`outputSchema` >= {fmt_int(LARGE_OUTPUT_BYTES)} B",
        "OUTPUT_HEAVY": f"`outputSchema` >= {OUTPUT_HEAVY_RATIO:.0f}x `inputSchema` and >= {fmt_int(OUTPUT_HEAVY_MIN_BYTES)} B",
        "DUP_OUTPUT": "`outputSchema` is byte-for-byte identical to >= 1 other tool",
        "DUP_INPUT": "Non-trivial `inputSchema` (> 50 B) is byte-for-byte identical to >= 1 other tool",
        "DUP_DEFS": "Re-emits >= 1 `$defs` sub-schema verbatim shared with >= 1 other tool",
        "REQ_KEY": "Carries dynamically injected `request_key` property (`calls::add_key_to_schema`)",
        "DEEP_SCHEMA": f"JSON Schema max nesting depth >= {DEEP_SCHEMA_THRESHOLD}",
        "WIDE_SCHEMA": f"Top-level properties >= {WIDE_PROPS_THRESHOLD} on input or output schema",
        "DESC_NEAR_CAP": f"Wire description >= {DESC_NEAR_CAP_CHARS} chars (approaching {DESC_BUDGET_CHARS}-char cap)",
        "INTERNAL_REF": "Wire text/schema contains internal plan/decision/spec IDs (`D-xx`, `A-xx`, `P*`, `BS-*`)",
        "FIRST_TOOL": "Decorated dynamically with `handbook::first_tools_lead` in `list_tools`",
        "ALWAYS_LOAD": "Carries `_meta[\"anthropic/alwaysLoad\"] == true`",
        "SEAL_READ": "In `calls::READS_THAT_SEAL` (`readOnlyHint: false`, no `request_key`)",
    }
    w("| Flag | Trigger Condition | Flagged Tools |")
    w("|---|---|---:|")
    for fl, desc in flag_defs.items():
        w(f"| `{fl}` | {desc} | {report['flag_counts'].get(fl, 0)} |")
    w("")

    w("### Quantified Redundancy & Context-Cost Drivers")
    w("")
    w("| Driver | Occurrences | Measured Bytes | Projected Tokens (`UTF-8/4 est.`) | Share of Tool Sum | Structural Note |")
    w("|---|---:|---:|---:|---:|---|")
    w(
        f"| `outputSchema` payload (all tools) | {report['tool_count']} tools | {fmt_int(ft['outputSchema'])} | "
        f"~{fmt_int(est_tokens(ft['outputSchema']))} | {fmt_pct(ft['outputSchema'], tot_tools_b)} | "
        "Largest single cost; most MCP clients only need `inputSchema` to invoke tools |"
    )
    w(
        f"| Verbatim duplicate `outputSchema` copies | {len(red['dup_output_groups'])} groups | "
        f"{fmt_int(red['dup_output_redundant_bytes'])} redundant ({fmt_int(red['dup_output_total_bytes'])} total) | "
        f"~{fmt_int(est_tokens(red['dup_output_redundant_bytes']))} | "
        f"{fmt_pct(red['dup_output_redundant_bytes'], tot_tools_b)} | "
        "Identical output structs re-serialized across 2–6 tools each |"
    )
    w(
        f"| Duplicated `$defs` sub-schemas across tools | {red['dup_defs_unique_count']} shared defs | "
        f"{fmt_int(red['dup_defs_redundant_bytes'])} redundant ({fmt_int(red['dup_defs_total_bytes'])} total) | "
        f"~{fmt_int(est_tokens(red['dup_defs_redundant_bytes']))} | "
        f"{fmt_pct(red['dup_defs_redundant_bytes'], tot_tools_b)} | "
        "MCP `tools/list` has no cross-tool `$defs` registry |"
    )
    w(
        f"| Dynamic `request_key` injection (`calls.rs`) | {red['req_key_count']} write tools | "
        f"{fmt_int(red['req_key_total_bytes'])} ({fmt_int(red['req_key_desc_bytes'])} desc) | "
        f"~{fmt_int(est_tokens(red['req_key_total_bytes']))} | "
        f"{fmt_pct(red['req_key_total_bytes'], tot_tools_b)} | "
        f"Same 286-byte prose repeated {red['req_key_count']} times "
        f"({fmt_pct(red['req_key_total_bytes'], ft['inputSchema'])} of all `inputSchema` bytes) |"
    )
    w(
        f"| Repeated `\"$schema\"` draft-2020-12 URI | {red['schema_uri_count']} schemas | "
        f"{fmt_int(red['schema_uri_bytes'])} | ~{fmt_int(est_tokens(red['schema_uri_bytes']))} | "
        f"{fmt_pct(red['schema_uri_bytes'], tot_tools_b)} | "
        "Emitted by `schemars` on every non-empty `inputSchema` and `outputSchema` |"
    )
    w(
        f"| `schemars` `format` + `minimum:0` pairs | {red['format_min_count']} fields | "
        f"~{fmt_int(red['format_min_bytes'])} | ~{fmt_int(est_tokens(red['format_min_bytes']))} | "
        f"{fmt_pct(red['format_min_bytes'], tot_tools_b)} | "
        "Unsigned integer boilerplate (`uint64`/`uint32`/`uint`) |"
    )
    w(
        f"| Verbatim duplicate `inputSchema` copies (> 50 B) | {len(red['dup_input_groups'])} groups | "
        f"{fmt_int(red['dup_input_redundant_bytes'])} redundant ({fmt_int(red['dup_input_total_bytes'])} total) | "
        f"~{fmt_int(est_tokens(red['dup_input_redundant_bytes']))} | "
        f"{fmt_pct(red['dup_input_redundant_bytes'], tot_tools_b)} | "
        "Led by `books.pay_bill` / `books.receive_payment` (4,387 B each) |"
    )
    w(
        f"| Explicit `\"default\":null` on optional fields | {red['default_null_count']} fields | "
        f"~{fmt_int(red['default_null_bytes'])} | ~{fmt_int(est_tokens(red['default_null_bytes']))} | "
        f"{fmt_pct(red['default_null_bytes'], tot_tools_b)} | "
        "Redundant alongside nullable type `[\"string\",\"null\"]` + omitted from `required` |"
    )
    w(
        f"| Embedded `\\n` line wraps in schema descriptions | {red['newline_desc_count']} fields | "
        f"{fmt_int(red['newline_escape_bytes'])} | ~{fmt_int(est_tokens(red['newline_escape_bytes']))} | "
        f"{fmt_pct(red['newline_escape_bytes'], tot_tools_b)} | "
        "Rust `///` doc-comment line wrapping serialized literally into JSON strings |"
    )
    w(
        f"| Internal plan/decision IDs in wire schemas | {red['internal_ref_tool_count']} tools ({red['internal_ref_total_hits']} hits) | "
        "— | — | — | "
        "Top refs: " + ", ".join(f"`{k}` ({c})" for k, c in red["internal_ref_top"][:8]) + " |"
    )
    w("")
    w(
        "> *Note:* Redundancy drivers above are measured independently and overlap (for example, "
        "verbatim duplicate `outputSchema` copies also contain duplicated `$defs` and `$schema` "
        "URIs), so rows are not strictly additive."
    )
    w("")

    w("### Verbatim Duplicate `outputSchema` Groups")
    w("")
    w("| Each (B) | Copies | Total (B) | Redundant (B) | Tools |")
    w("|---:|---:|---:|---:|---|")
    for g in red["dup_output_groups"]:
        w(
            f"| {fmt_int(g['bytes_each'])} | {g['count']} | {fmt_int(g['total_bytes'])} | "
            f"{fmt_int(g['redundant_bytes'])} | {', '.join(f'`{t}`' for t in g['tools'])} |"
        )
    w("")

    w("### Verbatim Duplicate Non-Empty `inputSchema` Groups (> 50 B)")
    w("")
    w("| Each (B) | Copies | Total (B) | Redundant (B) | Tools |")
    w("|---:|---:|---:|---:|---|")
    for g in red["dup_input_groups"]:
        w(
            f"| {fmt_int(g['bytes_each'])} | {g['count']} | {fmt_int(g['total_bytes'])} | "
            f"{fmt_int(g['redundant_bytes'])} | {', '.join(f'`{t}`' for t in g['tools'])} |"
        )
    w("")

    w("### Top 15 Most Duplicated `$defs` Sub-Schemas")
    w("")
    w("| `$defs` Type | Occurrences | Each (B) | Total (B) | Redundant (B) | Tools |")
    w("|---|---:|---:|---:|---:|---|")
    for d in red["dup_defs"][:15]:
        tlist = ", ".join(f"`{t}`" for t in d["tools"][:6])
        if len(d["tools"]) > 6:
            tlist += f" (+{len(d['tools']) - 6} more)"
        w(
            f"| `{d['def_name']}` | {d['occurrences']} | {fmt_int(d['bytes_each'])} | "
            f"{fmt_int(d['total_bytes'])} | {fmt_int(d['redundant_bytes'])} | {tlist} |"
        )
    w("")

    w("### Top 12 Most Duplicated Top-Level Property Descriptions")
    w("")
    w("| Property | Occurrences | Each (B) | Total (B) | Redundant (B) | Sample |")
    w("|---|---:|---:|---:|---:|---|")
    for p in red["dup_prop_descs"][:12]:
        sample = p["sample"].replace("|", "\\|")
        fence = "``" if "`" in sample else "`"
        pad = " " if "`" in sample else ""
        w(
            f"| `{p['property']}` | {p['occurrences']} | {fmt_int(p['bytes_each'])} | "
            f"{fmt_int(p['total_bytes'])} | {fmt_int(p['redundant_bytes'])} | {fence}{pad}{sample}{pad}{fence} |"
        )
    w("")

    # 7. Rankings
    w("## 7. Rankings")
    w("")
    w("### Top 20 Largest Tools (Total Serialized Bytes)")
    w("")
    w("| Rank | Tool | Total B | Est. Tok (`UTF-8/4`) | `desc` B | `in` B | `out` B | `out/in` | Load | Flags |")
    w("|---:|---|---:|---:|---:|---:|---:|---:|---|---|")
    for r in tools[:20]:
        fl = ", ".join(r["flags"]) if r["flags"] else "—"
        load = "always" if r["always_load"] else "deferred"
        w(
            f"| {r['rank']} | `{r['name']}` | {fmt_int(r['total_bytes'])} | ~{fmt_int(r['total_tokens'])} | "
            f"{fmt_int(r['desc_bytes'])} | {fmt_int(r['in_bytes'])} | {fmt_int(r['out_bytes'])} | "
            f"{r['out_in_ratio']:.1f}x | {load} | {fl} |"
        )
    w("")

    w("### Top 15 Tools by `inputSchema` Size")
    w("")
    w("| Rank | Tool | `inputSchema` B | Est. Tok (`UTF-8/4`) | Props (Req) | `$defs` | Depth | `request_key` B | Implementation |")
    w("|---:|---|---:|---:|---|---:|---:|---:|---|")
    by_in = sorted(tools, key=lambda r: (-r["in_bytes"], r["name"]))[:15]
    for i, r in enumerate(by_in, 1):
        p_ref = f"`{r['params_type']}` (`{r['params_ref']}`)" if r["params_type"] else "*(none)*"
        w(
            f"| {i} | `{r['name']}` | {fmt_int(r['in_bytes'])} | ~{fmt_int(r['in_tokens'])} | "
            f"{r['in_props']} ({r['in_req']}) | {r['in_defs']} | {r['in_depth']} | "
            f"{fmt_int(r['req_key_bytes'])} | {p_ref} |"
        )
    w("")

    w("### Top 15 Tools by `outputSchema` Size")
    w("")
    w("| Rank | Tool | `outputSchema` B | Est. Tok (`UTF-8/4`) | Props | `$defs` | Depth | `out/in` | Output Type |")
    w("|---:|---|---:|---:|---:|---:|---:|---:|---|")
    by_out = sorted(tools, key=lambda r: (-r["out_bytes"], r["name"]))[:15]
    for i, r in enumerate(by_out, 1):
        o_ref = f"`{r['out_type']}` (`{r['out_ref']}`)" if r["out_type"] else "*(none)*"
        w(
            f"| {i} | `{r['name']}` | {fmt_int(r['out_bytes'])} | ~{fmt_int(r['out_tokens'])} | "
            f"{r['out_props']} | {r['out_defs']} | {r['out_depth']} | {r['out_in_ratio']:.1f}x | {o_ref} |"
        )
    w("")

    w("### Top 15 Tools by Wire `description` Length")
    w("")
    w("| Rank | Tool | Chars | UTF-8 Bytes | Est. Tok (`UTF-8/4`) | `FIRST_TOOL` Lead? | Headroom to 700-char Cap |")
    w("|---:|---|---:|---:|---:|---|---:|")
    by_desc = sorted(tools, key=lambda r: (-r["desc_chars"], -r["desc_bytes"], r["name"]))[:15]
    for i, r in enumerate(by_desc, 1):
        headroom = DESC_BUDGET_CHARS - r["desc_chars"]
        ft_mark = "yes (+73 B)" if r["first_tool"] else "no"
        w(
            f"| {i} | `{r['name']}` | {r['desc_chars']} | {r['desc_bytes']} | "
            f"~{r['desc_tokens']} | {ft_mark} | {headroom:+d} |"
        )
    w("")

    # 8. Complete per-tool census table (all 140 tools)
    w(f"## 8. Complete Per-Tool Census (All {report['tool_count']} Tools, Ranked by Total Bytes)")
    w("")
    w(
        "Implementation references point to the exact `#[tool]` attribute line in "
        "`crates/ledger-mcp/src/tools/*.rs`, the Rust handler function, and the `Params` → `Out` "
        "schema types. Sizes are compact UTF-8 wire bytes; `Est. Tok` is `ceil(total_bytes / 4)`."
    )
    w("")
    w(
        "| # | Tool | Implementation (`tools/*.rs:line`, `fn`, `Params -> Out`) | Scope | Ann | Load | "
        "`desc` B (ch) | `in` B (p/r) | `out` B (p) | `ann` B | `meta` B | Total B | Est. Tok | Flags |"
    )
    w("|---:|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---|")
    for r in tools:
        short_file = r["file"].removeprefix("crates/ledger-mcp/src/tools/")
        p_t = r["params_type"] or "()"
        o_t = r["out_type"] or "()"
        impl = f"`{short_file}:{r['tool_line']}` `{r['fn_name']}` (`{p_t}` -> `{o_t}`)"
        load = "always" if r["always_load"] else "defer"
        fl = ",".join(r["flags"]) if r["flags"] else "—"
        w(
            f"| {r['rank']} | `{r['name']}` | {impl} | `{r['scope_label']}` | `{r['ann_code']}` | "
            f"{load} | {r['desc_bytes']} ({r['desc_chars']}) | "
            f"{fmt_int(r['in_bytes'])} ({r['in_props']}/{r['in_req']}) | "
            f"{fmt_int(r['out_bytes'])} ({r['out_props']}) | "
            f"{r['ann_bytes']} | {r['meta_bytes']} | "
            f"{fmt_int(r['total_bytes'])} | ~{fmt_int(r['total_tokens'])} | {fl} |"
        )
    w("")

    # 9. Regression check contract
    w("## 9. Regression Check & Reproducibility")
    w("")
    w("`scripts/mcp-census.py --check` enforces all of the following on every run:")
    w("")
    w("1. **100% code-vs-wire tool-name coverage (zero drift):** exact set equality across live stdio `tools/list`, `#[tool(...)]` attributes in `crates/ledger-mcp/src/tools/*.rs`, `server.rs::tool_router()` groups, `scopes.rs::TABLE`, `server_tests.rs::annotations_complete`, and `docs/mcp-interface.md`.")
    w("2. **100% scope-tier wire agreement:** live `tools/list` under `read`, `read,write`, `read,write,post`, and `read,write,post,admin` tokens matches `scopes.rs::shown()` with zero drift.")
    w("3. **100% implementation reference resolution:** every tool resolves to its source file, line number, handler function, parameter/output types, and scope entry.")
    w("4. **Byte-for-byte report repeatability:** the newly generated report matches `docs/mcp-census.md` exactly (including canonical `tools/list` SHA-256). Any added/removed/renamed tool or schema/description/annotation/metadata change fails `--check` with a unified diff until `docs/mcp-census.md` is intentionally regenerated via `--write`.")
    w("")

    fingerprint = {
        "tool_count": report["tool_count"],
        "router_count": report["router_count"],
        "wire_tools_list_bytes": wire_b,
        "tools_sum_bytes": tot_tools_b,
        "tools_sum_est_tokens_utf8_div_4": est_tokens(tot_tools_b),
        "input_schema_bytes": ft["inputSchema"],
        "output_schema_bytes": ft["outputSchema"],
        "description_json_bytes": ft["description_json"],
        "annotations_bytes": ft["annotations"],
        "meta_bytes": ft["_meta"],
        "always_load_tools": ed["always_load_tools"],
        "always_load_bytes": ed["always_load_bytes"],
        "request_key_tools": red["req_key_count"],
        "request_key_bytes": red["req_key_total_bytes"],
        "wire_sha256": report["wire_sha256"],
    }
    w("```json")
    w(json.dumps(fingerprint, indent=2, sort_keys=True))
    w("```")
    w("")

    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Deterministic static & live-wire census of Wanderbooks MCP tools/list."
    )
    parser.add_argument(
        "--repo-root",
        default=str(pathlib.Path(__file__).resolve().parent.parent),
        help="Repository root directory (default: parent of scripts/).",
    )
    parser.add_argument(
        "--bin",
        dest="binary",
        default=None,
        help="Path to `wanderbooks` executable (or set WANDERBOOKS_BIN).",
    )
    parser.add_argument(
        "--wire-json",
        default=None,
        help="Read captured wire JSON from PATH instead of spawning `wanderbooks`.",
    )
    parser.add_argument(
        "--dump-wire",
        default=None,
        help="Write captured wire JSON payload to PATH.",
    )
    parser.add_argument(
        "--output",
        default=None,
        help="Markdown census path (default: <repo-root>/docs/mcp-census.md).",
    )
    parser.add_argument(
        "--protocol-version",
        default=PROTOCOL_VERSION_DEFAULT,
        help=f"MCP protocolVersion for initialize (default: {PROTOCOL_VERSION_DEFAULT}).",
    )
    parser.add_argument(
        "--skip-scope-tiers",
        action="store_true",
        help="Only capture the full (read,write,post,admin) wire tools/list.",
    )
    parser.add_argument(
        "--write",
        action="store_true",
        help="Write rendered Markdown census to --output.",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify zero code/wire drift and exact match against --output (exit non-zero on drift or diff).",
    )
    parser.add_argument(
        "--json-summary",
        action="store_true",
        help="Print compact machine-readable JSON summary to stdout.",
    )
    args = parser.parse_args(argv)

    repo_root = pathlib.Path(args.repo_root).resolve()
    output_path = pathlib.Path(args.output).resolve() if args.output else (repo_root / "docs" / "mcp-census.md")

    if args.wire_json:
        wire = json.loads(pathlib.Path(args.wire_json).read_text(encoding="utf-8"))
    else:
        binary = find_wanderbooks_bin(repo_root, args.binary)
        wire = capture_live_wire(
            binary,
            protocol_version=args.protocol_version,
            capture_scopes=not args.skip_scope_tiers,
        )

    if args.dump_wire:
        dump_p = pathlib.Path(args.dump_wire)
        dump_p.parent.mkdir(parents=True, exist_ok=True)
        dump_p.write_text(json.dumps(wire, indent=2, sort_keys=True) + "\n", encoding="utf-8")

    report = analyze(repo_root, wire)

    if report["drift_errors"]:
        sys.stderr.write("MCP CENSUS DRIFT DETECTED:\n")
        for err in report["drift_errors"]:
            sys.stderr.write(f"  - {err}\n")
        return 2

    markdown = render_markdown(report)

    if args.write:
        output_path.parent.mkdir(parents=True, exist_ok=True)
        output_path.write_text(markdown, encoding="utf-8")

    if args.check:
        if not output_path.is_file():
            sys.stderr.write(f"MCP CENSUS CHECK FAILED: baseline file does not exist: {output_path}\n")
            return 1
        existing = output_path.read_text(encoding="utf-8")
        if existing != markdown:
            sys.stderr.write(
                f"MCP CENSUS CHECK FAILED: {output_path} differs from live census.\n"
                "Regenerate with `scripts/mcp-census.py --bin <wanderbooks> --write`.\n"
            )
            diff = list(
                difflib.unified_diff(
                    existing.splitlines(keepends=True),
                    markdown.splitlines(keepends=True),
                    fromfile=str(output_path),
                    tofile="<generated>",
                    n=2,
                )
            )
            sys.stderr.writelines(diff[:120])
            if len(diff) > 120:
                sys.stderr.write(f"... ({len(diff) - 120} more diff lines truncated)\n")
            return 1

    if args.json_summary:
        summary = {
            "tool_count": report["tool_count"],
            "router_count": report["router_count"],
            "wire_tools_list_bytes": report["wire_tools_list_bytes"],
            "tools_sum_bytes": report["field_totals"]["total_bytes"],
            "tools_sum_est_tokens_utf8_div_4": est_tokens(report["field_totals"]["total_bytes"]),
            "output_schema_bytes": report["field_totals"]["outputSchema"],
            "input_schema_bytes": report["field_totals"]["inputSchema"],
            "description_json_bytes": report["field_totals"]["description_json"],
            "annotations_bytes": report["field_totals"]["annotations"],
            "meta_bytes": report["field_totals"]["_meta"],
            "always_load_tools": report["eager_deferred"]["always_load_tools"],
            "always_load_bytes": report["eager_deferred"]["always_load_bytes"],
            "wire_sha256": report["wire_sha256"],
            "drift_errors": report["drift_errors"],
        }
        print(json.dumps(summary, indent=2, sort_keys=True))
    elif not args.write and not args.check:
        sys.stdout.write(markdown)
    else:
        action = "wrote" if args.write else "verified"
        print(
            f"mcp-census: {action} {output_path.relative_to(repo_root) if output_path.is_relative_to(repo_root) else output_path} "
            f"({report['tool_count']} tools, {fmt_int(report['wire_tools_list_bytes'])} wire B, "
            f"~{fmt_int(est_tokens(report['wire_tools_list_bytes']))} est. tok, sha256={report['wire_sha256'][:12]})"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
