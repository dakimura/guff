// wrapperFunc's call and comparison rules (go-critic v0.15.0 rules.go), as
// ruleguard v0.4.5 / gogrep v0.5.0 match them. Every shape here was run
// through golangci-lint 2.16.0 with gocritic enable-all; the golden case
// gocritic-wrapperfunc pins the result.
//
//   - a rule's called function (`strings.Index`, `strings.Map`,
//     `draw.DrawMask`) is package-resolved, so an aliased import matches, but
//     not through parentheses;
//   - a name inside an argument (`unicode.ToTitle`, `image.Point{}`) is matched
//     as text: `u.ToTitle` does not match, a local variable named `unicode`
//     does;
//   - an integer literal matches by value (`0x0` is `0`, `- 1` is `-1`), a
//     named constant never does;
//   - a captured node longer than 95 bytes is cut to `<...>` in the message,
//     never in the fix.
package wrapperfunc

import (
	"bytes"
	"image"
	"image/draw"
	"net/http"
	str "strings"
	"strings"
	"sync"
	u "unicode"
	"unicode"
)

func containsShapes(s, t string, r rune, b, c []byte) []bool {
	return []bool{
		strings.Index(s, t) >= 0,
		strings.Index(s, t) != -1,
		strings.IndexAny(s, t) >= 0,
		strings.IndexAny(s, t) != -1,
		strings.IndexRune(s, r) >= 0,
		strings.IndexRune(s, r) != -1,
		bytes.Index(b, c) >= 0,
		bytes.Index(b, []byte("x")) != -1,
		bytes.IndexAny(b, t) >= 0,
		bytes.IndexAny(b, "xy") != -1,
		bytes.IndexRune(b, r) >= 0,
		bytes.IndexRune(b, 'x') != -1,
		str.Index(s, t) >= 0,
		(strings.Index(s, t)) >= 0,
		strings.Index(s, t) >= (0),
		0 <= strings.Index(s, t),
		strings.Index(s, t) > -1,
		strings.Index(s, t) == -1,
		strings.Index(s, t) < 0,
		strings.Index(s, t) >= 0x0,
		strings.Index(s, t) != - 1,
		strings.Index(s,t)>=0,
		strings.Index(s, "x") >= 0 && strings.Index(s, "y") != -1,
		strings.Index(strings.ToLower(s), strings.ToLower("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")) >= 0,
		strings.Index(s,
			t) >= 0,
		strings.Index(s, t /* c */) != -1,
		strings.LastIndex(s, t) >= 0,
		strings.IndexByte(s, 'x') >= 0,
	}
}

func inIf(s string) int {
	if strings.Index(s, "x") >= 0 {
		return 1
	}
	if i := strings.Index(s, "y"); i != -1 {
		return i
	}
	return 0
}

func mapShapes(s string, b []byte) {
	_ = strings.Map(unicode.ToTitle, s)
	_ = strings.Map(unicode.ToUpper, s)
	_ = strings.Map(unicode.ToLower, s)
	_ = bytes.Map(unicode.ToUpper, b)
	_ = bytes.Map(unicode.ToLower, b)
	_ = bytes.Map(unicode.ToTitle, b)
	_ = strings.Map(u.ToTitle, s)
	_ = bytes.Map(u.ToLower, b)
	_ = strings.Map((unicode.ToTitle), s)
	_ = bytes.Map(unicode.ToUpper, bytes.Repeat([]byte("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), 3))
	_ = strings.Map(unicode.ToTitle,
		s)
}

func drawShapes(dst draw.Image, r image.Rectangle, src image.Image, sp image.Point, m image.Image) {
	draw.DrawMask(dst, r, src, sp, nil, image.Point{}, draw.Over)
	draw.DrawMask(dst, r, src, sp, nil, image.Point{}, draw.Src)
	draw.DrawMask(dst, r, src, sp, m, image.Point{}, draw.Over)
	draw.DrawMask(dst, r, src, sp, nil, image.Point{0, 0}, draw.Over)
	draw.DrawMask(dst, r, src, sp, nil, image.ZP, draw.Over)
	draw.DrawMask(dst, r, src, sp, (nil), image.Point{}, draw.Over)
	draw.DrawMask(dst, r, src, sp, nil, image.Point{
	}, draw.Over)
}

const minusOne = -1

func existing(s string, b []byte, wg *sync.WaitGroup, buf *bytes.Buffer, n int) {
	_ = strings.SplitN(s, ",", -1)
	_ = strings.SplitN(s, ",", minusOne)
	_ = strings.SplitN(s, ",", - 1)
	_ = strings.SplitN(s, ",", -0x1)
	_ = str.SplitN(s, ",", -1)
	_ = strings.Replace(s, "a", "b", -1)
	_ = strings.Replace(s, "a", "b", minusOne)
	_ = strings.Replace(s, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", -1)
	_ = bytes.Replace(b, b, b, -1)
	_ = bytes.Replace(b, b, b, minusOne)
	_ = bytes.SplitN(b, []byte("."), -1)
	_ = bytes.SplitN(b, []byte("."), minusOne)
	wg.Add(-1)
	wg.Add(minusOne)
	wg.Add(- 1)
	buf.Truncate(0)
	buf.Truncate(0x0)
	_ = http.HandlerFunc(http.NotFound)
	_ = strings.Map(unicode2.ToTitle, s)
}

type u2 struct{}

func (u2) ToTitle(r rune) rune { return r }

var unicode2 u2

type fakeUnicode struct{}

func (fakeUnicode) ToTitle(r rune) rune { return r }

func shadowed(s string) string {
	unicode := fakeUnicode{}
	return strings.Map(unicode.ToTitle, s)
}

func valueReceivers(n int) {
	var wg sync.WaitGroup
	wg.Add(-1)
	wg.Add(minusOne)
	wg.Add(- 1)
	wg.Add(-0x1)
	var buf bytes.Buffer
	buf.Truncate(0)
	buf.Truncate(0x0)
	buf.Truncate(n)
	_ = (strings.SplitN)(str.Repeat("a", n), ",", -1)
	_ = strings.SplitN("a", ",", (-1))
}
