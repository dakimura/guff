// Package foreignholds reaches its own types only through types declared
// elsewhere: an instance of a generic one holds them, a plain one cannot.
package foreignholds

import (
	"fmt"
	"sync/atomic"

	"example.com/dep"
)

// --- 1. a boxed foreign instance.

type t1 struct{}

func (t1) m(a int) int { return a * 2 }

func use1() int { var d t1; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u1 struct{}

func (u1) x() bool { return t1.m != nil }

func box1() string { return fmt.Sprint(dep.Box[u1]{}) }

// --- 2. a boxed foreign instance of the standard library.

type t2 struct{}

func (t2) m(a int) int { return a * 2 }

func use2() int { var d t2; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u2 struct{}

func (u2) x() bool { return t2.m != nil }

func box2(p *atomic.Pointer[u2]) string { return fmt.Sprint(p) }

// --- 3. a foreign instance nested in another.

type t3 struct{}

func (t3) m(a int) int { return a * 2 }

func use3() int { var d t3; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u3 struct{}

func (u3) x() bool { return t3.m != nil }

func box3() string { return fmt.Sprint(dep.Box[dep.Box[*u3]]{}) }

// --- 4. a foreign instance in a field next to a plain foreign type.

type t4 struct{}

func (t4) m(a int) int { return a * 2 }

func use4() int { var d t4; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u4 struct{}

func (u4) x() bool { return t4.m != nil }

type holder4 struct {
	p dep.Plain
	b []dep.Box[u4]
	q *dep.Plain
}

func box4() string { return fmt.Sprint(holder4{}) }

// --- 5. a foreign instance embedded in an exported type.

type t5 struct{}

func (t5) m(a int) int { return a * 2 }

func use5() int { var d t5; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u5 struct{}

func (u5) x() bool { return t5.m != nil }

type Holder5 struct {
	dep.Plain
	dep.Box[u5]
}

// --- 6. our type embedded after a plain foreign one, promoted from an exported type.

type t6 struct{}

func (t6) m(a int) int { return a * 2 }

func use6() int { var d t6; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u6 struct{}

func (u6) x() bool { return t6.m != nil }

type Holder6 struct {
	*dep.Plain
	u6
}

// --- 7. only a plain foreign type is boxed.

type t7 struct{}

func (t7) m(a int) int { return a * 2 }

func use7() int { var d t7; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u7 struct{}

func (u7) x() bool { return t7.m != nil }

func box7(p dep.Plain) string { return fmt.Sprint(p) }

// --- 8. a boxed func type that names both.

type t8 struct{}

func (t8) m(a int) int { return a * 2 }

func use8() int { var d t8; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u8 struct{}

func (u8) x() bool { return t8.m != nil }

func box8(f func(dep.Plain) u8) string { return fmt.Sprint(&f) }

// --- 9. a boxed map from a plain foreign type to ours.

type t9 struct{}

func (t9) m(a int) int { return a * 2 }

func use9() int { var d t9; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u9 struct{}

func (u9) x() bool { return t9.m != nil }

func box9() string { return fmt.Sprint(map[*dep.Plain]u9{}) }

// --- 10. an unboxed foreign instance.

type t10 struct{}

func (t10) m(a int) int { return a * 2 }

func use10() int { var d t10; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

type u10 struct{}

func (u10) x() bool { return t10.m != nil }

func keep10() dep.Box[u10] { return dep.Box[u10]{} }
