package p
func g[T interface{}](t T) T { return t }
func ap(f func(int) int) {}
func m[A, B interface{}](a A, f func(A) B) {}
func h() { ap(g); ap(g[int]); m(1, g) }
