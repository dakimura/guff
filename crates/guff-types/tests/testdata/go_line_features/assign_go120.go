package p
func g[T interface{}](t T) T { return t }
func g2[K, V interface{}](k K, v V) {}
var a func(int) int = g
var b func(int, string) = g2[int]
func r() func(int) int { return g }
