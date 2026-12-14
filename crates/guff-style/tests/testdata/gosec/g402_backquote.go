package p

// gosec `TrackImport` trims `"` only, so a backquoted import path is never
// `crypto/tls` and its `VersionTLSxx` selectors resolve to 0.

import tls `crypto/tls`

var backquoted = []*tls.Config{
	&tls.Config{MinVersion: tls.VersionTLS12},
	&tls.Config{MinVersion: tls.VersionTLS10},
	&tls.Config{MaxVersion: tls.VersionTLS12},
}
