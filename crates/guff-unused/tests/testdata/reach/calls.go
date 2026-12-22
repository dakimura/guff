package calls

// Called only from dead code: the function, the type and the method are all findings.
type deadBox[T any] struct{ v T }

func (b *deadBox[T]) ptr() T  { return b.v }
func (b deadBox[T]) val() T   { return b.v }
func (b *deadBox[T]) never()  {}
func (b *deadBox[T]) Shown()  {}

func deadCaller() {
	var b deadBox[int]
	b.ptr()
	b.val()
}

// The same shape with a live caller: only never is a finding.
type liveBox[T any] struct{ v T }

func (b *liveBox[T]) ptr() T { return b.v }
func (b liveBox[T]) val() T  { return b.v }
func (b *liveBox[T]) never() {}
func (b *liveBox[T]) Shown() {}

func Live() {
	var b liveBox[int]
	b.ptr()
	b.val()
}

// A live type whose method is called only from dead code.
type halfBox[T any] struct{ v T }

func (b *halfBox[T]) used() T   { return b.v }
func (b *halfBox[T]) onDead() T { return b.v }

func Half() { new(halfBox[string]).used() }
func deadHalf() { new(halfBox[string]).onDead() }

// Two type parameters.
type pair[K comparable, V any] struct {
	k K
	v V
}

func (p pair[K, V]) key() K { return p.k }
func (p pair[K, V]) value() V { return p.v }

func Key() { _ = pair[string, int]{}.key() }
func deadValue() { _ = pair[string, int]{}.value() }
