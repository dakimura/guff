package ftypes

// recursion through a different instantiation
type tree[T any] struct {
	kids []tree[T]
}

func (t *tree[T]) depth() int {
	for i := range t.kids {
		return t.kids[i].depth()
	}
	return 0
}
func (t *tree[T]) deadDepth() int {
	for i := range t.kids {
		return t.kids[i].deadDepth()
	}
	return 0
}

func genFn[T any](v T) T { return v }
func deadGenFn[T any](v T) T { return deadOnly(v) }
func deadOnly[T any](v T) T { return v }

func Live() int { return genFn(0) + new(tree[int]).depth() }

type holder struct{ get func() }

func Hold() { h := holder{get: func() {}}; h.get() }

type getter[T any] struct{}
func (getter[T]) get() {}
var _ getter[int]
