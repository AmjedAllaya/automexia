#!/usr/bin/env python3
"""Privacy-checked projection of the scanner's SPDX and CycloneDX inventories.

The release manifest builder runs this before checksums are created. Only known
location fields are rewritten, and both documents must pass before either is
written.
"""

from __future__ import annotations

import ipaddress
import json
import math
import os
from pathlib import Path
import re
import stat
from typing import NoReturn
from urllib.parse import unquote, urlsplit

import release_trust
from release_identity import is_alpha


MAX_SBOM_BYTES = 16 * 1024 * 1024
MAX_SBOM_NODES = 250000
MAX_SBOM_DEPTH = 48
VERSION_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")


class PublicSbomError(ValueError):
    """A redacted, actionable public-inventory failure."""


def fail(message: str) -> NoReturn:
    raise PublicSbomError(message)


def _regular_unlinked(path: Path, label: str, maximum: int) -> os.stat_result:
    try:
        metadata = path.lstat()
    except FileNotFoundError as error:
        raise PublicSbomError(f"{label} is missing") from error
    if path.is_symlink() or not stat.S_ISREG(metadata.st_mode) or metadata.st_nlink != 1:
        fail(f"{label} must be a regular unlinked file")
    if metadata.st_size <= 0 or metadata.st_size > maximum:
        fail(f"{label} exceeds its byte limit")
    return metadata


def _atomic_write(path: Path, text: str, maximum: int) -> None:
    if len(text.encode("utf-8")) > maximum:
        fail("public SBOM output exceeds its byte limit")
    if path.exists() or path.is_symlink():
        _regular_unlinked(path, "public SBOM output", maximum)
    temporary = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    if temporary.exists() or temporary.is_symlink():
        fail("public SBOM temporary file already exists")
    created = False
    try:
        with temporary.open("x", encoding="utf-8", newline="\n") as output:
            created = True
            output.write(text)
        os.replace(temporary, path)
    finally:
        if created:
            try:
                temporary.unlink()
            except FileNotFoundError:
                pass


def _sbom_structure(value: object, *, privacy: bool) -> None:
    pending = [(value, 0)]
    visited = 0
    while pending:
        item, depth = pending.pop()
        visited += 1
        if depth > MAX_SBOM_DEPTH or visited > MAX_SBOM_NODES:
            fail("public SBOM structure exceeds its limits")
        if isinstance(item, dict):
            children = [*item.keys(), *item.values()]
        elif isinstance(item, list):
            children = item
        else:
            children = ()
        if visited + len(pending) + len(children) > MAX_SBOM_NODES:
            fail("public SBOM structure exceeds its limits")
        pending.extend((child, depth + 1) for child in children)
        if isinstance(item, float) and not math.isfinite(item):
            fail("public SBOM contains non-finite data")
        if not isinstance(item, str):
            continue
        if len(item.encode("utf-8")) > 256 * 1024:
            fail("public SBOM string exceeds its limit")
        if not privacy:
            continue
        # Inspect keys as well as values, including percent-encoded file URLs.
        # Unknown sensitive fields fail closed; never rewrite license prose.
        decoded = item
        for _ in range(4):
            expanded = unquote(decoded)
            if expanded == decoded:
                break
            decoded = expanded
        else:
            fail("public SBOM contains excessive URL encoding")
        if re.search(
            r"(?:file://|(?<![A-Za-z0-9])[A-Za-z]:[\\/]|\\\\|"
            r"(?:^|[\s'\"(=:])/(?!/)|(?:^|\s)~/|"
            r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f\u202a-\u202e\u2066-\u2069])",
            decoded, re.IGNORECASE,
        ):
            fail("public SBOM contains local-path or unsafe metadata")
        for url in re.findall(r"https?://[^\s<>\"]+", decoded):
            try:
                parsed = urlsplit(url)
                if parsed.username is not None or parsed.password is not None:
                    fail("public SBOM contains credential-bearing metadata")
                hostname = parsed.hostname or ""
                try:
                    address = ipaddress.ip_address(hostname)
                except ValueError:
                    address = None
                if ((address is not None and not address.is_global) or not hostname
                        or hostname.casefold().endswith((".localhost", ".local", ".internal"))
                        or (address is None and "." not in hostname)):
                    fail("public SBOM contains private-host metadata")
            except ValueError:
                fail("public SBOM contains malformed URL metadata")


def _load_sbom(path: Path) -> dict[str, object]:
    try:
        payload = _load_json(path, MAX_SBOM_BYTES)
        _sbom_structure(payload, privacy=False)
        return payload
    except (ValueError, OSError, RecursionError):
        raise PublicSbomError("public SBOM is unavailable, malformed or over limit") from None


def validate_public_sboms(spdx: dict, cdx: dict, version: str, *,
                          allowed_inputs: frozenset[str]) -> None:
    for payload in (spdx, cdx):
        _sbom_structure(payload, privacy=True)
    try:
        release_trust.validate_sboms(spdx, cdx, version, release_trust.load_policy())
        if spdx.get("spdxVersion") != "SPDX-2.3" or cdx.get("specVersion") not in {"1.6", "1.7"}:
            fail("public SBOM format requires explicit compatibility review")
        files = spdx.get("files", [])
        if not isinstance(files, list) or not 1 <= len(files) <= len(allowed_inputs):
            fail("public SBOM file inventory is invalid")
        spdx_files: dict[str, str] = {}
        spdx_ids = {"SPDXRef-DOCUMENT"}
        for entry in [*spdx["packages"], *files]:
            identity = entry.get("SPDXID")
            if not isinstance(identity, str) or not identity.startswith("SPDXRef-") or identity in spdx_ids:
                fail("public SBOM has a duplicate or missing SPDX identity")
            spdx_ids.add(identity)
        for file in files:
            if not isinstance(file, dict) or file.get("fileName") not in allowed_inputs:
                fail("public SBOM file location is outside the approved scan inputs")
            hashes = [h["checksumValue"] for h in file.get("checksums", []) if h.get("algorithm") == "SHA256"]
            if len(hashes) != 1 or not isinstance(hashes[0], str) or SHA256_RE.fullmatch(hashes[0]) is None:
                fail("public SBOM requires one SHA256 per input file")
            if file["fileName"] in spdx_files:
                fail("public SBOM repeats a file location")
            spdx_files[file["fileName"]] = hashes[0]
        cdx_files: dict[str, str] = {}
        cdx_ids: set[str] = set()
        for component in cdx["components"]:
            identity = component.get("bom-ref")
            if not isinstance(identity, str) or not identity or identity in cdx_ids:
                fail("public SBOM has a duplicate or missing CycloneDX identity")
            cdx_ids.add(identity)
            if component.get("type") != "file":
                continue
            if component.get("name") not in allowed_inputs or component["name"] in cdx_files:
                fail("public SBOM file location is invalid or repeated")
            hashes = [h["content"] for h in component["hashes"] if h["alg"] == "SHA-256"]
            if len(hashes) != 1:
                fail("public SBOM requires one SHA256 per input file")
            cdx_files[component["name"]] = hashes[0].lower()
        if spdx_files != cdx_files or "Cargo.lock" not in spdx_files:
            fail("public SBOM formats disagree on scan-input file identities")
        for relation in spdx.get("relationships", []):
            if relation.get("spdxElementId") not in spdx_ids or relation.get("relatedSpdxElement") not in spdx_ids:
                fail("public SBOM has a dangling SPDX relationship")
        for relation in cdx.get("dependencies", []):
            if (relation.get("ref") not in cdx_ids or not isinstance(relation.get("dependsOn"), list)
                    or any(ref not in cdx_ids for ref in relation["dependsOn"])):
                fail("public SBOM has a dangling CycloneDX dependency")
    except (release_trust.ReleaseTrustError, TypeError, KeyError, AttributeError):
        raise PublicSbomError("public SBOM package or file evidence is invalid") from None


def prepare_public_sboms(source: Path, output: Path, scan_root: Path, version: str, *,
                         allowed_inputs: frozenset[str]) -> None:
    """Project only known location fields; keep the scanner's evidence intact."""
    if VERSION_RE.fullmatch(version) is None and not is_alpha(version):
        fail("public SBOM version must be numeric or an alpha of the form X.Y.Z-alpha")
    if (source.is_symlink() or not source.is_dir()
            or output.is_symlink() or not output.is_dir() or scan_root.is_symlink()
            or not scan_root.is_dir() or source.resolve() == output.resolve()):
        fail("public SBOM preparation needs separate real input and output directories")
    names = ("automexia-terminal.spdx.json", "automexia-terminal.cdx.json")
    spdx, cdx = (_load_sbom(source / name) for name in names)
    prefix = scan_root.resolve().as_posix().rstrip("/") + "/"
    allowed = allowed_inputs
    if ("Cargo.lock" not in allowed or len(allowed) > 32
            or any(name != "Cargo.lock" and
                   (not name.startswith("packages/") or name.count("/") != 1
                    or not re.fullmatch(r"packages/[A-Za-z0-9_.~+-]{1,200}", name)) for name in allowed)):
        fail("public SBOM input inventory is invalid")

    def relative_location(value: object, *, virtual: bool = False) -> str:
        if not isinstance(value, str):
            fail("public SBOM location must be text")
        normalized = value.replace("\\", "/")
        comparable = normalized.casefold() if os.name == "nt" else normalized
        expected = prefix.casefold() if os.name == "nt" else prefix
        if comparable.startswith(expected):
            normalized = normalized[len(prefix):]
        elif normalized.startswith("./"):
            normalized = normalized[2:]
        elif virtual and normalized.startswith("/") and normalized[1:] in allowed:
            # Syft roots some locations in the virtual scan filesystem instead
            # of the host path. Package locations always are; file entries are
            # too since Syft 1.57, while older releases wrote the host's
            # absolute path. Both spellings reduce to the same approved name,
            # and any other rooted path is still rejected below.
            normalized = normalized[1:]
        if normalized not in allowed:
            fail("public SBOM location is outside the approved scan inputs")
        return normalized

    try:
        for file in spdx.get("files", []):
            file["fileName"] = relative_location(file.get("fileName"), virtual=True)
        for package in spdx.get("packages", []):
            source_info = package.get("sourceInfo")
            if isinstance(source_info, str):
                match = re.fullmatch(
                    r"(acquired package info from (?:rust cargo manifest|DPKG DB|RPM DB): )(.+)",
                    source_info,
                )
                if match is not None:
                    package["sourceInfo"] = match[1] + relative_location(match[2], virtual=True)
        for component in cdx.get("components", []):
            if component.get("type") == "file":
                component["name"] = relative_location(component.get("name"), virtual=True)
            for prop in component.get("properties", []):
                if re.fullmatch(r"syft:location:[0-9]+:path", prop.get("name", "")):
                    prop["value"] = relative_location(prop.get("value"), virtual=True)
        validate_public_sboms(spdx, cdx, version, allowed_inputs=allowed)
    except (TypeError, AttributeError, KeyError):
        raise PublicSbomError("public SBOM structure is invalid") from None
    # Both documents pass before either write. Replacement is atomic per file;
    # a write failure aborts the workflow before checksum creation or upload.
    encoded = [json.dumps(payload, indent=2, sort_keys=True) + "\n" for payload in (spdx, cdx)]
    if any(len(text.encode("utf-8")) > MAX_SBOM_BYTES for text in encoded):
        fail("public SBOM output exceeds its byte limit")
    for name, text in zip(names, encoded):
        _atomic_write(output / name, text, MAX_SBOM_BYTES)


def _reject_duplicate_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        if key in result:
            fail("public SBOM input contains duplicate keys")
        result[key] = value
    return result


def _load_json(path: Path, maximum: int) -> dict[str, object]:
    metadata = _regular_unlinked(path, "public SBOM input", maximum)
    if metadata.st_size > maximum:
        fail("public SBOM input exceeds its byte limit")
    try:
        with path.open("rb") as source:
            opened = os.fstat(source.fileno())
            if (opened.st_dev, opened.st_ino, opened.st_nlink) != (metadata.st_dev, metadata.st_ino, 1):
                fail("public SBOM input changed before reading")
            data = source.read(maximum + 1)
        final = path.lstat()
        if (len(data) != metadata.st_size or len(data) > maximum
                or (metadata.st_dev, metadata.st_ino, metadata.st_size, metadata.st_mtime_ns, metadata.st_ctime_ns)
                != (final.st_dev, final.st_ino, final.st_size, final.st_mtime_ns, final.st_ctime_ns)):
            fail("public SBOM input changed while reading")
        loaded = json.loads(data.decode("utf-8"), object_pairs_hook=_reject_duplicate_keys,
                            parse_constant=lambda _: fail("public SBOM input contains non-finite data"))
    except (UnicodeDecodeError, json.JSONDecodeError, RecursionError):
        raise PublicSbomError("public SBOM input is invalid") from None
    if not isinstance(loaded, dict):
        fail("public SBOM input root must be an object")
    return loaded
