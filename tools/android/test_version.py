import json
import re
import tempfile
import unittest
from pathlib import Path

from version import update, version_code


class AndroidVersionTests(unittest.TestCase):
    def test_published_codes(self):
        for name, code in [("1.34.0", 1340000), ("1.37.1", 1370100), ("1.99.99", 1999900)]:
            self.assertEqual(version_code(name), code)

    def test_invalid_or_overlapping_codes(self):
        for name in ("v1.0.0", "1.2", "1.2.3-beta", "1.02.3", "1.100.0", "1.0.100", "0.0.0", "2101.0.0"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                version_code(name)

    def test_release_pr_and_tag(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "Android").mkdir()
            props = root / "Android/version.properties"
            manifest = root / ".release-please-manifest.json"
            manifest.write_text(json.dumps({".": "1.37.1"}))
            update(root, sync=True)

            # release-please updates the name but cannot calculate the code.
            manifest.write_text(json.dumps({".": "1.38.0"}))
            props.write_text(props.read_text().replace("1.37.1", "1.38.0"))
            for tag in (None, "v1.38.0"):
                with self.assertRaises(ValueError):
                    update(root, tag=tag)

            update(root, sync=True)
            data = props.read_text()
            self.assertEqual(re.search(r"versionCode=(\d+)", data)[1], "1380000")
            self.assertEqual(re.search(r"versionName=(.+)", data)[1], "1.38.0")
            update(root, sync=True)
            self.assertEqual(props.read_text(), data)
            update(root, tag="v1.38.0")
            with self.assertRaises(ValueError):
                update(root, tag="v1.37.1")
