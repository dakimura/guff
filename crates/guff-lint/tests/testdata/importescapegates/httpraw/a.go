// Package httpraw: net/http imported as a raw string literal.
package httpraw

import h `net/http`

func Get() int {
	resp, err := h.Get("http://example.com")
	if err != nil {
		return 0
	}
	return resp.StatusCode
}
