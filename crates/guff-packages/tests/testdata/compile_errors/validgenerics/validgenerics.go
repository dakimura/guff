package validgenerics

import "fmt"

// Foo and Bar are declared through each other: Bar's right-hand side is an
// instance of a type that has no right-hand side yet.
type Foo[P any] struct {
	next *Bar[P]
	val  P
}

type Bar[Q any] Foo[Q]

func (b *Bar[R]) foo() *Foo[R] { return (*Foo[R])(b) }

func (f *Foo[R]) bar() *Bar[R] { return (*Bar[R])(f) }

func (b Bar[R]) value() Foo[R] { return Foo[R](b) }

func bars(b *Bar[int], f Foo[string]) {
	fmt.Printf("%s\n", b.next.next.val)
	fmt.Printf("%s\n", (*Foo[int])(b).val)
	fmt.Printf("%d\n", Bar[string](f).val)
	fmt.Printf("%s\n", b.foo().bar().val)
}

// Three deep, and the other kinds of type literal.
type List[P any] []*List2[P]
type List2[P any] List1[P]
type List1[P any] List[P]

type Func[P any] func(Func1[P]) P
type Func1[P any] Func[P]

type Iface[P any] interface{ get(Iface1[P]) P }
type Iface1[P any] Iface[P]

func literals(l List2[int], f Func1[int], i Iface1[int]) {
	fmt.Printf("%s\n", len(List[int](l)))
	for range l {
		fmt.Printf("%s\n", f(Func1[int](Func[int](f))))
	}
	var j Iface[int] = i
	fmt.Printf("%s\n", j.get(i))
}

// Only one of the two is generic.
type Plain struct {
	up *Generic[int]
	n  int
}
type Generic[P any] Plain

type Generic2[P any] struct {
	up  *Plain2
	val P
}
type Plain2 Generic2[string]

var plain = Generic[int]{n: 1}.n

func mixed(g *Generic[int], p *Plain2) {
	fmt.Printf("%s\n", (*Plain)(g).up.up.n)
	fmt.Printf("%d\n", (*Generic2[string])(p).up.val)
	fmt.Printf("%s\n", plain)
}

// A generic function given to a generic function.
func id[T any](x T) T { return x }

func same[F any](f F) F { return f }

func two[F any](f, g F) (F, F) { return f, g }

func ints[F interface{ func(int) int }](f F) F { return f }

func result[F interface{ func(int) R }, R any](f F) R { return f(1) }

func on[T int](T) {}

func take[P any](P) {}

func functions() {
	take(on)
	fmt.Printf("%s\n", same(ints(id))(1))
	a, b := two(id, id[string])
	fmt.Printf("%d%d\n", a(""), b(""))
	fmt.Printf("%s\n", result(id))
}

// A function literal in a constant declaration uses its iota.
const (
	_ = iota
	_ = len([1]func(){func() {
		fmt.Printf("%s\n", [iota]int{})
		const (
			zero = iota
			one
		)
		_ = [1]int{} == [one]int{}
		_ = [1]int{} == [iota]int{}
		func() { fmt.Printf("%s\n", iota+zero) }()
	}})
	two2 = iota
)

var _ [2]int = [two2]int{}
