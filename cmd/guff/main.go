// Command guff is the `go install` entry point for guff, the Rust-native
// golangci-lint-compatible Go linter.
//
// The real guff is a Rust binary distributed through GitHub Releases; this
// wrapper exists so Go developers can install and pin it with the toolchain
// they already have:
//
//	go install github.com/dakimura/guff/cmd/guff@latest
//	go get -tool github.com/dakimura/guff/cmd/guff@latest   # Go 1.24+
//
// On first run the wrapper downloads the release archive matching its own
// module version and the host GOOS/GOARCH, verifies the archive against the
// published SHA-256 checksum, and caches the extracted binary under
// os.UserCacheDir()/guff/<version>/. Later runs exec the cached binary
// after re-verifying its hash, so a tampered or truncated cache is
// re-downloaded rather than executed, and a warm cache keeps working
// offline. Arguments, standard streams, signals, and the exit code are
// passed through unchanged (on Unix the wrapper replaces itself via
// execve).
//
// Environment:
//
//	GUFF_VERSION          release tag to run (e.g. v0.10.0), overriding the
//	                      module version this wrapper was built from
//	GUFF_RELEASE_BASE_URL download base URL (default
//	                      https://github.com/dakimura/guff/releases/download);
//	                      for mirrors and tests
//	GUFF_CACHE_DIR        cache root override (default
//	                      os.UserCacheDir()/guff)
package main

import (
	"archive/tar"
	"archive/zip"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"runtime/debug"
	"strings"
	"time"
)

const (
	repo          = "dakimura/guff"
	defaultBase   = "https://github.com/dakimura/guff/releases/download"
	latestAPI     = "https://api.github.com/repos/dakimura/guff/releases/latest"
	binaryName    = "guff"
	hashFileName  = "guff.sha256"
	downloadLimit = 512 << 20 // release archives are ~10-30 MB; cap runaway reads
)

func main() {
	if err := run(); err != nil {
		fmt.Fprintf(os.Stderr, "guff: %v\n", err)
		os.Exit(1)
	}
}

func run() error {
	version, err := resolveVersion()
	if err != nil {
		return err
	}
	bin, err := ensureBinary(version)
	if err != nil {
		return err
	}
	return execBinary(bin, os.Args[1:])
}

// resolveVersion picks the release tag to run: $GUFF_VERSION, else the
// module version recorded in this binary's build info (`go install
// ...@v0.10.0` stamps it), else — for `go run` / local builds, whose
// version is "(devel)" — the latest GitHub release.
func resolveVersion() (string, error) {
	if v := os.Getenv("GUFF_VERSION"); v != "" {
		return normalizeTag(v), nil
	}
	if info, ok := debug.ReadBuildInfo(); ok {
		if v := info.Main.Version; v != "" && v != "(devel)" {
			return normalizeTag(v), nil
		}
	}
	return fetchLatestTag()
}

func normalizeTag(v string) string {
	v = strings.TrimSpace(v)
	if v != "" && !strings.HasPrefix(v, "v") {
		v = "v" + v
	}
	return v
}

func fetchLatestTag() (string, error) {
	client := &http.Client{Timeout: 30 * time.Second}
	req, err := http.NewRequest(http.MethodGet, latestAPI, nil)
	if err != nil {
		return "", err
	}
	req.Header.Set("Accept", "application/vnd.github+json")
	req.Header.Set("User-Agent", "guff-go-wrapper")
	resp, err := client.Do(req)
	if err != nil {
		return "", fmt.Errorf("resolve latest release: %w (set GUFF_VERSION to pin one)", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("resolve latest release: %s (set GUFF_VERSION to pin one)", resp.Status)
	}
	var rel struct {
		TagName string `json:"tag_name"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 1<<20)).Decode(&rel); err != nil {
		return "", fmt.Errorf("resolve latest release: %w", err)
	}
	if rel.TagName == "" {
		return "", fmt.Errorf("resolve latest release: empty tag_name in response")
	}
	return normalizeTag(rel.TagName), nil
}

// assetName is the release archive for a tag on the given platform,
// matching release.yml: guff_<version>_<os>_<arch>.tar.gz, .zip on Windows.
func assetName(tag, goos, goarch string) string {
	ext := "tar.gz"
	if goos == "windows" {
		ext = "zip"
	}
	return fmt.Sprintf("guff_%s_%s_%s.%s", strings.TrimPrefix(tag, "v"), goos, goarch, ext)
}

func binaryFileName(goos string) string {
	if goos == "windows" {
		return binaryName + ".exe"
	}
	return binaryName
}

func cacheRoot() (string, error) {
	if dir := os.Getenv("GUFF_CACHE_DIR"); dir != "" {
		return dir, nil
	}
	base, err := os.UserCacheDir()
	if err != nil {
		return "", fmt.Errorf("locate cache directory: %w (set GUFF_CACHE_DIR)", err)
	}
	return filepath.Join(base, "guff"), nil
}

// ensureBinary returns the path of a verified guff binary for tag,
// downloading and caching it first when the cache does not already hold a
// binary whose hash matches the record written at install time.
func ensureBinary(tag string) (string, error) {
	root, err := cacheRoot()
	if err != nil {
		return "", err
	}
	dir := filepath.Join(root, tag)
	bin := filepath.Join(dir, binaryFileName(runtime.GOOS))
	if cachedBinaryOK(bin, filepath.Join(dir, hashFileName)) {
		return bin, nil
	}
	if err := downloadAndInstall(tag, dir, bin); err != nil {
		return "", err
	}
	return bin, nil
}

// cachedBinaryOK reports whether bin exists and hashes to the value
// recorded next to it when it was installed from a verified archive.
func cachedBinaryOK(bin, hashFile string) bool {
	recorded, err := os.ReadFile(hashFile)
	if err != nil {
		return false
	}
	want := strings.ToLower(strings.TrimSpace(string(recorded)))
	got, err := hashFileSHA256(bin)
	if err != nil {
		return false
	}
	return got == want
}

func hashFileSHA256(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return "", err
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}

func downloadAndInstall(tag, dir, bin string) error {
	base := os.Getenv("GUFF_RELEASE_BASE_URL")
	if base == "" {
		base = defaultBase
	}
	asset := assetName(tag, runtime.GOOS, runtime.GOARCH)
	archiveURL := fmt.Sprintf("%s/%s/%s", strings.TrimSuffix(base, "/"), tag, asset)

	archive, err := download(archiveURL)
	if err != nil {
		return fmt.Errorf("download %s: %w", asset, err)
	}
	checksum, err := download(archiveURL + ".sha256")
	if err != nil {
		return fmt.Errorf("download %s.sha256: %w (refusing to install an unverified archive)", asset, err)
	}
	if err := verifyChecksum(archive, checksum); err != nil {
		return err
	}

	extracted, err := extractBinary(archive, asset)
	if err != nil {
		return err
	}

	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	// Write to a temp file in the same directory, then rename into place,
	// so a concurrent first run never observes a half-written binary.
	tmp, err := os.CreateTemp(dir, ".guff-*")
	if err != nil {
		return err
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)
	if _, err := tmp.Write(extracted); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Chmod(0o755); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	if err := os.Rename(tmpName, bin); err != nil {
		// On Windows, rename cannot replace a file another process has
		// open — the racing wrapper won; accept its binary if it verifies.
		if cachedBinaryOK(bin, filepath.Join(dir, hashFileName)) {
			return nil
		}
		return err
	}
	sum := sha256.Sum256(extracted)
	return os.WriteFile(filepath.Join(dir, hashFileName), []byte(hex.EncodeToString(sum[:])+"\n"), 0o644)
}

func download(url string) ([]byte, error) {
	client := &http.Client{Timeout: 15 * time.Minute}
	req, err := http.NewRequest(http.MethodGet, url, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", "guff-go-wrapper")
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("%s", resp.Status)
	}
	return io.ReadAll(io.LimitReader(resp.Body, downloadLimit))
}

// verifyChecksum checks archive against a sha256sum-format checksum file
// ("<hex>  <name>"), the format release.yml publishes.
func verifyChecksum(archive, checksumFile []byte) error {
	fields := strings.Fields(string(checksumFile))
	if len(fields) == 0 {
		return fmt.Errorf("empty checksum file")
	}
	want := strings.ToLower(fields[0])
	if len(want) != 64 {
		return fmt.Errorf("invalid SHA-256 checksum %q", fields[0])
	}
	if _, err := hex.DecodeString(want); err != nil {
		return fmt.Errorf("invalid SHA-256 checksum %q", fields[0])
	}
	sum := sha256.Sum256(archive)
	got := hex.EncodeToString(sum[:])
	if got != want {
		return fmt.Errorf("checksum verification failed\nexpected: %s\nactual:   %s", want, got)
	}
	return nil
}

// extractBinary pulls the guff executable out of a release archive. Only
// the entry whose base name is the binary is read, and it is returned as
// bytes — archive paths never reach the filesystem, so traversal entries
// are inert.
func extractBinary(archive []byte, asset string) ([]byte, error) {
	want := binaryFileName(runtime.GOOS)
	if strings.HasSuffix(asset, ".zip") {
		zr, err := zip.NewReader(bytes.NewReader(archive), int64(len(archive)))
		if err != nil {
			return nil, fmt.Errorf("open %s: %w", asset, err)
		}
		for _, f := range zr.File {
			if filepath.Base(f.Name) != want {
				continue
			}
			rc, err := f.Open()
			if err != nil {
				return nil, err
			}
			defer rc.Close()
			return io.ReadAll(io.LimitReader(rc, downloadLimit))
		}
		return nil, fmt.Errorf("%s did not contain %s", asset, want)
	}
	gz, err := gzip.NewReader(bytes.NewReader(archive))
	if err != nil {
		return nil, fmt.Errorf("open %s: %w", asset, err)
	}
	defer gz.Close()
	tr := tar.NewReader(gz)
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			return nil, fmt.Errorf("read %s: %w", asset, err)
		}
		if filepath.Base(hdr.Name) != want || hdr.Typeflag != tar.TypeReg {
			continue
		}
		return io.ReadAll(io.LimitReader(tr, downloadLimit))
	}
	return nil, fmt.Errorf("%s did not contain %s", asset, want)
}
