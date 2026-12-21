package gocritic

import "io"

type (
	upNamed   int
	upParen   (int)
	upSlice   [](int)
	upArray   [3](int)
	upArray2  [(3)]int
	upPtr     *(int)
	upPtr2    (*int)
	upDouble  ((int))
	upMapKey  map[(string)]int
	upMapVal  map[string](int)
	upMapBoth map[(string)]([](int))
	upFn      func(a (int), b [](int)) (c (error))
	upFnParen (func())
	upFnRes   func() (func(int) int)
	upFnVar   func(xs ...(int))
	upStruct  (struct{})
	upStruct2 (struct {
		a (int)
		b int
	})
	upIface  (interface{})
	upIface2 (interface {
		M((int)) (error)
	})
	upAlias = (string)
	upSel   (io.Reader)
	upSel2  [](io.Reader)
)

type (
	upChan1  chan (int)
	upChan2  chan (chan int)
	upChan3  chan (<-chan int)
	upChan4  chan (chan<- int)
	upChan5  <-chan (chan int)
	upChan6  chan<- (chan int)
	upChan7  chan<- (chan (int))
	upChan8  chan ((chan int))
	upChan9  chan (<-chan ([](int)))
	upChan10 (chan int)
	upChan11 (<-chan int)
	upChan12 chan ((<-chan int))
	upChan13 []chan (<-chan int)
)

type upFields struct {
	a (int)
	b, c [](string)
	d struct {
		e (int)
	}
	f (struct{ g (int) })
	upNamed
	h func((int))
	i []struct{ j (int) }
	k interface{ M() (int) } `tag:"x"`
}

type upMethods interface {
	A(x (int), y [](int)) (z (error))
	B() (int)
	C(func((int)))
	io.Closer
	D(struct{ x (int) })
}

type upUnion interface {
	~int | (string)
}

type upGen[T (any), U interface{ ~[](int) }] struct {
	t (T)
	u [](U)
}

type upInst struct {
	a upGen[(int), []int]
	b [](upGen[int, []int])
	c (upGen[int, []int])
	d map[string]upGen[(int), []int]
	e *(upGen[int, []int])
}

type upMultiLine [](struct {
	a int
	b func(
		x int,
	)
})

type upMultiFn func(
	a (int),
	b string,
) (error)

type upCommented [](struct {
	// doc of a
	a int // trailing a
	/* doc of b */
	b string
})

const upConst (int) = 1

var upVar (int)
var upVar2, upVar3 [](int) = nil, [](int){1}
var upVar4 = map[string](int){"a": (1)}
var upVarFn = func(a (int)) (int) { return (a) }

func (r (upNamed)) recv(a (int)) (b (int)) { return a }
func (r *(upInst)) recv2()                 {}

func upSignature(a (int), b [](int), c func((int)), d ...(int)) (e (int), f (error)) {
	return a, nil
}
func upSignature2(a (struct{}), b (interface{}), c struct{ x (int) }, d ...[](int)) {}
func upTypeParams[T (any), U [](int)](x (T))                                         {}

func upBody(v any, p *int, n int, ch chan int) {
	type local [](int)
	type localStruct struct{ a (int) }
	var x (int)
	var y [](int) = [](int){}
	const z (int) = 3
	_ = make([](int), 0)
	_ = make(map[(string)]int)
	_ = make((chan int))
	_ = new((int))
	_ = [2](int){1, 2}
	_ = []*(int){nil}
	_ = v.((int))
	_ = v.([](int))
	_ = v.(*(int))
	_ = (*int)(p)
	_ = (*(int))(p)
	_ = ((*int))(p)
	_ = (*(*int))(&p)
	_ = (**(int))(&p)
	_ = (int)(n)
	_ = ([]int)(nil)
	_ = ([](int))(nil)
	_ = [](int)(nil)
	_ = (func())(nil)
	_ = (func((int)))(nil)
	_ = (<-chan int)(ch)
	_ = (map[string]int)(nil)
	_ = (interface{})(n)
	_ = (struct{})(struct{}{})
	_ = (upNamed)(n)
	_ = (*int)(func() *int { var q (int); return &q }())
	_ = (func(int))(func(a (int)) {})
	_ = (upNamed)(func(a (int)) int { return a }(1))
	_ = (upNamed).recv
	_ = (*upInst).recv2
	_ = (*(upInst)).recv2
	_ = (*(upInst)).recv2
	(*(upInst)).recv2(nil)
	_ = (io.Reader).Read
	_ = (n)
	_ = (*p)
	_ = *(p)
	_ = (n) + (*(p))
	_ = (upInst{}).a
	_ = func(a (int), b [](int)) (c (error)) { var d (int); _ = d; return nil }
	_ = func(a int) { _ = make([](int), 0) }
	_ = upGen[(int), []int]{}
	_ = upFields{d: struct{ e (int) }{}}
	_ = &struct{ x (int) }{x: (1)}
	upTypeParams[(int), []int]((1))
	switch v.(type) {
	case (int), [](string):
	case *(int):
	case (func((int))):
	case (interface{ X() (int) }):
	case (error), nil:
	}
	switch v := v.((interface{})).(type) {
	case (struct{}):
		_ = v
	}
	for i := range (func() [](int))(nil)() {
		_ = [](int){i}
	}
	_, _, _ = x, y, z
}

func upShadow(p *int) {
	{
		int := p
		_ = (int)
		_ = *(int)
		_ = (*int)
	}
	_ = [](map[string]*(int)){}
	_ = map[[2](int)]chan (func() (int)){}
	_ = []func(func((int))){}
}

type upCommentedIface map[(string)]interface {
	// M does it.
	M() (int) // trailing M

	// N is separated.
	// Two lines.
	N(a (int)) // trailing N
	io.Reader  // embedded
	// a dangling comment
}

type upCommentedLine [](struct{ a int /* inline */ })

type upCommentedParams func(a (int), /* dropped */ b struct {
	c int // first
	d int // second
	// doc of e
	e int
})
