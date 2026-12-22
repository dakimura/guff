package local

type box[T any] struct{ v T }

func (b *box[T]) get() T { return b.v }
func (b *box[T]) inLit() T { return b.v }
func (b *box[T]) inDeadLocal() T { return b.v }

func Live() {
	type here struct{ *box[int] }
	var h here
	h.get()
	func() { new(box[here]).inLit() }()
}

func dead() {
	type here struct{ *box[int] }
	var h here
	h.inDeadLocal()
}
