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
        self.assertIn("tools/panel/panel.css", inputs("profiler"))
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

    def test_all_plugins_supply_versioned_whats_new(self):
        for path in Path("plugins").glob("*/plugin.toml"):
            with self.subTest(plugin=path.parent.name):
                manifest = tomllib.loads(path.read_text())
                self.assertEqual(manifest.get("change-notes-file"), "dist/whats-new.md")
                from releases import whats_new
                text = whats_new(path.parent)
                self.assertIn("## Version " + manifest["version"] + "\n", text)
                self.assertNotIn("## [Unreleased]", text)
                self.assertNotIn("Download `santoro-mariano.", text)
                if path.parent.name == "crates":
                    self.assertNotIn("Board Console", text)
                self.assertLessEqual(len(text.encode()), 256 * 1024)

    def test_whats_new_only_uses_the_packaged_version(self):
        from releases import render_notes
        log = "# Changelog\n\n## [Unreleased]\n\n## [1.1.0](url) - today\n\n### Fixed\n\n- Fixed selection.\n\n## [1.0.0]\n- Old"
        self.assertEqual(render_notes(log, "1.1.0"), "## Version 1.1.0\n\n### Fixed\n\n- Fixed selection.\n")
        with self.assertRaises(ValueError):
            render_notes(log, "1.2.0")

    def test_curated_notes_follow_the_version_bump(self):
        from releases import promote_notes, render_notes
        pending = "## [Unreleased]\n\n### Added\n\n- New option.\n\n## [1.0.0]\n- Old"
        generated = "## [Unreleased]\n\n## [1.1.0](url) - today\n\n- Generated subject\n\n## [1.0.0]\n- Old"
        self.assertIn("New option.", render_notes(pending, "1.0.0"))
        published = promote_notes(pending, generated, "1.1.0")
        self.assertEqual(published, generated.replace("- Generated subject", "### Added\n\n- New option."))
        self.assertEqual(promote_notes(published, generated, "1.1.0"), generated)
