package main

import (
	"archive/tar"
	"archive/zip"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync/atomic"
	"testing"
)

func TestNormalizeTag(t *testing.T) {
	for in, want := range map[string]string{
		"v0.10.0":  "v0.10.0",
		"0.10.0":   "v0.10.0",
		" v1.2.3 ": "v1.2.3",
		"":         "",
	} {
		if got := normalizeTag(in); got != want {
			t.Errorf("normalizeTag(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestAssetName(t *testing.T) {
	for _, tc := range []struct{ tag, goos, goarch, want string }{
		{"v0.10.0", "linux", "amd64", "guff_0.10.0_linux_amd64.tar.gz"},
		{"v0.10.0", "darwin", "arm64", "guff_0.10.0_darwin_arm64.tar.gz"},
		{"v0.10.0", "windows", "amd64", "guff_0.10.0_windows_amd64.zip"},
		{"v1.2.3", "windows", "arm64", "guff_1.2.3_windows_arm64.zip"},
	} {
		if got := assetName(tc.tag, tc.goos, tc.goarch); got != tc.want {
			t.Errorf("assetName(%q, %q, %q) = %q, want %q", tc.tag, tc.goos, tc.goarch, got, tc.want)
		}
	}
}

func TestVerifyChecksum(t *testing.T) {
	archive := []byte("archive bytes")
	sum := sha256.Sum256(archive)
	good := []byte(fmt.Sprintf("%s  guff_0.10.0_linux_amd64.tar.gz\n", hex.EncodeToString(sum[:])))
	if err := verifyChecksum(archive, good); err != nil {
		t.Errorf("valid checksum rejected: %v", err)
	}
	// Uppercase hex and CRLF line endings (Windows-produced files) parse too.
	upper := []byte(strings.ToUpper(hex.EncodeToString(sum[:])) + "  guff.zip\r\n")
	if err := verifyChecksum(archive, upper); err != nil {
		t.Errorf("uppercase checksum rejected: %v", err)
	}
	tampered := []byte(strings.Repeat("0", 64) + "  guff.zip\n")
	if err := verifyChecksum(archive, tampered); err == nil {
		t.Error("tampered checksum accepted")
	}
	for _, bad := range [][]byte{[]byte(""), []byte("not-a-hash\n"), []byte("abcd  guff.zip\n")} {
		if err := verifyChecksum(archive, bad); err == nil {
			t.Errorf("malformed checksum %q accepted", bad)
		}
	}
}

func TestResolveVersionEnv(t *testing.T) {
	t.Setenv("GUFF_VERSION", "0.10.0")
	got, err := resolveVersion()
	if err != nil {
		t.Fatal(err)
	}
	if got != "v0.10.0" {
		t.Errorf("resolveVersion() = %q, want v0.10.0", got)
	}
}

// makeArchive builds a release archive for this platform holding payload as
// the guff binary.
func makeArchive(t *testing.T, payload []byte) []byte {
	t.Helper()
	name := binaryFileName(runtime.GOOS)
	var buf bytes.Buffer
	if runtime.GOOS == "windows" {
		zw := zip.NewWriter(&buf)
		w, err := zw.Create(name)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := w.Write(payload); err != nil {
			t.Fatal(err)
		}
		if err := zw.Close(); err != nil {
			t.Fatal(err)
		}
		return buf.Bytes()
	}
	gz := gzip.NewWriter(&buf)
	tw := tar.NewWriter(gz)
	if err := tw.WriteHeader(&tar.Header{Name: name, Mode: 0o755, Size: int64(len(payload))}); err != nil {
		t.Fatal(err)
	}
	if _, err := tw.Write(payload); err != nil {
		t.Fatal(err)
	}
	if err := tw.Close(); err != nil {
		t.Fatal(err)
	}
	if err := gz.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

// releaseServer serves one fake release (archive + checksum) and counts
// archive downloads.
func releaseServer(t *testing.T, payload []byte, checksumOverride string) (*httptest.Server, *atomic.Int32) {
	t.Helper()
	archive := makeArchive(t, payload)
	sum := sha256.Sum256(archive)
	checksum := fmt.Sprintf("%s  %s\n", hex.EncodeToString(sum[:]), assetName("v0.10.0", runtime.GOOS, runtime.GOARCH))
	if checksumOverride != "" {
		checksum = checksumOverride
	}
	var hits atomic.Int32
	assetPath := "/v0.10.0/" + assetName("v0.10.0", runtime.GOOS, runtime.GOARCH)
	mux := http.NewServeMux()
	mux.HandleFunc(assetPath, func(w http.ResponseWriter, r *http.Request) {
		hits.Add(1)
		w.Write(archive)
	})
	mux.HandleFunc(assetPath+".sha256", func(w http.ResponseWriter, r *http.Request) {
		w.Write([]byte(checksum))
	})
	return httptest.NewServer(mux), &hits
}

func TestEnsureBinaryDownloadsVerifiesAndCaches(t *testing.T) {
	payload := []byte("fake guff binary")
	srv, hits := releaseServer(t, payload, "")
	defer srv.Close()
	t.Setenv("GUFF_RELEASE_BASE_URL", srv.URL)
	t.Setenv("GUFF_CACHE_DIR", t.TempDir())

	bin, err := ensureBinary("v0.10.0")
	if err != nil {
		t.Fatal(err)
	}
	got, err := os.ReadFile(bin)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(got, payload) {
		t.Errorf("cached binary = %q, want %q", got, payload)
	}
	if hits.Load() != 1 {
		t.Errorf("archive downloads = %d, want 1", hits.Load())
	}

	// Second call serves from cache without touching the network.
	if _, err := ensureBinary("v0.10.0"); err != nil {
		t.Fatal(err)
	}
	if hits.Load() != 1 {
		t.Errorf("archive downloads after cache hit = %d, want 1", hits.Load())
	}
}

func TestEnsureBinaryRejectsTamperedChecksum(t *testing.T) {
	srv, _ := releaseServer(t, []byte("fake guff binary"), strings.Repeat("0", 64)+"  guff.zip\n")
	defer srv.Close()
	cacheDir := t.TempDir()
	t.Setenv("GUFF_RELEASE_BASE_URL", srv.URL)
	t.Setenv("GUFF_CACHE_DIR", cacheDir)

	if _, err := ensureBinary("v0.10.0"); err == nil {
		t.Fatal("tampered checksum accepted")
	}
	bin := filepath.Join(cacheDir, "v0.10.0", binaryFileName(runtime.GOOS))
	if _, err := os.Stat(bin); !os.IsNotExist(err) {
		t.Errorf("binary installed despite checksum failure (stat err = %v)", err)
	}
}

func TestEnsureBinaryHealsCorruptedCache(t *testing.T) {
	payload := []byte("fake guff binary")
	srv, hits := releaseServer(t, payload, "")
	defer srv.Close()
	t.Setenv("GUFF_RELEASE_BASE_URL", srv.URL)
	t.Setenv("GUFF_CACHE_DIR", t.TempDir())

	bin, err := ensureBinary("v0.10.0")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(bin, []byte("corrupted"), 0o755); err != nil {
		t.Fatal(err)
	}
	if _, err := ensureBinary("v0.10.0"); err != nil {
		t.Fatal(err)
	}
	if hits.Load() != 2 {
		t.Errorf("archive downloads = %d, want 2 (corrupt cache re-downloaded)", hits.Load())
	}
	got, err := os.ReadFile(bin)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(got, payload) {
		t.Errorf("healed binary = %q, want %q", got, payload)
	}
}
