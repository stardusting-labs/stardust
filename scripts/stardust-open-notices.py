#!/usr/bin/env python3
"""Append the locked Rust dependency notices for the stardust-open binaries."""

import argparse
import hashlib
import json
import subprocess
import sys
from pathlib import Path


def cargo_metadata():
    output = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        text=True,
    )
    return json.loads(output)


def binary_dependencies(metadata):
    packages = {package["id"]: package for package in metadata["packages"]}
    roots = [package["id"] for package in metadata["packages"] if package["name"] == "stardust-open"]
    if len(roots) != 1:
        raise RuntimeError("expected exactly one stardust-open package")

    edges = {}
    for node in metadata["resolve"]["nodes"]:
        edges[node["id"]] = [
            dependency["pkg"]
            for dependency in node["deps"]
            if any(kind.get("kind") != "dev" for kind in dependency.get("dep_kinds", []))
        ]

    seen = set()
    stack = [roots[0]]
    while stack:
        package_id = stack.pop()
        if package_id in seen:
            continue
        seen.add(package_id)
        stack.extend(edges.get(package_id, []))
    seen.remove(roots[0])
    return sorted(
        (packages[package_id] for package_id in seen),
        key=lambda package: (package["name"], package["version"]),
    )


def license_files(package):
    directory = Path(package["manifest_path"]).parent
    files = []
    for path in directory.iterdir():
        name = path.name.lower()
        if not path.is_file():
            continue
        if not any(part in name for part in ("license", "licence", "copying", "notice")):
            continue
        files.append((path.name, path.read_bytes()))
    return sorted(files)


def uses_apache_option(expression):
    return "Apache-2.0" in expression and "AND" not in expression


def indented(data):
    text = data.decode("utf-8", errors="replace").rstrip()
    return "\n".join(f"    {line}" if line else "" for line in text.splitlines())


def render(packages):
    apache_packages = []
    other_packages = []
    for package in packages:
        expression = package.get("license") or "unknown"
        if uses_apache_option(expression):
            apache_packages.append(package)
        else:
            other_packages.append(package)

    lines = [
        "## Rust dependency notices",
        "",
        "The `helloorbit`, `helloorbit-mcp`, and `helloorbit-action` binaries include",
        "the Rust packages listed below. The notices were generated from the locked",
        "dependency graph at release time.",
        "",
        "### Apache License 2.0 option",
        "",
        "For each package in this list, the Apache-2.0 option of its declared license",
        "applies. The full Apache License 2.0 text is in `LICENSE-APACHE`.",
        "",
        "| Package | Version | Declared license |",
        "| --- | --- | --- |",
    ]
    for package in apache_packages:
        lines.append(
            f"| {package['name']} | {package['version']} | {package.get('license') or 'unknown'} |"
        )

    file_groups = {}
    for package in other_packages:
        for filename, data in license_files(package):
            digest = hashlib.sha256(data).hexdigest()
            group = file_groups.setdefault(digest, {"data": data, "users": []})
            group["users"].append((package, filename))

    lines.extend(
        [
            "",
            "### Other license texts",
            "",
            "Each text below applies to the packages named with it.",
            "",
        ]
    )
    for group in sorted(
        file_groups.values(),
        key=lambda group: (group["users"][0][0]["name"], group["users"][0][1]),
    ):
        users = ", ".join(
            f"{package['name']} {package['version']} ({filename}; "
            f"{package.get('license') or 'unknown'})"
            for package, filename in group["users"]
        )
        lines.extend(
            [
                f"#### {users}",
                "",
                indented(group["data"]),
                "",
            ]
        )
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path, help="notice file to append")
    args = parser.parse_args()

    packages = binary_dependencies(cargo_metadata())
    if not packages:
        raise RuntimeError("stardust-open has no dependencies")
    with args.output.open("a", encoding="utf-8") as output:
        output.write("\n")
        output.write(render(packages))


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"could not write third-party notices: {error}", file=sys.stderr)
        sys.exit(1)