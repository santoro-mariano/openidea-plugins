import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class Panels(unittest.TestCase):
    def test_marketplace_icons_share_graphite_palette(self):
        import tomllib
        import xml.etree.ElementTree as ET

        def shapes(elements):
            return tuple(ET.canonicalize(ET.tostring(el), strip_text=True) for el in elements)

        template = ET.parse(ROOT / "branding" / "icon.svg").getroot()
        background = shapes(template[:3])
        symbols = {shapes(template[3:]): "template"}
        manifests = sorted((ROOT / "plugins").glob("*/plugin.toml"))
        self.assertTrue(manifests)
        for file in manifests:
            with self.subTest(plugin=file.parent.name):
                manifest = tomllib.loads(file.read_text(encoding="utf-8"))
                svg = ET.parse(file.parent / manifest["icon"]).getroot()
                self.assertEqual(svg.tag, template.tag)
                self.assertEqual(svg.attrib, template.attrib)
                self.assertEqual(shapes(svg[:3]), background)
                colors = {
                    el.get(key) for shape in svg[3:] for el in shape.iter()
                    for key in ("stroke", "fill") if key in el.attrib
                }
                self.assertTrue({"#ff8752", "#f5f6ff"} <= colors)
                self.assertFalse(colors - {"none", "#232633", "#ff8752", "#f5f6ff"})
                symbol = shapes(svg[3:])
                self.assertNotIn(symbol, symbols, f"Symbol already used by {symbols.get(symbol)}")
                symbols[symbol] = file.parent.name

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

    def test_crates_package_content(self):
        import re
        import tomllib
        base = ROOT / "plugins/crates"
        web = base / "web"
        makefile = (ROOT / "Makefile").read_text(encoding="utf-8")
        assets = set(re.search(r"^crates: panel_assets = (.*)$", makefile, re.M)[1].split())
        recipe = re.search(r"^\tcp (.*) plugins/\$@/web/$", makefile, re.M)[1]
        copied = set(re.findall(r"tools/panel/([\w.-]+)", recipe))
        manifest = tomllib.loads((base / "plugin.toml").read_text(encoding="utf-8"))
        contributes = manifest["contributes"]
        used = [entry["web"] for entry in contributes["views"] + contributes["dialogs"]]
        for page in sorted(web.glob("*.html")):
            html = page.read_text(encoding="utf-8")
            self.assertNotIn("mock.js", html, page.name)
            used += ["web/" + link for link in re.findall(r'\b(?:src|href)="([^"#]+)"', html)]
        for path in used:
            with self.subTest(used=path):
                self.assertTrue((base / path).is_file() or Path(path).name in copied)
        for file in web.iterdir():
            with self.subTest(file=file.name):
                self.assertNotIn(file.name, {"mock.js", "app.html"})
                self.assertTrue(file.suffix in {".html", ".css", ".js"} or f"web/{file.name}" in assets)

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
        self.assertIn("M7 1.5V4", (base / view["icon"]).read_text())
        self.assertEqual((base / manifest["icon"]).read_text().count("M36 17V27M50 17V27M64 17V27"), 4)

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
