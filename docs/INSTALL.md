# Install & uninstall

guff ships prebuilt binaries for macOS, Linux, and Windows (amd64 / arm64). A Go toolchain on `PATH` is required at runtime for package resolution.

## Quick install (recommended)

```bash
curl -sSfL https://raw.githubusercontent.com/dakimura/guff/main/scripts/install.sh | sh
```

Default location: `~/.local/bin/guff`. Put that directory on your `PATH`, then:

```bash
guff version
guff run ./...
```

Pin a version:

```bash
curl -sSfL https://raw.githubusercontent.com/dakimura/guff/main/scripts/install.sh \
  | sh -s -- -b ~/.local/bin v0.10.0
```

## Windows

In PowerShell:

```powershell
irm https://raw.githubusercontent.com/dakimura/guff/main/scripts/install.ps1 | iex
```

The installer downloads the release zip for your architecture, verifies its
SHA-256 checksum against the published `.sha256` asset (aborting without
installing anything on mismatch), and installs `guff.exe` to
`$HOME\.local\bin`. It prints the exact command to add that directory to
your `PATH` if it is not there yet.

Pin a version or choose the directory:

```powershell
.\install.ps1 -Version v0.10.0 -InstallDir C:\tools\guff
```

If your execution policy blocks the downloaded script, run it once with
`powershell -ExecutionPolicy Bypass -File .\install.ps1`, or use the manual
zip download below.

Then:

```powershell
guff version
guff run ./...
```

## Homebrew

```bash
brew tap dakimura/guff https://github.com/dakimura/guff
# Homebrew 5+ may ask you to trust the tap once:
#   brew trust dakimura/guff
brew install guff
```

Formula: [`Formula/guff.rb`](../Formula/guff.rb) (update shas on each release).

Uninstall: `brew uninstall guff` then optionally `brew untap dakimura/guff`.
## aqua

Draft registry package: [`packaging/aqua/guff.yaml`](../packaging/aqua/guff.yaml).

Until it lands in [aqua-registry](https://github.com/aquaproj/aqua-registry), either:

- open a registry PR using that YAML as the package body, or
- use the curl installer / Homebrew below.

After it is in the standard registry:

```yaml
# aqua.yaml
registries:
  - type: standard
    ref: v4.430.0 # use a tag that includes dakimura/guff

packages:
  - name: dakimura/guff@v0.10.0
```

```bash
aqua install
```

## mise

Prefer the curl installer or Homebrew until aqua-registry carries guff. Example pinned bootstrap in onboarding docs:

```bash
curl -sSfL https://raw.githubusercontent.com/dakimura/guff/main/scripts/install.sh \
  | sh -s -- -b "$HOME/.local/bin" v0.10.0
```

CI should use the GitHub Action or Docker image so local mise/aqua drift does not affect gates.

## Go install

If you already have a Go toolchain, install guff the Go way:

```bash
go install github.com/dakimura/guff/cmd/guff@latest
```

This installs a small wrapper binary. On first run it downloads the
release archive matching its own version and your OS/architecture,
verifies the published SHA-256 checksum, and caches the real binary under
your user cache directory (`~/.cache/guff/<version>/` on Linux,
`~/Library/Caches/guff/<version>/` on macOS, `%LocalAppData%\guff\<version>\`
on Windows). Later runs re-verify the cached binary's hash and exec it, so
they work offline and never run a tampered cache entry. Arguments, exit
codes, and signals pass through unchanged.

Pin guff as a project tool (Go 1.24+), so every contributor and CI job
runs the same version:

```bash
go get -tool github.com/dakimura/guff/cmd/guff@latest
go tool guff run ./...
```

`go get -tool` records the resolved version in your `go.mod`; bump it by
re-running the command with a newer tag. The wrapper module is versioned
in lockstep with guff releases, so any release tag from the wrapper's
first release onward can be pinned the same way.

Environment overrides: `GUFF_VERSION` (release tag to run, e.g.
`v0.10.0`), `GUFF_CACHE_DIR` (cache root), `GUFF_RELEASE_BASE_URL`
(download base URL, for mirrors).

Uninstall: `rm "$(go env GOPATH)/bin/guff"` (plus the cache directory
above, if you want it gone).

## GitHub Actions

```yaml
- uses: actions/setup-go@v5
  with:
    go-version: stable

- uses: dakimura/guff@v0.10.0
  with:
    args: run --out-format=github-actions ./...
```

Pin the tag rather than tracking `latest`: it saves an API round-trip on install
and keeps the analysis cache key stable. Cache behavior and matrix setups are in
[`CI.md`](CI.md).

## Docker

```bash
docker run --rm -v "$PWD":/app -w /app ghcr.io/dakimura/guff:0.10.0 run ./...
```

## cargo (from source)

Requires a Rust toolchain:

```bash
cargo install --git https://github.com/dakimura/guff --locked guff-lint
```

## Manual download

Release assets: <https://github.com/dakimura/guff/releases>

```bash
# example: darwin arm64
curl -fsSL -o guff.tgz \
  https://github.com/dakimura/guff/releases/download/v0.10.0/guff_0.10.0_darwin_arm64.tar.gz
curl -fsSL -o guff.tgz.sha256 \
  https://github.com/dakimura/guff/releases/download/v0.10.0/guff_0.10.0_darwin_arm64.tar.gz.sha256
shasum -a 256 -c guff.tgz.sha256
tar -xzf guff.tgz
install -m 755 guff ~/.local/bin/guff
```

Windows assets are zips (`guff_<version>_windows_amd64.zip` /
`guff_<version>_windows_arm64.zip`, each with a `.sha256`):

```powershell
Invoke-WebRequest https://github.com/dakimura/guff/releases/download/v0.10.0/guff_0.10.0_windows_amd64.zip -OutFile guff.zip
Invoke-WebRequest https://github.com/dakimura/guff/releases/download/v0.10.0/guff_0.10.0_windows_amd64.zip.sha256 -OutFile guff.zip.sha256
(Get-FileHash guff.zip -Algorithm SHA256).Hash.ToLowerInvariant() # compare with guff.zip.sha256
Expand-Archive guff.zip -DestinationPath $HOME\.local\bin
```

## Uninstall / rollback

### Binary from `install.sh`

```bash
curl -sSfL https://raw.githubusercontent.com/dakimura/guff/main/scripts/uninstall.sh | sh
# or: ./scripts/uninstall.sh -b ~/.local/bin
```

### Other installers

| How you installed | Uninstall |
|---|---|
| Homebrew | `brew uninstall guff` |
| aqua | `aqua rm guff` / remove from `aqua.yaml` |
| cargo | `cargo uninstall guff-lint` |
| `install.ps1` / manual zip | delete `guff.exe` from the install directory |
| Docker / Action | stop using the image / remove the workflow step |

### Project files

guff does **not** rewrite your config by default. Keep or delete:

- `.golangci.yml` / `.golangci.yaml` (unchanged; golangci-lint still works)
- `.guff.yml` / `.guff.yaml` (optional guff-specific config)

Clear the analysis cache:

```bash
guff cache clean
```

### CI rollback

1. Revert the workflow step to `golangci/golangci-lint-action` (or your previous command).
2. Keep the same `.golangci.yml` — no migration needed to go back.

## Updating the Homebrew formula after a release

1. Download each `*.tar.gz.sha256` from the GitHub Release.
2. Update `version`, `url`, and `sha256` in [`Formula/guff.rb`](../Formula/guff.rb).
3. Smoke-test:

```bash
brew tap dakimura/guff https://github.com/dakimura/guff
brew reinstall guff
guff version
```
