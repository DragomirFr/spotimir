"""Makes a signed Spotimir release for Windows, and publishes it if asked.

    python packaging/windows/release.py             build it into dist/
    python packaging/windows/release.py --publish   and put it on GitHub

The version is Cargo.toml's: raise it first, or nobody is offered the update.
--publish releases what is committed and pushed, so do that before too.

Copies of Spotimir install an update only when checksums.txt carries a
signature made with the key in ~/.spotimir/update-signing-key.pem, whose
public half is assets/update-public-key.hex. Keep a backup of that file and
never commit it: without it, installed copies can't be updated again.
"""

import argparse
import hashlib
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
KEY = pathlib.Path.home() / ".spotimir" / "update-signing-key.pem"
REPOSITORY = "DragomirFr/spotimir"
TARGET = "x86_64-pc-windows-msvc"


def run(*command, **options):
    return subprocess.run([str(part) for part in command], check=True, **options)


def output(*command):
    return run(*command, cwd=ROOT, capture_output=True, text=True).stdout.strip()


def find(name, *places):
    found = shutil.which(name) or next(
        (str(place) for place in places if place.is_file()), None
    )
    return found or sys.exit(f"{name} is not installed")


def sign(openssl, manifest):
    """Signs the manifest, then checks it against the key the app carries."""
    signature = manifest.with_name(manifest.name + ".sig")
    run(openssl, "pkeyutl", "-sign", "-rawin", "-inkey", KEY,
        "-in", manifest, "-out", signature)
    raw = bytes.fromhex((ROOT / "assets/update-public-key.hex").read_text().strip())
    with tempfile.TemporaryDirectory() as folder:
        public = pathlib.Path(folder) / "public.der"
        # The fixed header of an Ed25519 public key, then the key itself.
        public.write_bytes(bytes.fromhex("302a300506032b6570032100") + raw)
        run(openssl, "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
            "-inkey", public, "-in", manifest, "-sigfile", signature)
    return signature


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--publish", action="store_true", help="create the GitHub release")
    parser.add_argument("--binary", type=pathlib.Path, help="use this release build")
    parser.add_argument("--notes", default="", help="what is new, for the release page")
    options = parser.parse_args()

    if not KEY.is_file():
        sys.exit(f"The signing key is missing: {KEY}")
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    version = re.search(r'^version = "(\d+\.\d+\.\d+)"', cargo, re.M).group(1)
    openssl = find("openssl", pathlib.Path(r"C:\Program Files\Git\mingw64\bin\openssl.exe"),
                   pathlib.Path(r"C:\Program Files\Git\usr\bin\openssl.exe"))
    programs = pathlib.Path(os.environ.get("LOCALAPPDATA", "")) / "Programs"
    iscc = find("ISCC", programs / "Inno Setup 6" / "ISCC.exe",
                pathlib.Path(r"C:\Program Files (x86)\Inno Setup 6\ISCC.exe"))
    commit = output("git", "rev-parse", "HEAD")
    if options.publish:
        if output("git", "status", "--porcelain"):
            sys.exit("Commit your changes first")
        run("git", "fetch", "--quiet", "origin", "main", cwd=ROOT)
        if output("git", "rev-parse", "origin/main") != commit:
            sys.exit("Push your commits first")

    binary = options.binary
    if binary is None:
        run("cargo", "build", "--release", "--locked", "--bin", "spotimir", "-j", "2", cwd=ROOT)
        target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
        binary = target / "release" / "spotimir.exe"
    binary = binary.resolve(strict=True)
    says = output(binary, "--version")
    if says.split()[-1:] != [version]:
        sys.exit(f"{binary} is {says!r}, not {version}")

    dist = ROOT / "dist" / f"v{version}"
    dist.mkdir(parents=True, exist_ok=True)
    run(iscc, "/Q", f"/DVersion={version}", "/DArch=x86_64", f"/DBinary={binary}",
        f"/DOutputDir={dist}", ROOT / "packaging/windows/spotimir.iss")
    setup = dist / f"spotimir-v{version}-{TARGET}-setup.exe"
    manifest = dist / "checksums.txt"
    digest = hashlib.sha256(setup.read_bytes()).hexdigest()
    manifest.write_bytes(f"{digest}  {setup.name}\n".encode())
    files = [setup, manifest, sign(openssl, manifest)]
    print(f"Spotimir {version} is ready in {dist}")

    if options.publish:
        run("gh", "release", "create", f"v{version}", *files, "--repo", REPOSITORY,
            "--target", commit, "--title", f"Spotimir {version}", "--notes", options.notes)


if __name__ == "__main__":
    main()
