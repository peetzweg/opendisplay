#!/usr/bin/env python3
"""Unit tests for tools/android/version.py."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import version as av  # noqa: E402


class AndroidVersionTests(unittest.TestCase):
    def test_formula_matches_published_releases(self) -> None:
        self.assertEqual(av.compute_version_code("1.26.0"), 1260000)
        self.assertEqual(av.compute_version_code("1.34.0"), 1340000)
        self.assertEqual(av.compute_version_code("1.37.1"), 1370100)
        self.assertEqual(av.compute_version_code("1.37.1", rebuild=1), 1370101)
        self.assertEqual(av.compute_version_code("2.0.0"), 2000000)
        self.assertEqual(av.compute_version_code("1.99.99", rebuild=99), 1999999)

    def test_formula_rejects_out_of_range_or_malformed(self) -> None:
        for bad in ("v1.37.1", "1.37", "1.37.1-rc.1", "01.37.1", "1.100.0", "1.37.100", "0.0.0"):
            with self.subTest(bad=bad):
                with self.assertRaises(av.VersionError):
                    av.compute_version_code(bad)
        for bad_rebuild in (-1, 100):
            with self.assertRaises(av.VersionError):
                av.compute_version_code("1.37.1", rebuild=bad_rebuild)

    def test_sync_and_check_roundtrip_and_idempotency(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = root / ".release-please-manifest.json"
            props = root / "Android" / "version.properties"
            manifest.write_text(json.dumps({".": "1.38.0"}) + "\n", encoding="utf-8")

            # First sync creates/updates file.
            self.assertTrue(av.sync_properties(manifest, props))
            self.assertEqual(av.check_properties(props, manifest_path=manifest), ("1.38.0", 1380000))
            self.assertEqual(av.check_properties(props, tag="v1.38.0"), ("1.38.0", 1380000))

            # Second sync is a no-op (idempotent).
            self.assertFalse(av.sync_properties(manifest, props))

            # Simulated release-please bump: release-please updates manifest and
            # versionName inside the block, leaving versionCode stale.
            manifest.write_text(json.dumps({".": "1.39.2"}) + "\n", encoding="utf-8")
            stale = props.read_text(encoding="utf-8").replace("versionName=1.38.0", "versionName=1.39.2")
            props.write_text(stale, encoding="utf-8")

            with self.assertRaises(av.VersionError):
                av.check_properties(props, manifest_path=manifest)
            with self.assertRaises(av.VersionError):
                av.check_properties(props, tag="v1.39.2")

            # Sync fixes versionCode and passes both checks.
            self.assertTrue(av.sync_properties(manifest, props))
            self.assertEqual(av.check_properties(props, manifest_path=manifest), ("1.39.2", 1390200))
            self.assertEqual(av.check_properties(props, tag="v1.39.2"), ("1.39.2", 1390200))

    def test_check_rejects_mismatches_and_bad_formatting(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = root / ".release-please-manifest.json"
            props = root / "version.properties"
            manifest.write_text(json.dumps({".": "1.37.1"}) + "\n", encoding="utf-8")
            av.sync_properties(manifest, props)

            # Tag mismatch.
            with self.assertRaises(av.VersionError):
                av.check_properties(props, tag="v1.37.2")
            with self.assertRaises(av.VersionError):
                av.check_properties(props, tag="1.37.1")  # missing 'v'

            # Manifest mismatch.
            manifest.write_text(json.dumps({".": "1.37.2"}) + "\n", encoding="utf-8")
            with self.assertRaises(av.VersionError):
                av.check_properties(props, manifest_path=manifest)
            manifest.write_text(json.dumps({".": "1.37.1"}) + "\n", encoding="utf-8")

            # Non-zero rebuild committed into tracked file.
            props.write_text(
                av.render_properties("1.37.1").replace("1370100", "1370101"),
                encoding="utf-8",
            )
            with self.assertRaises(av.VersionError):
                av.check_properties(props, manifest_path=manifest)
            with self.assertRaises(av.VersionError):
                av.check_properties(props, tag="v1.37.1")

            # Trailing comment on property line (breaks Properties + F-Droid regex).
            props.write_text(
                "# x-release-please-start-version\n"
                "versionName=1.37.1 # x-release-please-version\n"
                "# x-release-please-end\n"
                "versionCode=1370100\n",
                encoding="utf-8",
            )
            with self.assertRaises(av.VersionError):
                av.check_properties(props, manifest_path=manifest)

            # Missing release-please block markers.
            props.write_text("versionName=1.37.1\nversionCode=1370100\n", encoding="utf-8")
            with self.assertRaises(av.VersionError):
                av.check_properties(props, manifest_path=manifest)

            # CRLF line endings.
            props.write_bytes(av.render_properties("1.37.1").replace("\n", "\r\n").encode("utf-8"))
            with self.assertRaises(av.VersionError):
                av.check_properties(props, manifest_path=manifest)

    def test_fdroid_regexes_match_rendered_file(self) -> None:
        text = av.render_properties("1.37.1")
        self.assertEqual(av.FDROID_CODE_RE.search(text).group(1), "1370100")
        self.assertEqual(av.FDROID_NAME_RE.search(text).group(1), "1.37.1")

    def test_repo_files_are_in_sync(self) -> None:
        version_name, version_code = av.check_properties(
            av.DEFAULT_PROPERTIES, manifest_path=av.DEFAULT_MANIFEST
        )
        self.assertEqual(version_code, av.compute_version_code(version_name))


if __name__ == "__main__":
    unittest.main()
