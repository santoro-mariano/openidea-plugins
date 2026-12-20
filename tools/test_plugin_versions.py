import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("plugin_versions.py").resolve()


class PluginVersions(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.plugin = self.root / "plugins/pio"
        self.plugin.mkdir(parents=True)
        self.cargo = self.plugin / "Cargo.toml"
        self.cargo.write_text('[package]\nname = "pio-assembly"\nversion = "0.2.0"\n')
        self.manifest = self.plugin / "plugin.toml"
        self.original = 'id = "author.pio"\nversion = "0.1.0"\n[other]\nversion = "1.0"\n'
        self.manifest.write_text(self.original)

    def invoke(self, *args):
        return subprocess.run([sys.executable, SCRIPT, *args], cwd=self.root, capture_output=True, text=True)

    def test_check_is_read_only_and_sync_preserves_other_fields(self):
        result = self.invoke()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("0.2.0", result.stderr)
        self.assertEqual(self.manifest.read_text(), self.original)
        result = self.invoke("--write")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.manifest.read_text(), self.original.replace("0.1.0", "0.2.0"))
        self.assertEqual(self.invoke().returncode, 0)

    def test_validate_all_plugins_before_writing(self):
        second = self.root / "plugins/second"
        second.mkdir()
        (second / "Cargo.toml").write_text('[package]\nversion.workspace = true\n')
        (second / "plugin.toml").write_text(self.original)
        result = self.invoke("--write")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("second", result.stderr)
        self.assertEqual(self.manifest.read_text(), self.original)
