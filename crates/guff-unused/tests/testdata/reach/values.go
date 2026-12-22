package values

type box[T any] struct{ v T }

func (b *box[T]) mval() T { return b.v }
func (b *box[T]) mexpr() T { return b.v }
func (b box[T]) vexpr() T { return b.v }
func (b *box[T]) deadMval() T { return b.v }
func (b *box[T]) deadMexpr() T { return b.v }
func (b box[T]) deadVexpr() T { return b.v }

func Live() {
	b := &box[int]{}
	f := b.mval
	_ = f()
	_ = (*box[int]).mexpr
	_ = box[int].vexpr
}

func dead() {
	b := &box[int]{}
	f := b.deadMval
	_ = f()
	_ = (*box[int]).deadMexpr
	_ = box[int].deadVexpr
}

var fromVar = (&box[int]{}).viaVar()
var FromVar = (&box[int]{}).viaLiveVar()

func (b *box[T]) viaVar() T { return b.v }
func (b *box[T]) viaLiveVar() T { return b.v }
