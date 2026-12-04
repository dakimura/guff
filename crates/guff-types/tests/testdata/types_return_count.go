package p

func two() (int, string)       { return 1, "a" }
func three() (int, string, bool) { return 1, "a", true }
func one() int                  { return 1 }

type T struct{}

func r0() int                    { return }
func r1() (int, string)          { return 1 }
func r2() int                    { return 1, 2 }
func r3() int                    { return 1, "a", true }
func r4() (a int, b string)      { return 1 }
func r5() (int, string)          { return one() }
func r6() int                    { return two() }
func r7() (int, string)          { return three() }
func r8() (string, int)          { return 1, "a", nil }
func r9()                        { return 1 }
func r10()                       { return 1, 2 }
func r11() (int, error)          { return nil }
func r12[P any](p P) (P, int)    { return p }
func r13(xs ...int) (int, []int) { return xs[0], xs, xs }
func r14() (T, *T)               { return T{}, &T{}, 1.5 }
func r15() (int, string, bool)   { return 'x', 1 }
func r16() (float64, complex128) { return 1.5 }
func r17() (int, string)         { return }
func r18() (int, string)         { return two(), 1 }
func r19() (func(), map[string]int) { return func() {}, nil, nil }
func r20() int                   { return (two()) }
func r21() int { return two(), 1 }
func r23() int { return nosuch, 1 }
func r24() (int, int, int) { return 1, nosuch }
func r25() int { return len("ab"), 1 << 70 }
func r27() (int, string) { return nosuch() }
func rec1() { var _ int = recover() }
func rec2() { _ = recover()[0] }
func rec3() int { return recover() }
func rec4() { x := recover(); var _ string = x }
func x1() int { return g(), 1 }
func x2() int { return int, 1 }
func x3() int { return len, 1 }
func x4() (int, int, int) { return g(), 1 }
func g()                         {}
