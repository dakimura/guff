package p
func g[T interface{}](t T) T { return t }
var a = g[int]
var b = g[int](1)
var c = g(1)
func h() { g[string]("x"); g("x"); _ = g[bool] }
