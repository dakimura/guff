package p
type C interface{ ~int }
var X C
func g[T C](t T) T { return t + 1 }
func h() { g("x") }
type D interface{ C; error }
var Y D
