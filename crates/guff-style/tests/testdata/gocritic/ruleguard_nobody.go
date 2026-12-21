// ruleguard capture rendering (httpNoBody fix: template callee, source args) for go-critic's rules.go checkers (v0.15.0 on
// ruleguard v0.4.5 / gogrep v0.5.0): every `$x` and `$$` a Report or Suggest
// interpolates is the source as written, and a message (not a fix) cuts a
// capture longer than 95 bytes to its first 47 and last 48 bytes around
// `<...>`. Run through golangci-lint 2.16.0 with gocritic enable-all; the
// golden case gocritic-ruleguard-capture pins the result.

package rgcapture

import (
	"context"
	nh "net/http"
	"net/http/httptest"
)

func newRequests(ctx context.Context, u string) {
	_, _ = nh.NewRequest("GET", u+"/a", nil)
	_, _ = nh.NewRequestWithContext(ctx, "GET",
		u, nil)
	_ = httptest.NewRequest("GET", u, nil)
}
