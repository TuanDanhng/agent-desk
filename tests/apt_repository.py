"""Offline signed metadata check with a temporary package and signing key."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class AptRepositoryTest(unittest.TestCase):
    def test_signature_checksums_and_external_download(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            home = root / "gnupg"
            home.mkdir(mode=0o700)
            env = dict(os.environ, GNUPGHOME=str(home))
            package = root / "package"
            (package / "DEBIAN").mkdir(parents=True)
            (package / "DEBIAN/control").write_text(
                "Package: agent-desk\nVersion: 0.4.0\nArchitecture: amd64\n"
                "Maintainer: Test <test@example.invalid>\nDepends: libc6\nInstalled-Size: 1\n"
                "Description: Temporary repository test\n")
            deb = root / "agent-desk_0.4.0_amd64.deb"
            subprocess.run(["dpkg-deb", "--build", str(package), str(deb)], check=True, capture_output=True)
            subprocess.run(["gpg", "--batch", "--pinentry-mode", "loopback", "--passphrase", "",
                            "--quick-generate-key", "Agent Desk Test", "ed25519", "sign", "1d"],
                           env=env, check=True, capture_output=True)
            result = subprocess.check_output(["gpg", "--with-colons", "--list-keys"], env=env, text=True)
            fingerprint = next(line.split(":")[9] for line in result.splitlines() if line.startswith("fpr:"))
            public = root / "key.asc"
            public.write_bytes(subprocess.check_output(["gpg", "--armor", "--export", fingerprint], env=env))
            site = root / "site"
            url = "https://github.com/TuanDanhng/agent-desk/releases/download/v0.4.0/" + deb.name
            subprocess.run(["python3", "-I", str(ROOT / "scripts/build-apt.py"), str(deb),
                            str(site), url, fingerprint, str(public)], env=env, check=True)
            release = site / "dists/preview"
            subprocess.run(["gpg", "--verify", str(release / "InRelease")], env=env, check=True, capture_output=True)
            index = release / "main/binary-amd64/Packages"
            self.assertIn("Filename: pool/main/a/agent-desk/" + deb.name, index.read_text())
            self.assertEqual(deb.read_bytes(), (site / "pool/main/a/agent-desk" / deb.name).read_bytes())
            self.assertIn("SHA256: " + hashlib.sha256(deb.read_bytes()).hexdigest(), index.read_text())
            self.assertEqual(public.read_bytes(), (site / "agent-desk.asc").read_bytes())
            subprocess.run(["gpgconf", "--kill", "gpg-agent"], env=env, check=False)


if __name__ == "__main__":
    unittest.main()
