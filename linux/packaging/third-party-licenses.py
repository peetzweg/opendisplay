#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt for a release archive: the od-sender
tarball, and the Windows zips (windows-release.yml).

Covers everything linked into the package's binary:
  * every Rust crate it links (normal dependencies, transitively, for the
    host, which is the target being built; build scripts and
    dev-dependencies are not shipped), with its declared licence and the
    licence files it ships;
  * OpenH264 (BSD-2-Clause, built from source by openh264-sys2), if linked;
  * with a static FFmpeg prefix (od-sender): FFmpeg and x264 (GPL), from the
    licence files build-static.sh installs under <prefix>/share/licenses.

  third-party-licenses.py <workspace dir> [<static ffmpeg prefix>] [--package <name>] > THIRD-PARTY-LICENSES.txt

The package defaults to od-sender. Keep that call working: a recovery run of
linux-release.yml on main checks out an older tag and runs that tag's copy of
this script as `<workspace dir> <static ffmpeg prefix>`.
"""

import argparse
import json
import pathlib
import subprocess
import sys

LICENSE_GLOBS = ("LICENSE*", "LICENCE*", "COPYING*", "NOTICE*", "COPYRIGHT*", "UNLICENSE*")


def metadata(workspace: pathlib.Path) -> dict:
    host = subprocess.run(
        ["rustc", "--print", "host-tuple"], capture_output=True, text=True, check=True
    ).stdout.strip()
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", host],
        cwd=workspace,
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    return json.loads(out)


def linked_packages(meta: dict, root_name: str) -> list:
    """Packages reachable from `root_name` through normal dependencies."""
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = next(p["id"] for p in meta["packages"] if p["name"] == root_name)
    seen, todo = set(), [root]
    while todo:
        pid = todo.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    seen.discard(root)
    return sorted((pkgs[i] for i in seen), key=lambda p: (p["name"], p["version"]))


def licence_files(pkg: dict) -> list:
    root = pathlib.Path(pkg["manifest_path"]).parent
    files = []
    for pattern in LICENSE_GLOBS:
        files += [f for f in root.glob(pattern) if f.is_file()]
    return sorted(set(files))


def section(title: str) -> str:
    return f"\n{'=' * 78}\n{title}\n{'=' * 78}\n"


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("workspace", type=pathlib.Path)
    parser.add_argument("prefix", type=pathlib.Path, nargs="?")
    parser.add_argument("--package", default="od-sender")
    args = parser.parse_args()
    workspace, package, prefix = args.workspace, args.package, args.prefix
    meta = metadata(workspace)
    own = {p["name"] for p in meta["packages"] if p["source"] is None}
    out = [f"Third-party software in this {package} binary\n"]
    if prefix is None:
        out.append(
            f"{package} itself is GPL-3.0-only (see LICENSE). It links the Rust crates\n"
            "below; their notices follow as their licences require.\n"
        )
    else:
        out.append(
            f"{package} itself is GPL-3.0-only (see LICENSE). It statically links the\n"
            "components below. FFmpeg is built with --enable-gpl and x264 is GPL, so the\n"
            "binary as a whole is distributed under the GPL-3.0; the other components'\n"
            "notices follow as their licences require.\n"
        )
        ffmpeg = prefix / "share" / "licenses"
        out.append(section("FFmpeg and x264 (GPL-2.0-or-later, linked statically)"))
        found = sorted(ffmpeg.rglob("*")) if ffmpeg.is_dir() else []
        found = [f for f in found if f.is_file()]
        if not found:
            print(f"third-party-licenses: no licence files under {ffmpeg}", file=sys.stderr)
            return 1
        for f in found:
            out.append(f"\n--- {f.relative_to(ffmpeg)} ---\n{f.read_text(errors='replace')}")

    pkgs = [p for p in linked_packages(meta, package) if p["name"] not in own]
    out.append(section(f"Rust crates ({len(pkgs)})"))
    for p in pkgs:
        out.append(f"{p['name']} {p['version']}: {p.get('license') or p.get('license_file') or 'UNKNOWN'}"
                   f"{'  ' + p['repository'] if p.get('repository') else ''}\n")
    for p in pkgs:
        files = licence_files(p)
        if p["name"] == "openh264-sys2":
            # The vendored OpenH264 sources carry Cisco's notice one level down.
            files += [f for f in (pathlib.Path(p["manifest_path"]).parent / "upstream").glob("LICENSE*")]
        out.append(section(f"{p['name']} {p['version']} ({p.get('license') or 'see below'})"))
        if p["name"] == "openh264-sys2":
            out.append(
                "OpenH264 is compiled from source into this binary (openh264-sys2's\n"
                "`source` feature). Cisco's H.264 patent licence covers only Cisco's\n"
                "prebuilt OpenH264 binaries, so it does not apply to this build.\n\n"
            )
        if not files:
            out.append(f"(the crate ships no licence file; licence: {p.get('license')})\n")
        for f in files:
            out.append(f"--- {f.name} ---\n{f.read_text(errors='replace')}\n")
    sys.stdout.write("".join(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
