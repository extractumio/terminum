#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""The release key's public half (AC-86) into release-signers and install.sh, which every package
carries: installs and upgrades check a release's SHA256SUMS against it. The key itself is on the
Mac signer (scripts/mac_signer.py), whose `new-key` prints the line this takes; commit both files.

    python3 scripts/signing_key.py <file holding the public line>     (make signing-key PUB=<file>)
"""
import re
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
NAMESPACE = "terminum-release"


def signers_line(pub):
    return f'{NAMESPACE} namespaces="{NAMESPACE}" {" ".join(pub.split()[:2])}'


def write(pub):
    """The public key into release-signers and install.sh (they must say the same)."""
    line = signers_line(pub)
    signers = REPO / "release-signers"
    head = "".join(l for l in signers.read_text().splitlines(keepends=True) if l.startswith("#"))
    signers.write_text(head + line + "\n")
    sh = REPO / "scripts/install.sh"
    sh.write_text(re.sub(r"(?m)^SIGNERS='.*'$", f"SIGNERS='{line}'", sh.read_text()))


def fingerprint_of(key):
    """The SHA256 fingerprint of a public key line (`ssh-ed25519 AAAA… [comment]`); "" for none."""
    words = subprocess.run(["ssh-keygen", "-lf", "-"], input=key + "\n", capture_output=True, text=True).stdout.split()
    return words[1] if len(words) > 1 else ""


def fingerprint(signers=REPO / "release-signers"):
    """The release key's SHA256 fingerprint as `signers` names it (a release's signature is checked against that
    file, wherever the key is), for people who check the first install by hand."""
    lines = [line.split() for line in signers.read_text().splitlines() if line.strip() and not line.startswith("#")]
    starts = [i for i, word in enumerate(lines[0] if len(lines) == 1 else []) if word.startswith(("ssh-", "ecdsa-", "sk-"))]
    if not starts:
        sys.exit(f"{signers.name} must hold one line with the release key (make signing-key)")
    return fingerprint_of(" ".join(lines[0][starts[0]:starts[0] + 2]))


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: signing_key.py <file holding the public line> (the Mac signer's new-key prints it)")
    pub = Path(sys.argv[1]).read_text().strip()
    if not pub.startswith("ssh-ed25519 ") or not fingerprint_of(pub):
        sys.exit(f"{sys.argv[1]} holds no ed25519 public key")
    write(pub)
    print(f"release-signers and scripts/install.sh now name {fingerprint_of(pub)}: commit both.")


if __name__ == "__main__":
    main()
