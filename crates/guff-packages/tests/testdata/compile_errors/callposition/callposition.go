package callposition

func g[T ~int](T) {}

func h[T ~int, U any](T, U) {}

type s struct{}

func (s) m(int) {}

func G() {
	g("s")
	h[string]("s", 1)
	h("s", 1)
}
