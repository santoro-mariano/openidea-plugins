import argparse
import re
import sys
import tomllib
from pathlib import Path


def planned_update(cargo):
    manifest = cargo.with_name("plugin.toml")
    package = tomllib.loads(cargo.read_text())["package"]
    version = package.get("version")
    if not isinstance(version, str):
        raise ValueError(f"{cargo} needs its own package version")

    source = manifest.read_text()
    data = tomllib.loads(source)
    if data.get("version") == version:
        return None

    updated = re.sub(
        r'(?m)^([ \t]*version[ \t]*=[ \t]*)"[^"\n]*"',
        lambda match: f'{match[1]}"{version}"',
        source,
        count=1,
    )
    if tomllib.loads(updated) != {**data, "version": version}:
        raise ValueError(f"Cannot safely update the version in {manifest}")
    return manifest, version, updated


def main():
    parser = argparse.ArgumentParser(description="Check OpenIDEA versions against Cargo.")
    parser.add_argument("--write", action="store_true", help="Update plugin manifests")
    args = parser.parse_args()
    crates = sorted(Path("plugins").glob("*/Cargo.toml"))
    if not crates:
        sys.exit("Run this command from the workspace root")
    try:
        updates = [change for cargo in crates if (change := planned_update(cargo))]
    except (OSError, ValueError, KeyError) as error:
        sys.exit(str(error))

    for manifest, version, source in updates:
        if args.write:
            manifest.write_text(source)
            print(f"Updated {manifest} to {version}")
        else:
            print(f"{manifest} must match Cargo version {version}", file=sys.stderr)
    if updates and not args.write:
        sys.exit(1)


if __name__ == "__main__":
    main()
