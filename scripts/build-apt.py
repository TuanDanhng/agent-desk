#!/usr/bin/env python3
"""Build a signed APT preview repository from a verified release package."""
import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess


def run(*args):
    return subprocess.check_output(args, text=True).strip()


def build(package, output, download_url, fingerprint, public_key):
    if not re.fullmatch(r"[0-9A-F]{40}", fingerprint):
        raise ValueError("Expected a complete signing-key fingerprint")
    if not download_url.startswith("https://github.com/TuanDanhng/agent-desk/releases/download/"):
        raise ValueError("Unexpected package download origin")
    fields = {}
    for field in ("Package", "Version", "Architecture", "Depends", "Installed-Size", "Description"):
        fields[field] = run("dpkg-deb", "--field", str(package), field)
    if fields["Package"] != "agent-desk" or fields["Architecture"] != "amd64":
        raise ValueError("Unexpected Debian package identity")
    contents = package.read_bytes()
    metadata = "".join(f"{key}: {value}\n" for key, value in fields.items())
    pool = output / "pool/main/a/agent-desk"
    pool.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(package, pool / package.name)
    metadata += f"Filename: pool/main/a/agent-desk/{package.name}\nSize: {len(contents)}\nSHA256: {hashlib.sha256(contents).hexdigest()}\n\n"
    target = output / "dists/preview/main/binary-amd64"
    target.mkdir(parents=True, exist_ok=True)
    (target / "Packages").write_text(metadata)
    with (target / "Packages.gz").open("wb") as stream:
        subprocess.run(["gzip", "-n", "-c", str(target / "Packages")], stdout=stream, check=True)
    release_dir = output / "dists/preview"
    release = subprocess.check_output([
        "apt-ftparchive", "-o", "APT::FTPArchive::Release::Origin=Agent Desk",
        "-o", "APT::FTPArchive::Release::Label=Agent Desk Preview",
        "-o", "APT::FTPArchive::Release::Suite=preview",
        "-o", "APT::FTPArchive::Release::Codename=preview",
        "-o", "APT::FTPArchive::Release::Architectures=amd64",
        "-o", "APT::FTPArchive::Release::Components=main", "release", ".",
    ], cwd=release_dir)
    (release_dir / "Release").write_bytes(release)
    for filename, mode in (("InRelease", "--clearsign"), ("Release.gpg", "--detach-sign")):
        subprocess.run(["gpg", "--batch", "--yes", "--local-user", fingerprint,
                        "--output", str(release_dir / filename), mode,
                        str(release_dir / "Release")], check=True)
    (output / "agent-desk.asc").write_bytes(public_key.read_bytes())
    (output / ".nojekyll").touch()
    (output / "index.html").write_text("""<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Agent Desk APT</title><body><h1>Agent Desk Preview APT repository</h1><p>Ubuntu 24.04 amd64. Preview packages are not stable releases.</p><p><a href="https://github.com/TuanDanhng/agent-desk/blob/main/docs/apt.md">Installation and signing-key verification</a></p><p><a href="agent-desk.asc">Repository public signing key</a></p></body></html>""")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("package", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("download_url")
    parser.add_argument("fingerprint")
    parser.add_argument("public_key", type=Path)
    args = parser.parse_args()
    build(args.package, args.output, args.download_url, args.fingerprint, args.public_key)
