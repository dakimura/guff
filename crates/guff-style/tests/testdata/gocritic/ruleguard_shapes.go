// ruleguard capture rendering (suggest-only rules, type and literal edges) for go-critic's rules.go checkers (v0.15.0 on
// ruleguard v0.4.5 / gogrep v0.5.0): every `$x` and `$$` a Report or Suggest
// interpolates is the source as written, and a message (not a fix) cuts a
// capture longer than 95 bytes to its first 47 and last 48 bytes around
// `<...>`. Run through golangci-lint 2.16.0 with gocritic enable-all; the
// golden case gocritic-ruleguard-capture pins the result.

package rgcapture

import (
	"bytes"
	"fmt"
	"io"
	"net/http"
	"regexp"
	"sort"
	"strings"
	"sync"
)

type H struct {
	AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength string
	BVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength []byte
	Re                                                                                             *regexp.Regexp
	Ints                                                                                           []int
}

type MyS string

func (m MyS) String() string { return string(m) }

type Named []int
type Alias = []int

const zeroConst = 0

func suggestOnly(h *H, b []byte, s string, w io.Writer) {
	_ = len(string(h.BVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength))
	_ = string(h.BVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength) == ""
	_ = string(b) == string(h.BVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength)
	_ = h.Re.Match([]byte(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength))
	_ = h.Re.FindAllIndex([]byte(s+"x"), 1+1)
	_ = strings.Compare(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength, s) == 0
	_ = strings.Compare(s+"a", s) == -1
}

func concat(h *H, s string) {
	_ = strings.Join([]string{h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength, s}, "")
	_ = strings.Join([]string{s+"a", s}, "-"+"-")
}

func fprint(w io.Writer, h *H) {
	_, _ = io.WriteString(w, fmt.Sprintf("%s-%s", h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength, "x"))
}

func nobody(u string) {
	_, _ = http.NewRequest("GET", u+"/a", nil)
}

func sorting(xs []string) {
	xs = sort.StringSlice(xs)
}

func types(ms MyS, n Named, a Alias, arr [3]int, m map[int]int, f func() []int) {
	_ = "abc"[:]
	_ = ms[:]
	_ = n[:]
	_ = a[:]
	_ = arr[:]
	arr2 := arr[:]
	_ = arr2
	_ = n[len(n)]
	_ = a[len(a)]
	_ = m[len(m)]
	const cs = "abc"
	_ = cs
	_ = f()[len(f())]
	_ = len("abc") == 0
	_ = len(ms) == 0
	_ = fmt.Sprint(ms)
	_ = fmt.Sprint("abc")
	_ = fmt.Sprintf(`%s`, ms)
}

func literals(x int, s string) {
	_ = bytes.Repeat([]byte{zeroConst}, 3)
	_ = bytes.Repeat([]uint8{0}, 3)
	_ = bytes.Repeat([]byte{'\x00'}, 3)
	_ = len(s) >= 0x0
	x = x + 0x1
	x = x - 1_0
	_ = x
	_, _ = regexp.Compile(`a\d+`)
	_ = bytes.HasPrefix([]byte("x"), []byte(s))
	_ = strings.ToLower(s) == ("abc")
	_ = (strings.ToLower(s)) == "abc"
}

func locks(mu *sync.Mutex, m *sync.Map) {
	mu.Lock()
	defer (mu).Lock()
	var mm sync.Map
	_, ok := (&mm).Load(1)
	if ok {
		(&mm).Delete(1)
	}
}

func multiline(h *H, s string) {
	_ = strings.Index(string(
		h.BVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength),
		s)
	_ = fmt.Sprint(s +
		"x")
}

type StrAlias = string
type BytesAlias = []byte

type PtrStringer struct{ n int }

func (p *PtrStringer) String() string { return "" }

func reviewEdges(sa StrAlias, ba BytesAlias, b []byte, ms MyS, re *regexp.Regexp, f func() []byte, s string) {
	_ = len(sa) == 0
	_ = sa[:]
	_ = fmt.Sprint(sa)
	_ = []rune(sa)[0]
	var v PtrStringer
	_ = fmt.Sprint(&v)
	_ = strings.Join([]string{s, s}, ``)
	_ = strings.Join([]string{s, s, s}, ``)
	_ = re.Match([]byte(ms))
	_ = re.Match([]uint8(s))
	var dst []byte
	copy(dst, []uint8(s))
	_ = strings.Index(string(f()), "x")
	_ = strings.Index(string(b), strings.TrimSpace(s))
	_ = string(ba) == ""
	_ = s[(strings.Index(s, "x")):]
	_ = s[strings.Index(s, "x"):]
}
