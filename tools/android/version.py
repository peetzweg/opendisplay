#!/usr/bin/env python3
"""Generate or check the two literals read by Gradle and F-Droid."""

import argparse
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def version_code(version):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]?)){2}", version):
        raise ValueError(f"Expected X.Y.Z with minor and patch below 100, got {version!r}")
    major, minor, patch = map(int, version.split("."))
    code = major * 1_000_000 + minor * 10_000 + patch * 100
    if not 0 < code <= 2_100_000_000:
        raise ValueError(f"Android versionCode out of range: {code}")
    return code


def update(root, *, sync=False, tag=None):
    version = json.loads((root / ".release-please-manifest.json").read_text())["."]
    if tag is not None and tag != f"v{version}":
        raise ValueError(f"Tag {tag!r} does not match manifest version {version}")
    code = version_code(version)
    path = root / "Android/version.properties"
    expected = (
        "# Written by the release PR. Do not edit by hand.\n"
        "# x-release-please-start-version\n"
        f"versionName={version}\n"
        "# x-release-please-end\n"
        f"versionCode={code}\n"
    ).encode()
    if not path.exists() or path.read_bytes() != expected:
        if not sync:
            raise ValueError(
                f"Expected Android/version.properties for {version} ({code}). "
                "Run python3 tools/android/version.py sync"
            )
        path.write_bytes(expected)
    print(f"Android {version} ({code})")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["check", "sync"])
    parser.add_argument("--tag", help="Also require a matching vX.Y.Z tag")
    args = parser.parse_args()
    try:
        update(ROOT, sync=args.command == "sync", tag=args.tag)
    except (ValueError, KeyError, OSError) as exc:
        parser.error(str(exc))
