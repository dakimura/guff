// Package std discards calls into the standard library. upstream infers
// purity from the bodies of every package it loads, std included, and imports
// the answer as a fact; guff reads the same answers from a vendored table
// (scripts/gen-purity-std.py). pureStdlib names only some of them.
package std

import (
	"encoding/hex"
	"math/bits"
	"net/http"
	"path"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"
)

// Inferred upstream: none of these is in pureStdlib.
func Inferred(s string, d time.Duration) {
	strings.ReplaceAll(s, "a", "b")
	strings.HasPrefix(s, "x")
	strings.CutSuffix(s, "y")
	http.StatusText(404)
	bits.LeadingZeros64(7)
	bits.TrailingZeros8(1)
	utf8.RuneLen('x')
	path.Base(s)
	hex.EncodedLen(3)
	strconv.FormatBool(true)
	d.Hours()
	time.Second.Round(d)
	http.NotFoundHandler()
}

// In pureStdlib: pure with or without inference.
func Tabled(s string, t time.Time) {
	strings.TrimSpace(s)
	t.Add(time.Second)
	time.Unix(0, 0)
}

// Not pure upstream: neighbours of the ones above.
func NotPure(s string, d time.Duration) {
	strconv.Itoa(1)
	strings.Index(s, "x")
	bits.TrailingZeros64(8)
	utf8.ValidString(s)
	path.Clean(s)
	d.String()
}

// A wrapper is pure when what it calls is: the std fact crosses one more
// package boundary.
func hasX(s string) bool { return strings.HasPrefix(s, "x") }

func status(c int) string { return http.StatusText(c) }

func itoa(i int) string { return strconv.Itoa(i) }

func Wrappers(s string) {
	hasX(s)
	status(500)
	itoa(1)
}
