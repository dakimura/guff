package p
import "cmp"
type A cmp.Ordered
type B = cmp.Ordered
type C interface{ cmp.Ordered }
func f[T cmp.Ordered](t T) {}
