package dep

type Source[T any] interface{ Read() T }

type Base[T any] struct{ V T }

func (b *Base[T]) Do() T { return b.V }

type StrSource interface{ Source[string] }

type Deep struct{ G int }

type Plain struct {
	F int
	Deep
}

func (Plain) Get() int { return 0 }

type Outer struct {
	Plain
	Named Plain
}

type Holder struct{ *Base[int] }

var (
	P Outer
	V Holder
)

func New() Outer { return P }
