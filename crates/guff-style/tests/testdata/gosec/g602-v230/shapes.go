// G602 shapes specific to guff-ssa (unpacked variadics, MakeSlice, per-variable
// nil constants) measured against golangci-lint 2.16.0 (gosec v2.30.0).

package x

import "fmt"

func mkCap() {
	s := make([]int, 0, 2)
	b := append(s, 1)
	fmt.Println(b[1]) // len 1
	fmt.Println(b[0])
}

func mkLenCap() {
	s := make([]int, 1, 4)
	b := append(s, 1, 2)
	fmt.Println(b[3])
	fmt.Println(b[2])
}

func mkLen() {
	s := make([]int, 2)
	b := append(s, 1)
	fmt.Println(b[3])
	fmt.Println(b[2])
}

func mkVarLen(n int) {
	s := make([]int, n, 3)
	b := append(s, 1)
	fmt.Println(b[4])
	fmt.Println(b[3])
}

func spreadLit() {
	b := append([]int{1}, []int{2, 3}...)
	fmt.Println(b[3])
	fmt.Println(b[2])
}

func spreadNil() {
	var n []int
	b := append([]int{1}, n...)
	fmt.Println(b[1])
}

func spreadStr() {
	b := append([]byte("a"), "bc"...)
	fmt.Println(b[2])
	fmt.Println(b[1])
}

func convStr() {
	b := append([]byte("ab"), 'c')
	fmt.Println(b[3])
	fmt.Println(b[2])
}

func appendNone() {
	b := append([]int{1, 2})
	fmt.Println(b[2])
}

func nested() {
	b := append(append([]int{}, 1), 2)
	fmt.Println(b[2])
	fmt.Println(b[1])
}

func twoNil() {
	var a []int
	var b []int
	if len(a) == 2 {
		fmt.Println(a[1])
		fmt.Println(b[1])
	}
}

func nilTwoGuards() {
	var a []int
	if len(a) == 2 {
		fmt.Println(a[1])
	}
	if len(a) == 3 {
		fmt.Println(a[2])
	}
}

func nilElse() {
	var a []int
	if len(a) == 2 {
		fmt.Println("x")
	} else {
		fmt.Println(a[1])
	}
}

func nilOffset() {
	var a []int
	if len(a)-1 == 1 {
		fmt.Println(a[1])
		fmt.Println(a[2])
	}
}

func guardGE(p []int) {
	s := make([]int, 0)
	use(s)
	if len(p) >= 2 {
		fmt.Println(p[1])
	}
}

func use(p []int) {
	if len(p) >= 2 {
		fmt.Println(p[1])
		fmt.Println(p[2])
		fmt.Println(p[:2])
		fmt.Println(p[:3])
	}
	if 1 < len(p) {
		fmt.Println(p[1])
	}
	if len(p) != 0 {
		fmt.Println(p[0])
		fmt.Println(p[1])
	}
	if len(p) == 0 {
		return
	}
	fmt.Println(p[0])
	if len(p) < 3 {
		return
	}
	fmt.Println(p[2])
}

func useEq(p []int) {
	if len(p) == 2 {
		fmt.Println(p[1])
		fmt.Println(p[:2])
		fmt.Println(p[:1:2])
	} else {
		fmt.Println(p[1])
	}
}

func callers() {
	use([]int{})
	useEq([]int{})
	lastOf([]int{})
}

func lastOf(a []int) int {
	if n := len(a); n > 0 {
		return a[n-1]
	}
	if n := len(a); n >= 2 {
		return a[n-2]
	}
	return 0
}

func appendGuard() {
	b := append([]int{}, 1)
	if len(b) > 3 {
		fmt.Println(b[2])
	}
	fmt.Println(b[1])
}

// make with a constant length below a constant capacity: upstream starts
// tracking at the length (ComputeSliceNewCap of new([M]T)[:n]).
func mk_a() byte {
	s := make([]byte, 2, 4)
	return s[3]
}

func mk_b() []int {
	s := make([]int, 2, 4)
	t := append(s, 1)
	return t[:4]
}

func mk_c() byte {
	s := make([]byte, 0, 4)
	return s[3]
}

func mk_d() byte {
	s := make([]byte, 2, 4)
	return s[5]
}

func mk_e(n int) byte {
	s := make([]byte, n, 4)
	return s[3]
}

func mk_f() []byte {
	s := make([]byte, 2, 4)
	return s[:3]
}

func mk_g() byte {
	s := make([]byte, 3)
	return s[3]
}

func mk_h() []byte {
	s := make([]byte, 2, 4)
	return s[1:4]
}

func mk_i() byte {
	s := make([]byte, 2, 4)
	t := s[:]
	return t[3]
}
