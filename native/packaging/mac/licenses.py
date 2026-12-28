#!/usr/bin/env python3
"""licenses.py <target> <out file>: the licences of everything that is built into the app.

Lean is built from many small libraries by other people. Their licences ask that the
licence text travels with every copy of the program. This writes them into one file:
which library, which version, which licence, and the texts, each text once however many
libraries use the same words.

  <target>    what the app is built for, for example aarch64-apple-darwin
  <out file>  where the list is written

It reads what cargo already has on disk and fetches nothing.
"""
import hashlib
import json
import os
import re
import subprocess
import sys

TEXT_FILE = re.compile(r"^(licen[sc]e|copying|notice|unlicense|copyright)", re.IGNORECASE)
TOO_BIG = 200_000  # a licence text is a few thousand letters; anything far larger is something else


def built_in(metadata):
    """Ids of the packages that end up inside the program: reached from the workspace's own
    packages over ordinary dependencies. Tools that only run while building are left out."""
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    seen, todo = set(), list(metadata["workspace_members"])
    while todo:
        package = todo.pop()
        if package in seen:
            continue
        seen.add(package)
        for dep in nodes[package]["deps"]:
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    return seen - set(metadata["workspace_members"])


def texts_of(folder):
    """The licence texts a package carries, as (file name, text)."""
    found = []
    for name in sorted(os.listdir(folder)):
        path = os.path.join(folder, name)
        if not TEXT_FILE.match(name) or not os.path.isfile(path) or os.path.getsize(path) > TOO_BIG:
            continue
        with open(path, encoding="utf-8", errors="replace") as file:
            found.append((name, file.read().strip()))
    return found


def main():
    if len(sys.argv) != 3:
        sys.exit("use: licenses.py <target> <out file>")
    target, out = sys.argv[1], sys.argv[2]
    native = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
    answer = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", target],
        cwd=native, capture_output=True, text=True,
    )
    if answer.returncode != 0:
        sys.exit("cargo metadata failed:\n" + answer.stderr)
    metadata = json.loads(answer.stdout)
    wanted = built_in(metadata)
    packages = sorted((p for p in metadata["packages"] if p["id"] in wanted), key=lambda p: (p["name"].lower(), p["version"]))

    by_text = {}   # hash of a text: [text, [who uses it]]
    without = []   # packages that carry no text of their own
    lines = []
    for package in packages:
        who = "%s %s" % (package["name"], package["version"])
        licence = package.get("license") or "see its own files"
        lines.append("%-44s %s" % (who, licence))
        texts = texts_of(os.path.dirname(package["manifest_path"]))
        if not texts:
            without.append((who, licence, package.get("repository") or ""))
        for name, text in texts:
            key = hashlib.sha256(" ".join(text.split()).encode()).hexdigest()
            by_text.setdefault(key, [text, []])[1].append("%s (%s)" % (who, name))

    with open(out, "w", encoding="utf-8") as file:
        file.write("Lean is built from these libraries. Thank you to everyone who wrote them.\n")
        file.write("Each line: the library, its version, the licence it is used under.\n")
        file.write("Where a library offers a choice (\"MIT OR Apache-2.0\"), Lean takes it under MIT,\n")
        file.write("or under Apache-2.0 when MIT is not among the choices.\n\n")
        file.write("\n".join(lines) + "\n")
        if without:
            file.write("\n\nThese carry no licence text in their package; the licence is the one named, and\n")
            file.write("its words are among the texts below or at the address given:\n\n")
            for who, licence, address in without:
                file.write("%-44s %-28s %s\n" % (who, licence, address))
        file.write("\n\nThe texts, each once.\n")
        for text, users in sorted(by_text.values(), key=lambda entry: (-len(entry[1]), entry[1][0])):
            file.write("\n" + "=" * 78 + "\n")
            file.write("Used by: " + ", ".join(users) + "\n")
            file.write("=" * 78 + "\n\n" + text + "\n")
    print("%d libraries, %d different texts, %d without a text of their own" % (len(packages), len(by_text), len(without)))


if __name__ == "__main__":
    main()
