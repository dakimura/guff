package a

// Generic methods (Go 1.27) called through a method expression: the instance
// signature keeps the receiver apart, but the receiver is the call's first
// actual, so each later actual is converted against the parameter after it
// (`3` into `any` is a MakeInterface, `i` into `U = int` is nothing). The
// index after the call prints the register count that results. Method values
// line up without the receiver. The calls themselves are not printed:
// guff spells a generic method instance without its `[int]`.

type T struct{}

func (T) M[U any](x any, y U) int { return 0 }
func (T) V[U any](xs ...U) int    { return 0 }
func (*T) P[U any](y U) int       { return 0 }

func eNonVar(t T, i int)      { T.M(t, 3, i); var a [3]int; a[i*2+1] = 1 }
func eNonVarConst(t T, i int) { T.M(t, i, 1); var a [3]int; a[i*2+1] = 1 }
func eVar(t T, i int)         { T.V(t, i, 2); var a [3]int; a[i*2+1] = 1 }
func eVarNone(t T, i int)     { T.V[int](t); var a [3]int; a[i*2+1] = 1 }
func eExplicit(t T, i int)    { T.M[int](t, 3, i); var a [3]int; a[i*2+1] = 1 }
func ePtr(t *T, i int)        { (*T).P(t, i); var a [3]int; a[i*2+1] = 1 }
func vNonVar(t T, i int)      { t.M(3, i); var a [3]int; a[i*2+1] = 1 }
func vVar(t T, i int)         { t.V(i, 2); var a [3]int; a[i*2+1] = 1 }
func vPtr(t *T, i int)        { t.P(i); var a [3]int; a[i*2+1] = 1 }
