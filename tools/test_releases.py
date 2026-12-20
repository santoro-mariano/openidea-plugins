import unittest
from pathlib import Path
import tomllib


class Releases(unittest.TestCase):
    def test_release_plz_tracks_every_plugin(self):
        config = tomllib.loads(Path("release-plz.toml").read_text())
        enabled = {p["name"] for p in config["package"] if p.get("release")}
        for path in Path("plugins").glob("*/Cargo.toml"):
            self.assertIn(tomllib.loads(path.read_text())["package"]["name"], enabled)

    def test_first_release_and_retry(self):
        from releases import plan
        self.assertEqual(plan("0.1.0", None, False), "0.1.0")
        self.assertIsNone(plan("0.1.0", "0.1.0", False))

    def test_shared_changes_and_explicit_bumps(self):
        from releases import plan
        self.assertEqual(plan("0.1.9", "0.1.9", True), "0.1.10")
        self.assertEqual(plan("0.2.0", "0.1.9", True), "0.2.0")
        with self.assertRaises(ValueError):
            plan("0.1.2", "0.1.9", True)

    def test_shared_inputs(self):
        from releases import inputs
        for panel in ("electronics", "crates"):
            self.assertIn("tools/panel/bridge.rs", inputs(panel))
        self.assertNotIn("tools/panel/bridge.rs", inputs("pio"))
        self.assertIn("tools/board-helper", inputs("electronics"))
        self.assertNotIn("tools/board-helper", inputs("crates"))
        self.assertIn("crates/pio-parser", inputs("pio"))

    def test_notes_only_contain_current_release(self):
        from releases import notes
        text = "## [Unreleased]\n\n## [0.2.0](url) - today\n\n### Added\n\n- One\n\n## [0.1.0]\n- Two"
        self.assertEqual(notes(text, "0.2.0"), "### Added\n\n- One")
        with self.assertRaises(ValueError):
            notes(text, "0.3.0")

    def test_recovery_only_rebuilds_unpublished_tags_at_head(self):
        from releases import recover
        self.assertTrue(recover("plugin-v1", {"plugin-v1"}, set()))
        self.assertFalse(recover("plugin-v1", {"plugin-v1"}, {"plugin-v1"}))
        self.assertFalse(recover("plugin-v1", {"plugin-v2"}, set()))
