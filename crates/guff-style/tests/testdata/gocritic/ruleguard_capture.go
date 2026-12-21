// ruleguard capture rendering for go-critic's rules.go checkers (v0.15.0 on
// ruleguard v0.4.5 / gogrep v0.5.0): every `$x` and `$$` a Report or Suggest
// interpolates is the source as written, and a message (not a fix) cuts a
// capture longer than 95 bytes to its first 47 and last 48 bytes around
// `<...>`. Run through golangci-lint 2.16.0 with gocritic enable-all; the
// golden case gocritic-ruleguard-capture pins the result.

package rgcapture

import (
	"bytes"
	"flag"
	"fmt"
	"os"
	"regexp"
	"strings"
	"sync"
	"time"
)

type S struct{ name string }

func (s S) String() string { return s.name }

type Holder struct {
	AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength string
	Bs                                                                                             []byte
	Items                                                                                          []int
	Mu                                                                                             sync.Mutex
	RW                                                                                             sync.RWMutex
	M                                                                                              sync.Map
	T                                                                                              time.Time
}

func longName(h *Holder) string { return h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength }

func redundant(h *Holder, s S) {
	_ = fmt.Sprint(s)
	_ = fmt.Sprint((s))
	_ = fmt.Sprintf("%s", h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength)
	_ = fmt.Sprint(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength+"x")
}

func decodeRune(h *Holder) {
	_ = []rune(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength)[0]
	_ = []rune("a"+"b")[0]
}

func sloppy(h *Holder) {
	_ = len(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength) <= 0
	_ = len(h.Items)<=0
	_ = len(h.Items) >= 0
	_ = len( h.Items ) < 0
}

func swap(a, b int) {
	tmp := a
	a = b
	b = tmp
	_, _ = a, b
}

func swTrue(x int) {
	switch x:=x+1; true {
	default:
		_ = x
	}
}

func flags() {
	_ = *flag.Bool("averyveryverylongflagnamethatgoesonandonandonforalongtimetoexceedninetyfivebytes", false, "u")
	_ = *flag.Int("n",0,"u")
}

func empty(h *Holder, s string) {
	_ = len(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength) != 0
	_ = len(s+"x") > 0
	_ = len(s) == 0
}

func xbytes(dst []byte, h *Holder, s string) {
	copy(dst, []byte(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength))
	copy(dst, []byte(s+"x"))
}

func idxAlloc(h *Holder, s string) {
	_ = strings.Index(string(h.Bs), h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength)
	_ = strings.Index(string(h.Bs), s+"x")
}

const longPat = "averyveryverylongpatternnamethatgoesonandonandonforalongtimetoexceedninetyfivebytesinlen"

func reMust() {
	_, _ = regexp.Compile("averyveryverylongpatternnamethatgoesonandonandonforalongtimetoexceedninetyfivebytesinlength")
	_, _ = regexp.Compile("a"+"b")
	_, _ = regexp.CompilePOSIX(longPat+longPat)
}

func assign(h *Holder, x, y int) {
	x = x+1
	x = x + (y*2)
	h.Items[0] = h.Items[0] + len(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength)
	_ = x
}


func writeByte(b *bytes.Buffer, h *Holder) {
	b.WriteRune('x')
	(b).WriteRune( 'y' )
}

func dup(h *Holder, s string) {
	_ = strings.Contains(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength, h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength)
	_ = strings.HasPrefix(s+"x", s+"x")
}

func pjoin(h *Holder, s string) {
	_ = h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength + string(os.PathSeparator) + s
	_ = s+string(os.PathSeparator)+s
}

func loadDel(h *Holder) {
	_, ok := h.M.Load("k")
	if ok {
		h.M.Delete("k")
	}
}

func offby(h *Holder, xs []int) {
	_ = xs[len(xs)]
	_ = h.Items[len(h.Items)]
}

func uns(h *Holder, s string) {
	_ = h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength[:]
	_ = (s)[:]
}

func yoda(h *Holder, s string, p *int) {
	_ = "abc" == h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength
	_ = "x" != s+"y"
	_ = nil == p
}

func efold(h *Holder, s, t string) {
	_ = strings.ToLower(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength) == t
	_ = strings.ToUpper(s+"x") != strings.ToUpper(t)
	_ = bytes.Equal(bytes.ToLower(h.Bs), []byte(t))
}

func aorder(h *Holder, s string) {
	_ = strings.HasPrefix("averyveryverylongprefixliteralthatgoesonandonandonforalongtimetoexceedninetyfivebytesinlen", s)
	_ = strings.Contains("x", s+"y")
}

func texpr(h *Holder) {
	_ = h.T.Unix() / 1000
	_ = (h.T).UnixNano()*1000
}

func dyn(h *Holder, s string) error {
	_ = fmt.Errorf(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength)
	_ = fmt.Errorf(strings.TrimSpace(s+"x"))
	return fmt.Errorf(s+"y")
}

func f2() (int, error) { return 0, nil }

func inline() error {
	var err2 error
	if _, err := f2(); err2 != nil {
		return err
	}
	return nil
}

func once(h *Holder) {
	sync.OnceFunc(func() { _ = h })
	sync.OnceFunc(func() {})()
}

func zeroRepeat(h *Holder, n int) {
	_ = bytes.Repeat([]byte{0}, len(h.AVeryLongFieldNameThatKeepsGoingAndGoingSoThatTheCaptureIsWellPastNinetyFiveBytesInTotalLength))
	_ = bytes.Repeat([]byte{0x0}, n+1)
}

func lock(h *Holder) {
	h.Mu.Lock()
	defer h.Mu.Lock()
	h.RW.RLock()
	defer h.RW.RLock()
}

func dlam(s string) {
	defer func() { fmt.Println( "a", 1 ) }()
	defer func() { println("a"+"b") }()
}
