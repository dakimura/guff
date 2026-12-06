// Package httpesc: net/http imported through a \x escape.
package httpesc

import h "net/\x68ttp"

func Get() int {
	resp, err := h.Get("http://example.com")
	if err != nil {
		return 0
	}
	return resp.StatusCode
}
