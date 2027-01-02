package b

import (
	"bytes"
	"math/rand"
	"os"
	"sort"
	"strings"
	"sync"
	"testing"
	"time"
	"context"
)

type T struct {
	a  []int
	m  map[string]bool
	mu [4]sync.Mutex
	b  *testing.B
	bs []*testing.B
}

func gen[A, B any](a A) A { return a }
func apply(f func() bool) bool { return f() }
func hf(f func() int) *T { return nil }
func bb(xs ...any) []byte { return nil }

func s1001(a, b [][]int, i int, n int) {
	for k := range b[i+1] {
		a[len(a)/2+1][k] = b[i+1][k]
	}
	for k, v := range b[i*2+n] {
		a[i+1][k] = v
	}
	for k, v := range (b[0]) {
		(a[i<<1|1])[k] = v
	}
	for k, v := range hf(func() int { return 1 }).a {
		a[0][k] = v
	}
	for k, v := range gen[[]int, string](a[1]) {
		a[0][k] = v
	}
}

func s1002(ok bool, xs []int, n int) int {
	if apply(func() bool { return true }) == true {
		return 1
	}
	if (len(xs)/2+n > 1) == false {
		return 2
	}
	if gen[bool, int](ok) == false {
		return 3
	}
	if apply(func() bool {
		return true
	}) == true {
		return 4
	}
	if (n > 1 && ok) == true {
		return 5
	}
	return 0
}

func s1003(s string, xs []string, i int) bool {
	_ = strings.Index(xs[i*2+1], "a") != -1
	_ = strings.Index(xs[i*2+1]+s, "a"+s) == -1
	_ = strings.Index(gen[string, int](s), "a") > -1
	_ = strings.Index(func() string { return s }(), "a") > -1
	_ = strings.IndexRune(s,
		'x') > -1
	_ = strings.Index(
		s,
		"y",
	) == -1
	return bytes.Index(bb(struct{ A int }{1}, xs[1:i+2]), []byte("x")) >= 0
}

func s1004(s string, a []byte, i int) bool {
	_ = bytes.Compare(a[i+1:], bb(func(int) {}, i*2+1)) == 0
	_ = bytes.Compare(a[i+1:i*2], gen[[]byte, int](a)) != 0
	_ = bytes.Compare(bb(interface{ M() }(nil), xsv{A: 1,
		B: 2}), a) != 0
	return false
}

type xsv struct{ A, B int }

func s1008a(xs []int, i int) bool {
	if len(xs)*2+1 > i {
		return true
	}
	return false
}
func s1008b(xs []int, i int) bool {
	if xs[i*2+1] == len(xs)/2+i {
		return false
	}
	return true
}
func s1008c(xs []int, i int) bool {
	if apply(func() bool { return i > 1 }) {
		return false
	}
	return true
}
func s1008d(xs []int, i int) bool {
	if apply(func() bool {
		return i > 1
	}) {
		return true
	}
	return false
}
func s1008e(xs []int, i int, p *bool) bool {
	if *p {
		return false
	}
	return true
}
func s1008f(xs []int, i int, p *bool) bool {
	if !apply(nil) {
		return false
	}
	return true
}
func s1008g(xs []int, i int, p *bool) bool {
	if gen[bool, int](*p) {
		return false
	}
	return true
}
func s1008h(xs []int, i int, p *bool) bool {
	if i ==
		1 {
		return false
	}
	return true
}

func s1011(xs [][]int, i int) {
	var a []int
	for _, v := range xs[i*2+1] {
		a = append(a, v)
	}
	for _, v := range gen[[]int, string](xs[0]) {
		xs[i+1] = append(xs[i+1], v)
	}
	for _, v := range hf(func() int { return 1 }).a {
		a = append(a, v)
	}
	_ = a
}

func s1019(n int) {
	_ = make(chan func(int) string, 0)
	_ = make(chan struct{}, 0)
	_ = make(chan struct{ A int }, 0)
	_ = make([]func(), n*2+1, n*2+1)
	_ = make([]struct {
		A int
	}, n, n)
	_ = make([]interface{ M() }, n, n)
	_ = make(map[string]func(), 0)
	_ = make(chan G2[int, string], 0)
}

type G2[A, B any] struct{}

func s1020(x any, i int) {
	if _, ok := x.(int); ok && x != nil {
		_ = i
	}
	if x != nil {
		if _, ok := x.(func(int)); ok {
			_ = i
		}
	}
}

func s1030(b []*bytes.Buffer, i int) {
	_ = string(b[i*2+1].Bytes())
	_ = []byte(b[i+1].String())
	_ = string(gen[*bytes.Buffer, int](b[0]).Bytes())
	_ = string(func() *bytes.Buffer { return nil }().Bytes())
}

func s1040(x interface{ M() }, e []interface{ M(int) error }, i int) {
	_ = x.(interface{ M() })
	_ = e[i*2+1].(interface{ M(int) error })
	_ = e[i*2+1].(interface {
		M(int) error
	})
	_ = any(func() {}).(interface{})
	_ = any(func() {}).(any)
}

func sa1016() {}

func sa2000(wg []sync.WaitGroup, i int) {
	go func() {
		wg[i*2+1].Add(i*2 + 1)
	}()
	go func() {
		wg[0].Add(func() int { return 1 }())
	}()
}

func (t *T) sa2001(i int, f func(func(int) int) *sync.Mutex, g func(any) *sync.Mutex) {
	t.mu[i+1].Lock()
	t.mu[i+1].Unlock()
	f(func(a int) int { return a }).Lock()
	f(func(a int) int { return a + 1 }).Unlock()
	f(func(a int) int { return a }).Lock()
	f(func(a int) int { return a }).Unlock()
	g(struct{ A int }{}).Lock()
	g(struct{ B int }{}).Unlock()
	g(gen[int, string]).Lock()
	g(gen[int, int]).Unlock()
}

func (t *T) sa3001(i int) {
	t.b.N = 1
	t.bs[i*2+1].N = 2
}

func sa4014(x any, i int, a, b [3]int) {
	if x == (struct{ A int }{1}) {
	} else if x == (struct{ B int }{1}) {
	}
	if !(x.(interface{ M() }) == nil) {
	} else if !(x.(interface{ N() }) == nil) {
	}
	if !(x.(interface{ M() }) == nil) {
	} else if !(x.(interface{ M() }) == nil) {
	}
	if a[i*2+1] == 1 {
	} else if a[i*2 + 1] == 1 {
	}
	if i == 0x10 {
	} else if i == 0X10 {
	}
}

const flagA = iota

func sa4016(xs []int, i int) {
	_ = xs[i*2+1] | 0
	_ = xs[i*2+1] & flagA
	_ = xs[i]<<1 ^ 0
	_ = (i + 1) | 0
	_ = i*2&0 + 1
	_ = gen[int, string](i) | flagA
}

func sa4018(m map[any]int, i int, xs []int) {
	xs[i*2+1] = xs[i*2+1]
	xs[i*2+1] = xs[i*2 + 1]
	m[struct{ A int }{1}] = m[struct{ B int }{1}]
	m[struct{ A int }{1}] = m[struct{ A int }{1}]
	m[func() {} == nil] = m[func() { _ = 1 } == nil]
}

func sa4025() {
	_ = 2 / 3
	_ = 1 + 2/3
	_ = (1 + 1) / 3
}

func sa4029(m [][]string, i int) {
	a := m[0]
	a = sort.StringSlice(a)
	_ = a
}

func sa4030() {
	_ = rand.Intn(1)
	_ = rand.New(rand.NewSource(int64(2*3 + 1))).Intn(1)
}

func open(n int, f func()) (*os.File, error) { return nil, nil }

func sa5001(fs []func(int) (*os.File, error), i int, s string) {
	f, err := fs[i*2+1](1)
	defer f.Close()
	if err != nil {
		return
	}
}
func sa5001b(i int, s string) error {
	f, err := gen[func(string) (*os.File, error), int](os.Open)(s)
	defer f.Close()
	return err
}

var _ = time.Now
var _ context.Context
