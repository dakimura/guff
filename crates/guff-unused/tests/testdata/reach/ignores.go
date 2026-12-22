package ignores

//lint:ignore U1000 kept
type box[T any] struct{ v T }

func (b *box[T]) get() T { return b.v }
func (b *box[T]) other() T { return b.sub() }
func (b *box[T]) sub() T { return b.v }

type inner[T any] struct{ v T }

func (b *inner[T]) get() T { return b.v }
func (b *inner[T]) loose() T { return b.v }

//lint:ignore U1000 kept
func keep() { new(inner[int]).get() }
