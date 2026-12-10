package p

import (
	"fmt"
	"net/url"
	neturl "net/url"
	"os"
	"strings"
)

const apiVersion = "v1"

type client struct {
	base *url.URL
	val  url.URL
}

func mustParse(s string) *url.URL {
	u, _ := url.Parse(s)
	return u
}

func pkgForm(base, v string, parts []string) {
	_, _ = url.JoinPath(base, "a", "b")                     // ok: literals
	_, _ = url.JoinPath(base, v)                            // G125
	_, _ = url.JoinPath(v)                                  // ok: base only
	_, _ = url.JoinPath(base, url.PathEscape(v))            // ok
	_, _ = url.JoinPath(base, url.QueryEscape(v))           // G125
	_, _ = url.JoinPath(base, "a"+v)                        // G125
	_, _ = url.JoinPath(base, url.PathEscape(v)+"/x")       // ok
	_, _ = url.JoinPath(base, "x-"+url.PathEscape(v)+"-y")  // ok
	_, _ = url.JoinPath(base, (v))                          // G125
	_, _ = url.JoinPath(base, ("lit"))                      // ok
	_, _ = url.JoinPath(base, (url.PathEscape(v)))          // ok
	_, _ = url.JoinPath(base, apiVersion, "users")          // ok: named const
	_, _ = url.JoinPath(base, os.DevNull)                   // ok: other-package const
	_, _ = url.JoinPath(base, apiVersion+"/"+otherFileConst) // ok
	_, _ = url.JoinPath(base, v, os.Args[1], v)             // G125 once
	_, _ = url.JoinPath(base, fmt.Sprint(v))                // G125
	_, _ = url.JoinPath(base, strings.ToLower("ABC"))       // G125: call, not constant
	_, _ = url.JoinPath(base, string(rune(65)))             // ok: constant conversion
	_, _ = url.JoinPath(base, parts...)                     // G125
	_, _ = url.JoinPath(base, "a", v+"b")                   // G125
	_, _ = neturl.JoinPath(base, v)                         // G125: alias
	_, _ = neturl.JoinPath(base, neturl.PathEscape(v))      // ok: alias escaper
	_, _ = url.JoinPath(base, neturl.PathEscape(v))         // ok
	_, _ = url.JoinPath(base, otherFileVar)                 // G125
	_, _ = url.JoinPath(base, url.PathEscape(v)+v)          // G125
}

func methodForm(v string, us []*url.URL, c *client) {
	u, _ := url.Parse("https://example.com")
	_ = u.JoinPath(v)                        // G125: *url.URL var
	_ = u.JoinPath("a", "b")                 // ok
	_ = u.JoinPath(url.PathEscape(v))        // ok
	_ = u.JoinPath()                         // ok: no elements
	var w url.URL
	_ = w.JoinPath(v)                        // G125: url.URL value
	_ = c.base.JoinPath(v)                   // G125: field selector
	_ = c.val.JoinPath(v)                    // G125: value field
	_ = new(url.URL).JoinPath(v)             // G125: new(T)
	_ = mustParse("x").JoinPath(v)           // G125: same-file func result
	_ = mustParse("x").JoinPath("lit")       // ok
	_ = us[0].JoinPath(v)                    // silent upstream: index receiver
	_ = u.ResolveReference(u).JoinPath(v)    // silent upstream: method-call receiver
	_ = otherFileURL.JoinPath(v)             // silent upstream: Obj nil (other file)
	_ = (u).JoinPath(v)                      // silent upstream: paren receiver
	_ = otherFileFunc().JoinPath(v)          // silent upstream? other-file func
	f := u.JoinPath
	_ = f(v)                                 // silent: not a selector call
}

func shadowed(s, v string) {
	url, _ := url.Parse(s)
	_ = url.JoinPath(v) // G125: shadowing var of *url.URL
	_ = url.JoinPath("lit")
}
