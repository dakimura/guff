package p
func g[K, V interface{}](k K, v V) {}
func h() { g[int, string](1, "x"); g[int](1, "x"); g(1, "x"); f := g[int, bool]; f(1, true) }
