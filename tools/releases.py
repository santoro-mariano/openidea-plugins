"""Plan GitHub releases after release-plz update, including shared panel code."""
import json
import re
import subprocess
import tomllib
from datetime import date
from pathlib import Path

OUT = Path("target/publish")


def run(*args):
    return subprocess.check_output(args, text=True).strip()


def inputs(folder):
    files = [f"plugins/{folder}", "LICENSE"]
    if folder in ("electronics", "crates"):
        files.extend(["tools/panel/bridge.js", "tools/panel/bridge.rs", "tools/panel/panel.css"])
    if folder == "electronics":
        files.append("tools/board-helper")
    if folder == "pio":
        files.append("crates/pio-parser")
    return files


def version_tuple(version):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError(f"Expected stable version, got {version}")
    return tuple(map(int, version.split(".")))


def plan(current, previous, changed):
    major, minor, patch = version_tuple(current)
    if previous is None or version_tuple(previous) < (major, minor, patch):
        return current
    if current != previous:
        raise ValueError(f"Version {current} behind {previous}")
    return f"{major}.{minor}.{patch + 1}" if changed else None


def notes(text, version):
    for section in re.split(r"^## ", text, flags=re.M):
        header, _, body = section.partition("\n")
        if header.startswith(f"[{version}]") and body.strip():
            return body.strip()
    raise ValueError(f"Missing changelog for {version}")


def recover(tag, head_tags, published):
    return tag in head_tags and tag not in published


def prepare():
    head_tags = set(run("git", "tag", "--points-at", "HEAD").splitlines())
    published = set(run("gh", "release", "list", "--limit", "100", "--exclude-drafts",
                        "--json", "tagName", "--jq", ".[].tagName").splitlines())
    OUT.mkdir(parents=True, exist_ok=True)
    tags = []
    builds = []
    for path in sorted(Path("plugins").glob("*/plugin.toml")):
        folder = path.parent.name
        manifest = tomllib.loads(path.read_text())
        package = tomllib.loads(path.with_name("Cargo.toml").read_text())["package"]
        name = package["name"]
        prefix = name + "-v"
        versions = [tag.removeprefix(prefix) for tag in
                    run("git", "tag", "--merged", "HEAD", "--list", prefix + "*").splitlines()]
        previous = max(versions, key=version_tuple, default=None)
        changed = previous and run("git", "diff", "--name-only", prefix + previous, "HEAD",
                                   "--", *inputs(folder))
        version = plan(package["version"], previous, changed)
        if version:
            tags.append(prefix + version)
        elif recover(prefix + previous, head_tags, published):
            version = previous
        else:
            continue
        changelog = path.with_name("CHANGELOG.md")
        if version != package["version"]:
            # Shared bridge changes live outside the Cargo package.
            text = changelog.read_text()
            marker = "## [Unreleased]"
            if marker not in text:
                raise ValueError(f"Missing {marker} in {changelog}")
            changes = run("git", "log", "--format=- %s", prefix + previous + "..HEAD",
                          "--", *inputs(folder))
            run("release-plz", "set-version", f"{name}@{version}")
            entry = f"{marker}\n\n## [{version}] - {date.today()}\n\n### Changed\n\n{changes}"
            changelog.write_text(text.replace(marker, entry, 1))
        tag = prefix + version
        body = notes(changelog.read_text(), version)
        if folder == "electronics":
            body += ("\n\n### Linux project host (x86-64)\n\n"
                     "Install the attached helper as `openidea-board-helper` on the host's "
                     "PATH and make it executable before opening Board Console.")
        (OUT / f"{tag}.md").write_text(body + "\n")
        builds.append(dict(folder=folder, tag=tag, title=f"{manifest['name']} v{version}",
                           asset=f"{manifest['id']}-{version}.oiplugin"))
    for folder in ("crates/pio-parser", "tools/board-helper"):
        pkg = tomllib.loads((Path(folder) / "Cargo.toml").read_text())["package"]
        version = pkg["version"]
        if version == {"workspace": True}:
            version = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]["package"]["version"]
        tag = f"{pkg['name']}-v{version}"
        if not run("git", "tag", "--list", tag):
            tags.append(tag)
    run("python3", "tools/plugin_versions.py", "--write")
    (OUT / "plan.json").write_text(json.dumps(dict(tags=tags, builds=builds), indent=2))
    print("Release tags:", *tags)


if __name__ == "__main__":
    prepare()
