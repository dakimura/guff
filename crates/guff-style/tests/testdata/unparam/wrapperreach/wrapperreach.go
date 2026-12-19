package wrapperreach

import "fmt"

// Each target type's method m is called four times with a constant from a
// reachable function. The only other call of m is the body of a `$thunk` or
// `$bound` wrapper, taken (and compared to nil, which pins nothing) somewhere
// else. Upstream walks the wrapper's body only when ssautil.AllFunctions
// reaches the function that takes it; then the wrapper's non-constant call
// silences "always receives".

// --- 1. thunk taken in a method of an unexported type nothing calls or boxes.

type t1 struct{}

func (t1) m(a int) int { return a * 2 }

func use1() int { var d t1; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u1 struct{}

func (u1) x() bool { return t1.m != nil }

// --- 2. the same, but a package function calls the method.

type t2 struct{}

func (t2) m(a int) int { return a * 2 }

func use2() int { var d t2; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u2 struct{}

func (u2) x() bool { return t2.m != nil }

func call2() bool { return u2{}.x() }

// --- 3. the method's type is boxed into an interface.

type t3 struct{}

func (t3) m(a int) int { return a * 2 }

func use3() int { var d t3; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u3 struct{}

func (u3) x() bool { return t3.m != nil }

func box3() string { return fmt.Sprint(u3{}) }

// --- 4. an exported type.

type t4 struct{}

func (t4) m(a int) int { return a * 2 }

func use4() int { var d t4; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type U4 struct{}

func (U4) x() bool { return t4.m != nil }

// --- 5. an unexported type embedded in an exported one (promoted).

type t5 struct{}

func (t5) m(a int) int { return a * 2 }

func use5() int { var d t5; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u5 struct{}

func (*u5) x() bool { return t5.m != nil }

type U5 struct{ u5 }

// --- 6. a field of a boxed struct.

type t6 struct{}

func (t6) m(a int) int { return a * 2 }

func use6() int { var d t6; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u6 struct{}

func (u6) x() bool { return t6.m != nil }

type holder6 struct{ in []u6 }

func box6() string { return fmt.Sprint(holder6{}) }

// --- 7. the result of a method of a boxed type.

type t7 struct{}

func (t7) m(a int) int { return a * 2 }

func use7() int { var d t7; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u7 struct{}

func (*u7) x() bool { return t7.m != nil }

type holder7 struct{}

func (holder7) get() *u7 { return nil }

func box7() string { return fmt.Sprint(holder7{}) }

// --- 8. a bound method value in an unreached method.

type t8 struct{}

func (t8) m(a int) int { return a * 2 }

func use8() int { var d t8; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u8 struct{ d t8 }

func (u u8) x() bool { return u.d.m != nil }

// --- 9. a func literal in an unreached method.

type t9 struct{}

func (t9) m(a int) int { return a * 2 }

func use9() int { var d t9; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u9 struct{}

func (u9) x() func() bool { return func() bool { return t9.m != nil } }

// --- 10. a func literal in a reached function.

type t10 struct{}

func (t10) m(a int) int { return a * 2 }

func use10() int { var d t10; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

func lit10() func() bool { return func() bool { return t10.m != nil } }

// --- 11. reached only from an unreached method.

type t11 struct{}

func (t11) m(a int) int { return a * 2 }

func use11() int { var d t11; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type inner11 struct{}

func (inner11) y() bool { return t11.m != nil }

type u11 struct{}

func (u11) x() bool { return inner11{}.y() }

// --- 12. a pointer boxed into an interface.

type t12 struct{}

func (t12) m(a int) int { return a * 2 }

func use12() int { var d t12; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u12 struct{}

func (*u12) x() bool { return t12.m != nil }

func box12() string { return fmt.Sprint(&u12{}) }

// --- 13. a method of an exported generic type.

type t13 struct{}

func (t13) m(a int) int { return a * 2 }

func use13() int { var d t13; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type G13[T any] struct{ v T }

func (G13[T]) x() bool { return t13.m != nil }

// --- 14. a package var initializer.

type t14 struct{}

func (t14) m(a int) int { return a * 2 }

func use14() int { var d t14; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

var ok14 = func() bool { return t14.m != nil }()

// --- 15. a literal written after panic in a reached function.

type t15 struct{}

func (t15) m(a int) int { return a * 2 }

func use15() int { var d t15; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

func dead15() func() bool {
	panic("no")
	return func() bool { return t15.m != nil }
}

// --- 16. an unexported type converted to an interface it implements.

type t16 struct{}

func (t16) m(a int) int { return a * 2 }

func use16() int { var d t16; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u16 struct{}

func (u16) x() bool { return t16.m != nil }

type xer interface{ x() bool }

func box16() xer { return u16{} }

// --- 17. an init function.

type t17 struct{}

func (t17) m(a int) int { return a * 2 }

func use17() int { var d t17; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

func init() { _ = t17.m != nil }

// --- 18. an unexported type embedded in an unexported one that is boxed.

type t18 struct{}

func (t18) m(a int) int { return a * 2 }

func use18() int { var d t18; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u18 struct{}

func (u18) x() bool { return t18.m != nil }

type outer18 struct{ *u18 }

func box18() string { return fmt.Sprint(outer18{}) }

// --- 19. a method of an interface's method's result, the interface boxed.

type t19 struct{}

func (t19) m(a int) int { return a * 2 }

func use19() int { var d t19; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u19 struct{}

func (u19) x() bool { return t19.m != nil }

type getter19 interface{ get() u19 }

func box19(g getter19) string { return fmt.Sprint(&g) }

// --- 20. a single-result bound is `return e(…)`, which fixes e's result —
// but only when the wrapper is reached.

type t20 struct{}

func (t20) e(a int) error { return fmt.Errorf("%d", a*0) }

func (t20) f(a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func use20() { var d t20; _ = d.f(1); _ = d.f(2); _ = d.e(3) }

type u20 struct{ d t20 }

func (u u20) x() bool { return u.d.f != nil }

type t21 struct{}

func (t21) f(a int) error {
	if a > 0 {
		return nil
	}
	return nil
}

func use21() { var d t21; _ = d.f(1); _ = d.f(2) }

type u21 struct{ d t21 }

func (u u21) x() bool { return u.d.f != nil }

func call21() bool { return u21{}.x() }

// --- 22. the type argument of a boxed generic instance, reached through
// the substituted signature of the instance's method.

type Box22[T any] struct{}

func (Box22[T]) Get() (t T) { return }

type t22 struct{}

func (t22) m(a int) int { return a * 2 }

func use22() int { var d t22; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u22 struct{}

func (u22) x() bool { return t22.m != nil }

func box22() string { return fmt.Sprint(Box22[u22]{}) }

// --- 23. the same instance not boxed: the type argument is not reached.

type box23[T any] struct{}

func (box23[T]) get() (t T) { return }

type t23 struct{}

func (t23) m(a int) int { return a * 2 }

func use23() int { var d t23; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u23 struct{}

func (u23) x() bool { return t23.m != nil }

func keep23() box23[u23] { return box23[u23]{} }
