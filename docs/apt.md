# Signed preview APT repository

For **Ubuntu 24.04 amd64**, Agent Desk provides a signed `preview` channel. Preview releases are alpha software, not a stable channel. No npm or Rust is needed on end-user machines.

## Add the repository once

Install the download/key tools:

```bash
sudo apt update
sudo apt install ca-certificates curl gnupg
```

Download the public key and inspect its fingerprint before trusting it:

```bash
curl -fsSLo /tmp/agent-desk.asc https://tuandanhng.github.io/agent-desk/agent-desk.asc
gpg --show-keys --with-fingerprint /tmp/agent-desk.asc
```

The complete expected fingerprint is:

```text
687E 8853 8997 1B31 C2A1 D410 AD60 9783 A126 6DDF
```

Compare all 40 hexadecimal characters with this document in the source repository, not just a short key ID. If they differ, stop. Initial trust depends on the integrity of the GitHub account and HTTPS distribution; downloading a key and metadata from the same site is not independent verification.

After checking the fingerprint:

```bash
gpg --batch --yes --dearmor --output /tmp/agent-desk-archive-keyring.gpg /tmp/agent-desk.asc
sudo install -m 644 /tmp/agent-desk-archive-keyring.gpg /usr/share/keyrings/agent-desk-archive-keyring.gpg
printf '%s\n' 'deb [arch=amd64 signed-by=/usr/share/keyrings/agent-desk-archive-keyring.gpg] https://tuandanhng.github.io/agent-desk preview main' | sudo tee /etc/apt/sources.list.d/agent-desk.list
sudo apt update
apt-cache policy agent-desk
sudo apt install agent-desk
```

No `apt-key`, `trusted=yes`, signature bypass, or global trusted key is used. The key is scoped to this source using `signed-by`.

## Upgrade later

```bash
sudo apt update
sudo apt install --only-upgrade agent-desk
```

If you installed an older `.deb` manually, APT recognizes the same `agent-desk` package and upgrades it when the preview version is newer. Close Agent Desk before upgrading. Data and keyring entries are preserved. APT still downloads a package; you no longer download it manually.

## Remove the source

```bash
sudo rm /etc/apt/sources.list.d/agent-desk.list
sudo rm /usr/share/keyrings/agent-desk-archive-keyring.gpg
sudo apt update
```

This does not uninstall the app or remove workspace data.

## Publishing and trust

GitHub Pages hosts the public key, signed metadata, and a `pool/` copy of the verified release package. Package SHA-256 is included in signed `Packages` metadata. The site currently indexes one selected preview to keep its size below GitHub Pages limits. Only the latest selected preview is indexed. The initial key expires in December 2028; rotate it before expiration and document new fingerprints explicitly. Private key material is stored in the repository's `APT_SIGNING_KEY` Actions secret, never in source control.

After the `Ubuntu release` workflow succeeds for a version tag pushed in this repository, GitHub starts `Publish preview APT` on the default branch (`main`). The APT workflow checks that the release is published and its tag still points to the verified commit before downloading, verifying, and signing package metadata. Failed or cancelled runs and manual Ubuntu builds do not publish APT updates. To retry APT separately, dispatch `Publish preview APT` from `main` with the published version tag.

Restrict repository write access and review workflow changes: anyone able to change signing workflows can potentially misuse the repository signing secret. Signature verification does not replace code review or establish production readiness.
