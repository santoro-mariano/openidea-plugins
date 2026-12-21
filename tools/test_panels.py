import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class Panels(unittest.TestCase):
    def test_profiler_uses_primary_right_dock(self):
        import tomllib
        base = ROOT / "plugins/profiler"
        manifest = tomllib.loads((base / "plugin.toml").read_text())
        view, = manifest["contributes"]["views"]
        self.assertEqual(view["location"], "right")
        self.assertFalse(view.get("secondary", False))
        self.assertTrue((base / view["icon"]).is_file())
        self.assertIn("on-view:" + view["id"], manifest["activation"])

    def test_packages(self):
        import tomllib
        for name in ["electronics", "crates"]:
            base = ROOT / "plugins" / name
            manifest = tomllib.loads((base / "plugin.toml").read_text())
            view, = manifest["contributes"]["views"]
            self.assertEqual(view["location"], "bottom")
            self.assertTrue((base / view["web"]).is_file())
            self.assertIn("on-view:" + view["id"], manifest["activation"])
            caps = manifest["capabilities"]
            if name == "crates":
                self.assertEqual(manifest["engines"]["openidea"], "^1.24")
                self.assertEqual(set(caps["required"]), {"project.read", "process:cargo"})
                self.assertEqual(set(caps["optional"]), {"net:crates.io", "project.write"})
            else:
                self.assertEqual(set(caps["required"]), {"project.read", "process:openidea-board-helper"})

    def test_panel_has_uploader_and_device_options(self):
        html = (ROOT / "plugins/electronics/web/index.html").read_text()
        for name in ("provider", "target", "board", "option", "hint", "setup"):
            self.assertIn(f'id="{name}"', html)
        self.assertNotIn("RP2350 · BOOTSEL", html)


class PackageBrowser(unittest.TestCase):
    def test_board_console_identity(self):
        import tomllib
        base = ROOT / "plugins/electronics"
        manifest = tomllib.loads((base / "plugin.toml").read_text())
        view, = manifest["contributes"]["views"]
        self.assertEqual(manifest["id"], "santoro-mariano.electronics-toolkit")
        self.assertEqual(manifest["name"], "Board Console")
        self.assertEqual(view["title"], manifest["name"])
        self.assertEqual(view["icon"], "chip.svg")
        panel = (base / view["web"]).read_text()
        self.assertIn("<title>Board Console</title>", panel)
        self.assertIn("<strong>Board Console</strong", panel)
        for icon in [view["icon"], manifest["icon"]]:
            self.assertIn("M7 1.5V4", (base / icon).read_text())

    def test_sidebar_icons(self):
        import tomllib
        for name in ["electronics", "crates"]:
            base = ROOT / "plugins" / name
            manifest = tomllib.loads((base/"plugin.toml").read_text())
            icon = manifest["contributes"]["views"][0]["icon"]
            self.assertNotEqual(icon, manifest["icon"])
            svg = (base/icon).read_text()
            self.assertNotIn("<rect", svg)
            self.assertIn('stroke="var(--fg, currentColor)"', svg)

    def test_board_setup_leaves_chmod_optional(self):
        import tomllib
        base = ROOT / "plugins/electronics"
        caps = tomllib.loads((base / "plugin.toml").read_text())["capabilities"]
        self.assertIn("process:chmod", caps.get("optional", []))
        self.assertIn("process:chmod", caps["reasons"])
        html = (base / "web/index.html").read_text()
        for name in ("installHelper", "permissions", "helperPath", "helperSetup"):
            self.assertIn(f'id="{name}"', html)
