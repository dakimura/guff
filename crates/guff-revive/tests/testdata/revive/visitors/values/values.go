// Package values holds variable declarations.
package values

import (
	"bytes"
	"io"
	"time"
)

type iface interface{ M() }

type num int

type key string

func one() int           { return 1 }
func reader() io.Reader  { return nil }
func dur() time.Duration { return 0 }

var (
	nilPtr   *int           = nil
	nilMap   map[string]int = nil
	nilFunc  func()         = nil
	nilErr   error          = nil
	nilAny   any            = nil
	nilIface iface          = nil
	nilNamed bytes.Buffer
	nilType  *bytes.Buffer = nil

	zeroInt    int        = 0
	zeroNum    num        = 0
	zeroHex    int        = 0x0
	zeroFloat  float64    = 0.0
	zeroStr    string     = ""
	zeroRaw    string     = ``
	zeroKey    key        = ""
	zeroBool   bool       = false
	zeroRune   rune       = '\x00'
	zeroCplx   complex128 = 0i
	zeroAny    any        = 0
	falseAny   any        = false
	emptyAny   any        = ""
	zeroIface  interface{} = 0

	omitInt   int           = one()
	omitRd    io.Reader     = reader()
	omitDur   time.Duration = dur()
	omitSec   time.Duration = time.Second
	omitBuf   *bytes.Buffer = &bytes.Buffer{}
	omitLit   []int         = []int{1}
	omitFn    func() int    = one
	omitAny   any           = any(1)
	omitIfc   interface{}   = interface{}(1)
	omitMulti struct{ a int } = struct{ a int }{1}

	cmp       bool = one() == 1
	logical   bool = cmp && cmp
	negated   bool = !cmp
	constCmp  bool = 1 < 2
	boolLit   bool = true
	typedStr  string = "x"
	keyStr    key    = "x"
	shift     int    = 1 << 3
	floatInt  float64 = 1
	floatLit  float64 = 1.5
	paren     int     = (one())
	two, both int     = 1, 2
	single    (int)   = one()
)

func local() {
	var a int = one()
	var b time.Duration = 5
	var c time.Duration = 5 * time.Second
	var d error = nil
	var _ int = one()
	const e int = 0
	_, _, _, _, _ = a, b, c, d, e
	_ = func() {
		var f int = one()
		_ = f
	}
}
