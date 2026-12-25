package d

import (
	"bytes"
	"math"
	"math/rand"
	r2 "math/rand/v2"
	"os"
	"strings"
	"time"
)

func pure(i int) int    { return i + 1 }
func impure(i int) int  { println(i); return i }
func gen[A, B any](a A) A { return a }

type T struct{ p *int; xs []int }

func star(p *int, x any, xs []int, m map[string]struct{ A int }, c chan int) {
	if *p == 1 {
	} else if *p == 2 {
	}
	if x.(int) == 1 {
	} else if x.(int) == 2 {
	}
	if xs[1:][0] == 1 {
	} else if xs[1:][0] == 2 {
	}
	if m["a"].A == 1 {
	} else if m["a"].A == 2 {
	}
	switch {
	case *p == 1:
	case *p == ((2)), (*p) == 3:
	}
	switch {
	case *p == 1:
	case *p == ((2)):
	}
	switch {
	case (*p) == 1:
	case (*p) == (3):
	}
	if (*p) == ((1)) {
	} else if (*p) == (2) {
	}
	if (*p) == 1 {
	} else if *p == 2 {
	}
}

func self(xs []int, i int, m map[string]int, p *T, a, b []int, f func() *T) {
	xs[impure(i)] = xs[impure(i)]
	xs[pure(i)] = xs[pure(i)]
	xs[len(xs)-1] = xs[len(xs)-1]
	m[strings.ToLower("A")] = m[strings.ToLower("A")]
	*p.p = *p.p
	(*p).p = (*p).p
	(xs[0]) = (xs[0])
	(xs[0]) = xs[0]
	f().p = f().p
	p.xs, i = p.xs, i
	xs[-i] = xs[-i]
	xs[*&i] = xs[*&i]
	xs[max(i, 1)] = xs[max(i, 1)]
	xs[int(i)] = xs[int(i)]
}

func app(xs [][]int, m map[string][]int, k string, i int, src []int, g func() [][]int) {
	for _, v := range src {
		m[strings.ToLower(k)] = append(m[strings.ToLower(k)], v)
	}
	for _, v := range src {
		xs[impure(1)] = append(xs[impure(1)], v)
	}
	for _, v := range src {
		xs[len(xs)-1] = append(xs[len(xs)-1], v)
	}
	for _, v := range src {
		(xs[i]) = append(xs[(i)], v)
	}
	for j := range xs[pure(i)] {
		xs[0] = append(xs[0], xs[pure(i)][j])
	}
	for j := range xs[impure(i)] {
		xs[0] = append(xs[0], xs[impure(i)][j])
	}
	for _, v := range (src) {
		xs[1:][0] = append(xs[1:][0], v)
	}
	for _, v := range src {
		xs[i*2+1] = append(xs[i*
			2+1], v)
	}
	for j := range src {
		v := src[j]
		xs[i+1] = append(xs[i+1], v)
	}
	for _, v := range append(src,
		1, 2) {
		xs[i+1] = append(xs[i+1], v)
	}
}

func cp(a, b [4]int, p, q *[4]int, s []int, ps **[4]int, ss []*[4]int, i int) {
	for k := range a {
		b[k] = a[k]
	}
	for k := range p {
		q[k] = p[k]
	}
	for k, v := range *p {
		(*q)[k] = v
	}
	for k, v := range ss[i*2+1] {
		ss[i+1][k] = v
	}
	for k, v := range p {
		s[k] = v
	}
	for k, v := range (*p)[:] {
		(*q)[k] = v
	}
	for k, v := range *ps {
		(*ps)[k] = v
	}
	for k := range s[i*2+1:] {
		q[k] = s[i*
			2+1:][k]
	}
	for k := range (s) {
		(q)[k] = s[k]
	}
}

func mk(n int, xs []int, f func() int, c chan int) {
	_ = make([]int, f(), f())
	_ = make([]int, <-c, <-c)
	_ = make([]int, (n), n)
	_ = make([]int, len(xs), len(xs))
	_ = make([]int, xs[0], xs[0])
	_ = make([]int, n+1, n+2)
	_ = make([]int, n*
		2, n*2)
	_ = make([]int, *&n, *&n)
	_ = make([]int, len(xs[1:]), len(xs[1:]))
}

func rnd(r *rand.Rand, q *r2.Rand) {
	_ = rand.Intn(1)
	_ = rand.Int31n(1)
	_ = rand.Int63n(1)
	_ = r.Intn(1)
	_ = r.Int31n(1)
	_ = r.Int63n(1)
	_ = r2.IntN(1)
	_ = r2.N(1)
	_ = r2.N[int64](1)
	_ = r2.Uint64N(1)
	_ = r2.Uint32N(1)
	_ = r2.UintN(1)
	_ = r2.Int64N(1)
	_ = r2.Int32N(1)
	_ = q.IntN(1)
	_ = q.Uint64N(1)
	_ = (rand.Intn)(1)
	_ = rand.Intn((1))
	_ = xrandIntn(1)
	_ = my{}.Intn(1)
	_ = emb{r}.Intn(1)
}

type my struct{}
type emb struct{ *rand.Rand }

func (my) Intn(int) int  { return 0 }
func xrandIntn(n int) int { return n }

type opener func(string) (*os.File, error)
type st struct{ open func(string) (*os.File, error) }
type itf interface{ Open(string) (*os.File, error) }

func cl(o opener, s st, i itf, p func(string) (*os.File, error)) {
	{
		f, err := o("a")
		defer f.Close()
		_ = err
	}
	{
		f, err := s.open("a")
		defer f.Close()
		_ = err
	}
	{
		f, err := i.Open("a")
		defer f.Close()
		_ = err
	}
	{
		f, err := p("a")
		defer f.Close()
		_ = err
	}
	{
		f, err := func() (*os.File, error) { return nil, nil }()
		defer f.Close()
		_ = err
	}
	{
		f, err := os.Open("a")
		defer f.Close()
		_ = err
	}
	{
		f, err := (os.Open)("a")
		defer f.Close()
		_ = err
	}
}

func pw(f func(int) float64, xs []float64, m map[string]float64, i int) {
	_ = math.Pow(xs[len(xs)-1], 2)
	_ = math.Pow([]float64{1}[0], 2)
	_ = math.Pow(map[string]float64{"a": 1}["a"], 3)
}

func pw2(xs map[any]float64, t []time.Time, bp *bytes.Buffer, bb **bytes.Buffer) {
	_ = math.Pow(xs[(func())(nil) == nil], 2)
	_ = math.Pow(xs[struct{ A int }{1}], 2)
	_ = math.Pow(xs[func() {} == nil], 2)
	_ = math.Pow(xs[func() {} == nil], 1)
	_ = math.Pow(xs[func() {} == nil], 0)
	_ = string((*bp).Bytes())
	_ = string((*bb).Bytes())
	_ = string((bp).Bytes())
	_ = []byte((bp.String()))
	_ = *&t[0] == t[1]
	_ = t[0] == *&t[1]
}

func cm() {
	var v1 func(x struct {
		// doc
		A int // tail
	}) = g1()
	var v2 interface {
		// doc M
		M() // tail M

		// loose

		N()
	} = g2()
	var v3 []struct {
		/* a */ A /* b */ int /* c */
	} = g3()
	var v4 map[struct { // open
		A int
	}]int = g4()
	var v5 struct{ A string "//x" } = g5()
	_, _, _, _, _ = v1, v2, v3, v4, v5
	_ = strings.Index(func() string {
		// doc of x
		var x int // tail of x
		// loose
		_ = x // stmt
		type (
			// doc of T
			T int // tail of T
		)
		return ""
	}(), "a") != -1
}
func g1() func(x struct {
	A int
}) {
	return nil
}
func g2() interface {
	M()
	N()
} {
	return nil
}
func g3() []struct{ A int }      { return nil }
func g4() map[struct{ A int }]int { return nil }
func g5() struct{ A string "//x" } { return struct{ A string "//x" }{} }

func ne(b, c, d bool, x int, p *bool) {
	for {
		if b || (c && d) {
			break
		}
	}
	for {
		if (b && c) && d {
			break
		}
	}
	for {
		if b && (c && d) {
			break
		}
	}
	for {
		if !(!b) {
			break
		}
	}
	for {
		if (((b) || c)) {
			break
		}
	}
	for {
		if !b || !*p {
			break
		}
	}
	for {
		if x&1 == 0 || x|2 > 1 && x < 3 {
			break
		}
	}
}
