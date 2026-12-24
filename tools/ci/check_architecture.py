#!/usr/bin/env python3
"""Check the Cargo workspace against architecture/rules.toml.

The rules file puts every workspace crate into one area and says which areas an
area may depend on. This checker reads only the Cargo manifests and Rust source
files; it never runs cargo. It fails when

* a workspace crate has no area, or an area names a crate that does not exist;
* a crate depends on a crate its area may not use and no exception allows it;
* an exception no longer matches a dependency that is both present and denied,
  so the list of exceptions can only shrink;
* the workspace dependency graph has a cycle;
* an engine crate mentions the product name more often than the rules record;
* Cargo.lock resolves more crate names in several versions than the rules record.

Run `check_architecture.py --report` to print the current graph by area.
"""

from __future__ import annotations

import argparse
import re
import sys
import tomllib
from pathlib import Path
from typing import Iterable
from source_map import SourceTree

ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
RULES_RELATIVE = "architecture/rules.toml"
DEPENDENCY_SECTIONS = {
    "dependencies": "normal",
    "build-dependencies": "build",
    "dev-dependencies": "dev",
}
PRODUCT_NAME = re.compile(r"automexia", re.IGNORECASE)
TEST_FILE = re.compile(r"(_tests?\.rs$|/tests?/|^tests?/|/tests\.rs$|/benches/|/examples/)")
CHAR_LITERAL = re.compile(r"'(?:\\.[^']{0,10}|[^\\'])'", re.DOTALL)
RAW_STRING_START = re.compile(r'r(#*)"')

Edge = tuple[str, str, str]


def read_toml(path: Path) -> dict:
    with path.open("rb") as source:
        return tomllib.load(source)


def load_rules(root: Path = ROOT) -> dict:
    rules = read_toml(root / RULES_RELATIVE)
    if rules.get("schema") != 1:
        raise ValueError(f"{RULES_RELATIVE}: schema must be 1")
    areas = rules.get("areas")
    if not isinstance(areas, dict) or not areas:
        raise ValueError(f"{RULES_RELATIVE}: at least one area is required")
    for name, area in areas.items():
        for key in ("summary", "may_depend_on", "members"):
            if key not in area:
                raise ValueError(f"{RULES_RELATIVE}: area {name} has no {key}")
        for target in area["may_depend_on"]:
            if target not in areas:
                raise ValueError(f"{RULES_RELATIVE}: area {name} allows unknown area {target}")
    for exception in rules.get("exceptions", []):
        for key in ("from", "to", "until", "reason"):
            if not str(exception.get(key, "")).strip():
                raise ValueError(f"{RULES_RELATIVE}: an exception has no {key}")
    return rules


def workspace_packages(root: Path) -> tuple[dict[str, tuple[str, dict]], dict]:
    """Return {package name: (directory, manifest)} and the workspace dependency table."""
    manifest = read_toml(root / "Cargo.toml")
    workspace = manifest.get("workspace", {})
    packages: dict[str, tuple[str, dict]] = {}
    for directory in workspace.get("members", []):
        member = read_toml(root / directory / "Cargo.toml")
        packages[member["package"]["name"]] = (directory, member)
    return packages, workspace.get("dependencies", {})


def dependency_tables(manifest: dict) -> Iterable[tuple[str, dict]]:
    """Yield (kind, table) for the plain and every target-specific dependency table."""
    scopes = [manifest, *manifest.get("target", {}).values()]
    for scope in scopes:
        for section, kind in DEPENDENCY_SECTIONS.items():
            table = scope.get(section)
            if isinstance(table, dict):
                yield kind, table


def internal_edges(packages: dict[str, tuple[str, dict]], workspace_dependencies: dict) -> set[Edge]:
    edges: set[Edge] = set()
    for name, (_, manifest) in packages.items():
        for kind, table in dependency_tables(manifest):
            for key, spec in table.items():
                target = key
                if isinstance(spec, dict):
                    if spec.get("workspace"):
                        inherited = workspace_dependencies.get(key)
                        if isinstance(inherited, dict) and inherited.get("package"):
                            target = inherited["package"]
                    if spec.get("package"):
                        target = spec["package"]
                if target in packages and target != name:
                    edges.add((name, target, kind))
    return edges


def area_of(rules: dict) -> dict[str, str]:
    owner: dict[str, str] = {}
    for area, body in rules["areas"].items():
        for member in body["members"]:
            if member in owner:
                raise ValueError(f"{member} is in both area {owner[member]} and area {area}")
            owner[member] = area
    return owner


def find_cycle(edges: set[Edge]) -> list[str] | None:
    """Return one dependency cycle among normal and build edges, if any."""
    graph: dict[str, list[str]] = {}
    for source, target, kind in edges:
        if kind != "dev":
            graph.setdefault(source, []).append(target)
    state: dict[str, int] = {}
    stack: list[str] = []

    def visit(node: str) -> list[str] | None:
        state[node] = 1
        stack.append(node)
        for child in sorted(graph.get(node, [])):
            if state.get(child) == 1:
                return stack[stack.index(child):] + [child]
            if state.get(child) is None:
                found = visit(child)
                if found:
                    return found
        stack.pop()
        state[node] = 2
        return None

    for node in sorted(graph):
        if state.get(node) is None:
            found = visit(node)
            if found:
                return found
    return None


def check_graph(rules: dict, packages: dict[str, tuple[str, dict]], edges: set[Edge]) -> list[str]:
    failures: list[str] = []
    owner = area_of(rules)
    for member in sorted(set(owner) - set(packages)):
        failures.append(f"area {owner[member]} lists {member}, which is not a workspace member")
    for member in sorted(set(packages) - set(owner)):
        failures.append(
            f"workspace member {member} has no area; add it to an area in {RULES_RELATIVE}"
        )
    exceptions = {(item["from"], item["to"]): item for item in rules.get("exceptions", [])}
    denied: set[tuple[str, str]] = set()
    for source, target, kind in sorted(edges):
        if source not in owner or target not in owner:
            continue
        source_area, target_area = owner[source], owner[target]
        allowed = source_area == target_area or target_area in rules["areas"][source_area]["may_depend_on"]
        if allowed:
            continue
        denied.add((source, target))
        if (source, target) not in exceptions:
            failures.append(
                f"{source} ({source_area}) has a {kind} dependency on {target} ({target_area}), "
                f"which the {source_area} area may not use; move the code, or add a time-limited "
                f"exception to {RULES_RELATIVE} with the step that removes it"
            )
    for (source, target), item in sorted(exceptions.items()):
        if (source, target) not in denied:
            failures.append(
                f"exception {source} -> {target} (until {item['until']}) no longer matches a "
                f"denied dependency; delete it from {RULES_RELATIVE}"
            )
    cycle = find_cycle(edges)
    if cycle:
        failures.append("dependency cycle: " + " -> ".join(cycle))
    return failures


def strip_comments(source: str) -> str:
    """Remove comments but keep string contents, so a URL's // is not a comment."""
    out: list[str] = []
    index, length = 0, len(source)
    while index < length:
        char = source[index]
        pair = source[index:index + 2]
        if pair == "//":
            end = source.find("\n", index)
            index = length if end < 0 else end
        elif pair == "/*":
            depth, index = 1, index + 2
            while index < length and depth:
                if source.startswith("/*", index):
                    depth, index = depth + 1, index + 2
                elif source.startswith("*/", index):
                    depth, index = depth - 1, index + 2
                else:
                    index += 1
        elif char == '"' or (char == "r" and RAW_STRING_START.match(source, index)):
            raw = RAW_STRING_START.match(source, index) if char == "r" else None
            if raw:
                closing = '"' + raw.group(1)
                end = source.find(closing, raw.end())
                end = length if end < 0 else end + len(closing)
            else:
                end = index + 1
                while end < length and source[end] != '"':
                    end += 2 if source[end] == "\\" else 1
                end += 1
            out.append(source[index:end])
            index = end
        elif char == "'":
            literal = CHAR_LITERAL.match(source, index, index + 14)
            end = literal.end() if literal else index + 1
            out.append(source[index:end])
            index = end
        else:
            out.append(char)
            index += 1
    return "".join(out)


def tracked_rust_files(root: Path) -> list[str]:
    import subprocess

    try:
        listing = subprocess.run(
            ["git", "ls-files", "-z", "--", "*.rs"], cwd=root, capture_output=True, check=True
        ).stdout.decode("utf-8", "replace")
        return [name for name in listing.split("\0") if name]
    except (OSError, subprocess.CalledProcessError):
        return sorted(
            str(path.relative_to(root)).replace("\\", "/")
            for path in root.rglob("*.rs")
            if "target" not in path.relative_to(root).parts
        )


def product_references(root: Path, packages: dict[str, tuple[str, dict]], members: Iterable[str]) -> dict[str, int]:
    counts: dict[str, int] = {}
    files = tracked_rust_files(root)
    for member in members:
        if member not in packages:
            continue
        prefix = packages[member][0].rstrip("/") + "/"
        total = 0
        for name in files:
            if not name.startswith(prefix) or TEST_FILE.search(name[len(prefix) - 1:]):
                continue
            text = (root / name).read_text(encoding="utf-8", errors="replace")
            total += len(PRODUCT_NAME.findall(strip_comments(text)))
        counts[member] = total
    return counts


def check_references(rules: dict, counts: dict[str, int]) -> tuple[list[str], list[str]]:
    recorded = rules.get("engine_product_references", {})
    failures: list[str] = []
    notices: list[str] = []
    for member, count in sorted(counts.items()):
        limit = recorded.get(member, 0)
        if count > limit:
            failures.append(
                f"{member} mentions the product {count} times in engine source, over the {limit} "
                f"recorded in {RULES_RELATIVE}; the engine must not learn more about the product"
            )
        elif count < limit:
            notices.append(
                f"NOTICE: {member} now mentions the product {count} times, below the recorded "
                f"{limit}; lower engine_product_references.{member} in {RULES_RELATIVE}"
            )
    for member in sorted(set(recorded) - set(counts)):
        failures.append(f"engine_product_references names {member}, which is not an engine crate")
    return failures, notices


def duplicated_crates(root: Path) -> list[str]:
    """The crate names that Cargo.lock resolves in more than one version."""
    versions: dict[str, set[str]] = {}
    lock = root / "Cargo.lock"
    for package in read_toml(lock).get("package", []) if lock.is_file() else []:
        versions.setdefault(package["name"], set()).add(package["version"])
    return sorted(name for name, found in versions.items() if len(found) > 1)


def check_duplicates(rules: dict, duplicates: list[str]) -> tuple[list[str], list[str]]:
    limit = rules.get("lockfile", {}).get("duplicated_crates")
    if limit is None:
        return [], []
    count = len(duplicates)
    if count > limit:
        return [
            f"Cargo.lock holds {count} crates in more than one version, over the {limit} "
            f"recorded in {RULES_RELATIVE}; `cargo tree --duplicates` shows which "
            "dependency brings the second version"
        ], []
    if count < limit:
        return [], [
            f"NOTICE: Cargo.lock now holds {count} crates in more than one version, below the "
            f"recorded {limit}; lower lockfile.duplicated_crates in {RULES_RELATIVE}"
        ]
    return [], []


def validate(root: Path = ROOT) -> int:
    """Raise ValueError on a violation; return the number of dependency edges checked."""
    rules = load_rules(root)
    packages, workspace_dependencies = workspace_packages(root)
    edges = internal_edges(packages, workspace_dependencies)
    failures = check_graph(rules, packages, edges)
    counts = product_references(root, packages, rules["areas"].get("engine", {}).get("members", []))
    reference_failures, notices = check_references(rules, counts)
    failures += reference_failures
    duplicate_failures, duplicate_notices = check_duplicates(rules, duplicated_crates(root))
    failures += duplicate_failures
    notices += duplicate_notices
    for notice in notices:
        print(notice, file=sys.stderr)
    if failures:
        raise ValueError("architecture rules failed:\n  " + "\n  ".join(failures))
    return len(edges)


def report(root: Path = ROOT) -> str:
    rules = load_rules(root)
    packages, workspace_dependencies = workspace_packages(root)
    edges = internal_edges(packages, workspace_dependencies)
    owner = area_of(rules)
    lines = []
    for area, body in rules["areas"].items():
        lines.append(f"{area}: {body['summary']}")
        for member in sorted(body["members"]):
            targets = sorted({f"{t}[{owner.get(t, '?')}]" for s, t, _ in edges if s == member})
            lines.append(f"  {member} -> {', '.join(targets) if targets else '-'}")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--report", action="store_true", help="print the dependency graph by area")
    args = parser.parse_args(argv)
    if args.report:
        print(report(args.root))
        return 0
    try:
        edges = validate(args.root)
    except (ValueError, OSError, KeyError, tomllib.TOMLDecodeError) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        return 1
    print(f"PASS: {edges} workspace dependency edges follow {RULES_RELATIVE}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
