package p

// G402 below Go 1.18 (gosec v2.30.0 `isSafeDefault` is false): a MinVersion
// that resolves to 0 — written as 0, or not resolvable at all — is "too low"
// instead of the TLS 1.2 default, and MaxVersion is then never looked at.
// golangci-lint hands gosec `run.go`, here the go.mod's `go 1.17`.

import "crypto/tls"

func go117(param uint16, f func() uint16, cfg *tls.Config) []*tls.Config {
	cfg.MinVersion = 0
	cfg.MinVersion = param
	cfg.MinVersion = tls.VersionTLS12
	cfg.MaxVersion = 0
	cfg.MaxVersion = tls.VersionTLS12
	return []*tls.Config{
		&tls.Config{MinVersion: 0},
		&tls.Config{MinVersion: param},
		&tls.Config{MinVersion: f()},
		&tls.Config{MinVersion: tls.VersionSSL30},
		&tls.Config{MinVersion: (tls.VersionTLS12)},
		&tls.Config{MinVersion: tls.VersionTLS12},
		&tls.Config{MinVersion: tls.VersionTLS10},
		&tls.Config{MinVersion: 0, MaxVersion: tls.VersionTLS10},
		&tls.Config{MinVersion: tls.VersionTLS13, MaxVersion: 0},
		&tls.Config{MaxVersion: 0},
		&tls.Config{MaxVersion: tls.VersionTLS12},
		&tls.Config{ServerName: "example.com"},
	}
}
