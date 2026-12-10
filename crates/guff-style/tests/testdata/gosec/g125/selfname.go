package url

import "net/url"

// Upstream resolves a bare call by the *current package's* name through this
// file's imports, so in `package url` these are net/url's functions.
func JoinPath(b string, e ...string) (string, error) { return url.JoinPath(b, e...) } // G125

func PathEscape(s string) string { return url.PathEscape(s) }

func selfName(b, v string) {
	_, _ = JoinPath(b, v)                 // G125: local JoinPath counts as url.JoinPath
	_, _ = JoinPath(b, "lit")             // ok
	_, _ = url.JoinPath(b, PathEscape(v)) // ok: local PathEscape counts as the escaper
	_, _ = JoinPath(b, PathEscape(v))     // ok
}
