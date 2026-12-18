#!/usr/bin/env python3
"""Sync and validate Android/version.properties against release metadata.

Android's release version lives in Android/version.properties so:
- a plain `./gradlew assembleRelease` on a release tag builds the exact version
- F-Droid's `UpdateCheckMode: Tags` can read versionName and versionCode
  directly from the tagged tree without running Gradle or CI.

Formula (matching RELEASING.md and published APKs):
    versionCode = major * 1_000_000 + minor * 10_000 + patch * 100 + rebuild
The tracked file always uses rebuild = 0; manual Google Play re-uploads pass
`-PappVersionCode=<base + rebuild>` to Gradle instead of editing the file.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_MANIFEST = REPO_ROOT / ".release-please-manifest.json"
DEFAULT_PROPERTIES = REPO_ROOT / "Android" / "version.properties"

SEMVER_RE = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
TAG_RE = re.compile(r"^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
INT_RE = re.compile(r"^[1-9][0-9]*$")

# Exact regexes expected by F-Droid's UpdateCheckData:
#   Android/version.properties|versionCode=(\d+)|.|versionName=(.+)
FDROID_CODE_RE = re.compile(r"versionCode=(\d+)")
FDROID_NAME_RE = re.compile(r"versionName=(.+)")

BLOCK_START_MARKER = "# x-release-please-start-version"
BLOCK_END_MARKER = "# x-release-please-end"

MAX_VERSION_CODE = 2_100_000_000  # Google Play maximum versionCode


class VersionError(ValueError):
    """Raised when version metadata is missing, malformed, or mismatched."""


def parse_semver(version: str) -> tuple[int, int, int]:
    match = SEMVER_RE.fullmatch(version)
    if not match:
        raise VersionError(f"Expected X.Y.Z semver without 'v' prefix, got {version!r}")
    major, minor, patch = (int(part) for part in match.groups())
    if minor >= 100:
        raise VersionError(
            f"Minor version {minor} in {version!r} must be < 100 for the versionCode formula"
        )
    if patch >= 100:
        raise VersionError(
            f"Patch version {patch} in {version!r} must be < 100 for the versionCode formula"
        )
    return major, minor, patch


def compute_version_code(version: str, rebuild: int = 0) -> int:
    major, minor, patch = parse_semver(version)
    if not (0 <= rebuild < 100):
        raise VersionError(f"Rebuild number {rebuild} must be in 0..99")
    code = major * 1_000_000 + minor * 10_000 + patch * 100 + rebuild
    if code <= 0 or code > MAX_VERSION_CODE:
        raise VersionError(
            f"Computed versionCode {code} for {version!r} is out of valid range 1..{MAX_VERSION_CODE}"
        )
    return code


def parse_tag(tag: str) -> str:
    match = TAG_RE.fullmatch(tag)
    if not match:
        raise VersionError(f"Expected vX.Y.Z tag, got {tag!r}")
    version = tag[1:]
    parse_semver(version)
    return version


def read_manifest_version(manifest_path: Path) -> str:
    if not manifest_path.is_file():
        raise VersionError(f"Missing release-please manifest: {manifest_path}")
    try:
        data = json.loads(manifest_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise VersionError(f"Invalid JSON in {manifest_path}: {exc}") from exc
    if not isinstance(data, dict) or "." not in data or not isinstance(data["."], str):
        raise VersionError(f"Expected root '.' string version in {manifest_path}")
    version = data["."]
    parse_semver(version)
    return version


def render_properties(version: str) -> str:
    code = compute_version_code(version)
    return (
        "# Written by the release PR. Do not edit by hand.\n"
        f"{BLOCK_START_MARKER}\n"
        f"versionName={version}\n"
        f"{BLOCK_END_MARKER}\n"
        f"versionCode={code}\n"
    )


def read_properties(properties_path: Path) -> tuple[str, int]:
    if not properties_path.is_file():
        raise VersionError(f"Missing Android version file: {properties_path}")
    raw_bytes = properties_path.read_bytes()
    if b"\r" in raw_bytes:
        raise VersionError(f"{properties_path} must use LF line endings (no CR)")
    try:
        text = raw_bytes.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise VersionError(f"{properties_path} is not valid UTF-8: {exc}") from exc

    entries: dict[str, str] = {}
    in_rp_block = False
    version_name_in_rp_block = False
    saw_rp_block_end = False

    for lineno, line in enumerate(text.splitlines(), start=1):
        if line == "":
            continue
        if line.startswith("#"):
            if line == BLOCK_START_MARKER:
                if in_rp_block:
                    raise VersionError(
                        f"{properties_path}:{lineno}: nested {BLOCK_START_MARKER}"
                    )
                in_rp_block = True
            elif line == BLOCK_END_MARKER:
                if not in_rp_block:
                    raise VersionError(
                        f"{properties_path}:{lineno}: unexpected {BLOCK_END_MARKER}"
                    )
                in_rp_block = False
                saw_rp_block_end = True
            continue

        if "=" not in line:
            raise VersionError(f"{properties_path}:{lineno}: expected key=value, got {line!r}")
        key, value = line.split("=", 1)
        if key not in ("versionName", "versionCode"):
            raise VersionError(f"{properties_path}:{lineno}: unexpected property {key!r}")
        if key in entries:
            raise VersionError(f"{properties_path}:{lineno}: duplicate property {key!r}")
        if value != value.strip():
            raise VersionError(
                f"{properties_path}:{lineno}: {key} has leading/trailing whitespace ({value!r})"
            )
        if key == "versionName" and in_rp_block:
            version_name_in_rp_block = True
        if key == "versionCode" and in_rp_block:
            raise VersionError(
                f"{properties_path}:{lineno}: versionCode must sit outside the release-please block"
            )
        entries[key] = value

    if in_rp_block:
        raise VersionError(f"{properties_path}: unclosed {BLOCK_START_MARKER}")
    if not (version_name_in_rp_block and saw_rp_block_end):
        raise VersionError(
            f"{properties_path}: versionName must be wrapped by "
            f"{BLOCK_START_MARKER!r} and {BLOCK_END_MARKER!r}"
        )
    if "versionName" not in entries:
        raise VersionError(f"{properties_path}: missing versionName")
    if "versionCode" not in entries:
        raise VersionError(f"{properties_path}: missing versionCode")

    version_name = entries["versionName"]
    parse_semver(version_name)

    version_code_raw = entries["versionCode"]
    if not INT_RE.fullmatch(version_code_raw):
        raise VersionError(
            f"{properties_path}: versionCode must be a positive base-10 integer, got {version_code_raw!r}"
        )
    version_code = int(version_code_raw)

    # Confirm F-Droid's UpdateCheckData regexes extract the exact same values.
    code_match = FDROID_CODE_RE.search(text)
    name_match = FDROID_NAME_RE.search(text)
    if not code_match or code_match.group(1) != version_code_raw:
        raise VersionError(
            f"{properties_path}: F-Droid versionCode regex did not extract {version_code_raw!r}"
        )
    if not name_match or name_match.group(1) != version_name:
        raise VersionError(
            f"{properties_path}: F-Droid versionName regex did not extract {version_name!r}"
        )

    return version_name, version_code


def sync_properties(manifest_path: Path, properties_path: Path) -> bool:
    version = read_manifest_version(manifest_path)
    expected = render_properties(version)
    if properties_path.is_file() and properties_path.read_bytes() == expected.encode("utf-8"):
        return False
    properties_path.parent.mkdir(parents=True, exist_ok=True)
    properties_path.write_bytes(expected.encode("utf-8"))
    return True


def check_properties(
    properties_path: Path,
    manifest_path: Path | None = None,
    tag: str | None = None,
) -> tuple[str, int]:
    prop_version, prop_code = read_properties(properties_path)
    formula_code = compute_version_code(prop_version)
    if prop_code != formula_code:
        raise VersionError(
            f"{properties_path}: versionCode={prop_code} does not match formula "
            f"for versionName={prop_version} (expected {formula_code})"
        )

    if tag is not None:
        expected_version = parse_tag(tag)
        expected_code = compute_version_code(expected_version)
        if prop_version != expected_version:
            raise VersionError(
                f"{properties_path}: versionName={prop_version} does not match tag {tag} "
                f"(expected {expected_version})"
            )
        if prop_code != expected_code:
            raise VersionError(
                f"{properties_path}: versionCode={prop_code} does not match tag {tag} "
                f"(expected {expected_code})"
            )
    else:
        if manifest_path is None:
            raise VersionError("Either --manifest or --tag must be provided")
        manifest_version = read_manifest_version(manifest_path)
        manifest_code = compute_version_code(manifest_version)
        if prop_version != manifest_version:
            raise VersionError(
                f"{properties_path}: versionName={prop_version} does not match "
                f"{manifest_path} ({manifest_version})"
            )
        if prop_code != manifest_code:
            raise VersionError(
                f"{properties_path}: versionCode={prop_code} does not match "
                f"{manifest_path} ({manifest_version} -> {manifest_code})"
            )

    return prop_version, prop_code


def report_error(message: str) -> None:
    if os.environ.get("GITHUB_ACTIONS") == "true":
        print(f"::error::{message}", file=sys.stderr)
    else:
        print(f"error: {message}", file=sys.stderr)


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Sync and validate Android/version.properties."
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_compute = sub.add_parser("compute", help="Compute versionCode for an X.Y.Z version.")
    p_compute.add_argument("version", help="Semver version (X.Y.Z)")
    p_compute.add_argument(
        "--rebuild", type=int, default=0, help="Rebuild number 0..99 (default: 0)"
    )

    p_sync = sub.add_parser(
        "sync",
        help="Write Android/version.properties from .release-please-manifest.json.",
    )
    p_sync.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    p_sync.add_argument("--properties", type=Path, default=DEFAULT_PROPERTIES)

    p_check = sub.add_parser(
        "check",
        help="Verify Android/version.properties matches the manifest (or a vX.Y.Z tag) and formula.",
    )
    p_check.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    p_check.add_argument("--properties", type=Path, default=DEFAULT_PROPERTIES)
    p_check.add_argument("--tag", default=None, help="Release tag vX.Y.Z to check against")

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        if args.command == "compute":
            print(compute_version_code(args.version, rebuild=args.rebuild))
            return 0
        if args.command == "sync":
            changed = sync_properties(args.manifest, args.properties)
            version, code = read_properties(args.properties)
            status = "Updated" if changed else "Already up to date:"
            print(f"{status} {args.properties} (versionName={version}, versionCode={code})")
            return 0
        if args.command == "check":
            version, code = check_properties(
                args.properties,
                manifest_path=args.manifest,
                tag=args.tag,
            )
            target = f"tag {args.tag}" if args.tag else str(args.manifest)
            print(f"OK: {args.properties} matches {target} (versionName={version}, versionCode={code})")
            return 0
    except VersionError as exc:
        report_error(str(exc))
        return 1
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
