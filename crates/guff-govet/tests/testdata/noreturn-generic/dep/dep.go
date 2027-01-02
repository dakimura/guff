package dep

type Box[T any] struct{ V T }

func (b Box[T]) Die() { panic(b.V) }

func (b *Box[T]) Loop() {
	for {
	}
}

func Wrap() { Box[int]{}.Die() }
