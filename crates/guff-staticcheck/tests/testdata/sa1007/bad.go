package main

import "net/url"

func main() {
	// One per error class net/url.Parse can return.
	url.Parse(":")
	url.Parse("cache_object:foo/bar")
	url.Parse("http://host:port/")
	url.Parse("http://host/%zz")
	url.Parse("http://h|st/")
	url.Parse("http://[::1/")
	url.Parse("http://x[::1]/")
	url.Parse("http://[12345::]/")
	url.Parse("http://us er@host/")
	// The message quotes the URL with %q, so an ill-formed byte has to come
	// back out as `\xff`. Folding it into U+FFFD first printed `\xef\xbf\xbd`.
	url.Parse("http://example.com/\x7f\xff")
	// urlstrictcolons (Go 1.26, on in golangci-lint v2.15.0's build): an
	// http/https host takes the *first* colon as the port separator. The
	// scheme is lower-cased first, so HTTP is strict too.
	url.Parse("http://h1:5432:5433/")
	url.Parse("https://h1:5432:5433/")
	url.Parse("HTTP://h1:5432:5433/")
	url.Parse("http://h::")
	url.Parse("http://h:80:")
	url.Parse("http://u@h:1:2/")
}
