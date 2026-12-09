// isHeadCall (bodyclose 8bb60b19bea4): a HEAD response has no body, so a call
// whose *static callee* is net/http.Head or (*net/http.Client).Head is not a
// response source. Measured against golangci-lint 2.16.0: the method value
// (`Head$bound`), the method expression (`Head$thunk`), a non-Client `Head`
// and this package's own `Head` still report; a func value of http.Head and a
// Client embedded by value do not.
package head

import "net/http"

type fakeClient struct{}

func (fakeClient) Head(url string) (*http.Response, error) { return nil, nil }

type wrapped struct{ http.Client }

// Head is a package-level function of this package, not net/http's.
func Head(url string) (*http.Response, error) { return http.Get(url) }

func methodValue() {
	c := &http.Client{}
	h := c.Head
	resp, err := h("http://example.com/")
	if err != nil {
		return
	}
	_ = resp.Header
}

func methodExpr() {
	c := &http.Client{}
	resp, err := (*http.Client).Head(c, "http://example.com/")
	if err != nil {
		return
	}
	_ = resp.Header
}

func funcValue() {
	h := http.Head
	resp, err := h("http://example.com/")
	if err != nil {
		return
	}
	_ = resp.Header
}

func notClient() {
	resp, err := fakeClient{}.Head("http://example.com/")
	if err != nil {
		return
	}
	_ = resp.Header
}

func localHead() {
	resp, err := Head("http://example.com/")
	if err != nil {
		return
	}
	_ = resp.Header
}

func embeddedValue() {
	var w wrapped
	resp, err := w.Head("http://example.com/")
	if err != nil {
		return
	}
	_ = resp.Header
}

func headThenGet() {
	_, _ = http.Head("http://example.com/")
	resp, err := http.Get("http://example.com/")
	if err != nil {
		return
	}
	_ = resp.Header
}
