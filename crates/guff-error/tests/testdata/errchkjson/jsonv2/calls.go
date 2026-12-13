// Calls of encoding/json/v2 (errchkjson v0.5.0 jsonFuncs): Marshal,
// MarshalWrite (argument 1, always omit-safe) and MarshalEncode (the
// encoder's options demote unsupported types to unsafe); options passed to
// the call; constants safeConstantArgV2 accepts; the v2 verdicts for
// non-struct types (strings, time.Duration, pointer receiver marshalers,
// map keys). Struct arguments are not here: their v2 checks are ledger
// errchkjson #3/#4 (not ported).
package jsonv2calls

import (
	"bytes"
	v1json "encoding/json"
	json "encoding/json/v2"
	"encoding/json/jsontext"
	"io"
	"time"
)

type ptrMarshaler int

func (p *ptrMarshaler) MarshalJSON() ([]byte, error) { return nil, nil }

type valMarshaler int

func (valMarshaler) MarshalText() ([]byte, error) { return nil, nil }

type myString string

type myFloat float64

type durAlias = time.Duration

type tree map[string]tree

type list []list

type intList []list2

type list2 []intList

func pair() (*bytes.Buffer, int) { return nil, 0 }

func triple() (io.Writer, int, json.Options) { return nil, 0, nil }

func one() int { return 0 }

func basics() {
	var err error
	var b bool
	var i int
	var s string
	var f float64
	var c complex128
	var ms myString
	var e any

	_, _ = json.Marshal(b)
	_, err = json.Marshal(b)
	_, _ = json.Marshal(i)
	_, err = json.Marshal(i)
	_, _ = json.Marshal(s)
	_, err = json.Marshal(s)
	_, _ = json.Marshal(ms)
	_, _ = json.Marshal(f)
	_, err = json.Marshal(f)
	_, _ = json.Marshal(c)
	_, err = json.Marshal(c)
	_, _ = json.Marshal(e)
	_, _ = json.Marshal(nil)
	_, err = json.Marshal(nil)
	_, _ = json.Marshal(&s)
	_, _ = json.Marshal(&i)
	_, err = json.Marshal(&i)
	_, _ = json.Marshal(v1json.Number("1"))
	_, _ = json.Marshal(jsontext.Value("{}"))
	_ = err
}

func methods() {
	var err error
	var pm ptrMarshaler
	var vm valMarshaler
	var pms []ptrMarshaler
	var d time.Duration
	var da durAlias
	var pd *time.Duration

	// encoding/json/v2 calls pointer receiver methods for values that can
	// not be addressed; encoding/json does not.
	_, _ = json.Marshal(pm)
	_, err = json.Marshal(pm)
	_, _ = v1json.Marshal(pm)
	_, _ = json.Marshal(&pm)
	_, _ = json.Marshal(pms)
	_, _ = json.Marshal(vm)
	_, err = json.Marshal(vm)
	// time.Duration has no default representation in encoding/json/v2.
	_, _ = json.Marshal(d)
	_, err = json.Marshal(d)
	_, _ = json.Marshal(da)
	_, _ = json.Marshal(pd)
	_, _ = json.Marshal([]time.Duration{})
	_, _ = v1json.Marshal(d)
	_ = err
}

func constants() {
	var err error
	const cs myString = "x"
	const cf myFloat = 2
	const bad = "\xff"

	_, _ = json.Marshal("ok")
	_, err = json.Marshal("ok")
	_, _ = json.Marshal("\xff")
	_, err = json.Marshal("\xff")
	_, _ = json.Marshal(bad)
	_, err = json.Marshal(cs)
	_, err = json.Marshal(1.5)
	_, _ = json.Marshal(1.5)
	_, err = json.Marshal(cf)
	_, err = json.Marshal(myFloat(3))
	_, _ = json.Marshal(time.Second)
	_, err = json.Marshal(valMarshaler(1))
	_, _ = json.Marshal(v1json.Number("2"))
	_, err = json.Marshal(1 + 2i)
	_, err = v1json.Marshal(1.5)
	_, err = v1json.Marshal("ok")
	_ = err
}

func writers(buf *bytes.Buffer, enc *jsontext.Encoder) {
	var err error
	var b bool
	var s string
	var c complex128
	var ch chan int
	var d time.Duration

	_ = json.MarshalWrite(buf, b)
	err = json.MarshalWrite(buf, b)
	_ = json.MarshalWrite(buf, s)
	err = json.MarshalWrite(buf, s)
	_ = json.MarshalWrite(buf, c)
	err = json.MarshalWrite(buf, c)
	_ = json.MarshalWrite(buf, "ok")
	_ = json.MarshalWrite(buf, "\xff")

	// The encoder's options may change the encoding of any type.
	_ = json.MarshalEncode(enc, b)
	err = json.MarshalEncode(enc, b)
	_ = json.MarshalEncode(enc, s)
	_ = json.MarshalEncode(enc, c)
	err = json.MarshalEncode(enc, c)
	_ = json.MarshalEncode(enc, ch)
	_ = json.MarshalEncode(enc, d)
	_ = json.MarshalEncode(enc, map[bool]int{})
	_ = json.MarshalEncode(enc, 1.5)
	_ = err
}

func options(buf *bytes.Buffer, enc *jsontext.Encoder) {
	var err error
	var b bool
	var c complex128

	_, _ = json.Marshal(b, json.Deterministic(true))
	_, err = json.Marshal(b, json.Deterministic(true))
	_, _ = json.Marshal(c, json.Deterministic(true))
	_ = json.MarshalWrite(buf, b, json.Deterministic(true))
	err = json.MarshalWrite(buf, c, json.Deterministic(true))
	_ = json.MarshalEncode(enc, b, json.Deterministic(true))
	opts := []json.Options{json.Deterministic(true)}
	_, _ = json.Marshal(b, opts...)
	_, _ = json.Marshal(b, opts[:0]...)
	_ = err
}

func tuples() {
	// Multi-value arguments are expanded for encoding/json/v2.
	_ = json.MarshalWrite(pair())
	err := json.MarshalWrite(pair())
	_ = json.MarshalWrite(triple())
	_, _ = json.Marshal(one())
	_ = err
}

func maps() {
	var err error
	var mf map[float64]int
	var mb map[[4]byte]int
	var mu map[[4]uint16]int
	var mp map[*int]int
	var ms map[string]int
	var mi map[int]int
	var md map[time.Duration]int
	var mbool map[bool]int
	var mvm map[valMarshaler]int
	var mpm map[ptrMarshaler]int
	var mif map[any]int
	var mc map[int]complex64

	_, _ = json.Marshal(mf)
	_, _ = json.Marshal(mb)
	_, err = json.Marshal(mb)
	_, _ = json.Marshal(mu)
	_, _ = json.Marshal(mp)
	_, _ = json.Marshal(ms)
	_, _ = json.Marshal(mi)
	_, err = json.Marshal(mi)
	_, _ = json.Marshal(md)
	_, _ = json.Marshal(mbool)
	_, _ = json.Marshal(mvm)
	_, _ = json.Marshal(mpm)
	_, _ = json.Marshal(mif)
	_, _ = json.Marshal(mc)
	_, _ = v1json.Marshal(mf)
	_, _ = v1json.Marshal(mb)
	_, _ = v1json.Marshal(mp)
	_ = err
}

func containers() {
	var err error
	var sl []complex64
	var arr [0]chan int
	var arr2 [2]float32
	var pt *float32
	var ch chan int
	var fn func()
	var t tree
	var l list
	var il intList
	var bs []byte

	_, _ = json.Marshal(sl)
	_, _ = json.Marshal(arr)
	_, err = json.Marshal(arr)
	_, _ = json.Marshal(arr2)
	_, _ = json.Marshal(pt)
	_, _ = json.Marshal(ch)
	_, err = json.Marshal(ch)
	_, _ = json.Marshal(fn)
	_, _ = json.Marshal(t)
	_, _ = json.Marshal(l)
	_, err = json.Marshal(l)
	_, _ = json.Marshal(il)
	_, _ = json.Marshal(bs)
	_, err = json.Marshal(bs)
	_, _ = v1json.Marshal(l)
	_ = err
}

func traversal(buf *bytes.Buffer) error {
	var b bool
	var s string

	var _, errSafe = json.Marshal(b)
	_ = errSafe
	var _, errV1 = v1json.Marshal(b)
	_ = errV1
	var _ = json.MarshalWrite(buf, s)
	n, err := 0, json.MarshalWrite(buf, s)
	_, _ = n, err
	_, _ = 0, json.MarshalWrite(buf, s)
	if err := json.MarshalWrite(buf, b); err != nil {
		return err
	}
	err = error(json.MarshalWrite(buf, b))
	marshal := json.Marshal
	_, _ = marshal(s)
	defer json.MarshalWrite(buf, s)
	go json.MarshalWrite(buf, b)
	json.MarshalWrite(buf, b)
	func() {
		_ = json.MarshalWrite(buf, s)
	}()
	return json.MarshalWrite(buf, s)
}
