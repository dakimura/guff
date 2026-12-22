package chain

// Methods calling each other through the receiver's own type parameters.
type list[T any] struct {
	head *node[T]
	n    int
}

type node[T any] struct {
	next *node[T]
	v    T
}

func (n *node[T]) after() *node[T] { return n.next }
func (n *node[T]) deadAfter() *node[T] { return n.next }

func (l *list[T]) walk(f func(T)) {
	for n := l.head; n != nil; n = n.after() {
		f(n.v)
	}
}

func (l *list[T]) step() { l.n++ }

// cycle1 and cycle2 only call each other.
func (l *list[T]) cycle1() { l.cycle2() }
func (l *list[T]) cycle2() { l.cycle1(); l.head.deadAfter() }

func newList[T any]() *list[T] { return &list[T]{} }

func helper[T any](l *list[T]) { l.step() }

func deadHelper[T any](l *list[T]) { l.onlyDeadHelper() }

func (l *list[T]) onlyDeadHelper() {}

func Live() {
	l := newList[int]()
	l.walk(func(int) {})
	helper(l)
}
