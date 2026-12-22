package more

type Exported[T any] struct{ v T }

func (e *Exported[T]) hidden() T { return e.v }
func (e *Exported[T]) viaGo() {}
func (e *Exported[T]) viaDefer() {}
func (e *Exported[T]) viaArg(int) {}

func Run(e *Exported[int]) {
	go e.viaGo()
	defer e.viaDefer()
	each(e.viaArg)
}

func each(f func(int)) { f(1) }

type embedsIface[T any] struct{ inner[T] }

type inner[T any] interface{ do(T) }

func Embed(e embedsIface[int]) { e.do(1) }

// Used only inside a type argument.
type argOnly struct{ z int }

func (argOnly) Shown() {}
func (argOnly) hidden() {}

func Arg() { _ = Exported[argOnly]{} }

type byPtr[T any] struct{ p *T }

func mk[T any]() byPtr[T] { return byPtr[T]{} }
func (b byPtr[T]) with(p *T) byPtr[T] { b.p = p; return b }
func (b byPtr[T]) done() *T { return b.p }
func (b byPtr[T]) lost() *T { return b.p }

func Chain() *int { return mk[int]().with(new(int)).done() }

type closer interface{ shut() }
type leaf[T any] struct{}
func (*leaf[T]) shut() {}
func (*leaf[T]) open() {}
type wrap struct{ *leaf[int] }
var _ closer = wrap{}

func (e Exported[_]) blank() {}

type multi[A, B any] struct{ a A; b B }
func (m multi[A, B]) swap() multi[B, A] { return multi[B, A]{m.b, m.a} }
func (m multi[A, B]) first() A { return m.a }
func Swap() int { return multi[string, int]{}.swap().first() }
