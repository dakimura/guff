package main

import (
	"bytes"
	"strings"
)

func f(s string, b []byte) {
	if strings.Index(s, "x") != -1 {
	}
	if strings.Index(s, "x") == -1 {
	}
	if strings.IndexRune(s, 'x') > -1 {
	}
	if bytes.Index(b, []byte("x")) >= 0 {
	}
	// The fix Message renders the callee as written: strings.IndexAny,
	// bytes.IndexRune, bytes.IndexAny.
	if strings.IndexAny(s, "xy") != -1 {
	}
	if bytes.IndexRune(b, 'x') == -1 {
	}
	if bytes.IndexAny(b, "x") >= 0 {
	}
}
