// Package spread passes the operands of Printf as a slice.
package spread

import "fmt"

var global []any

func multi() []any { return nil }

func two() (string, any) { return "", nil }

func three() (string, int, bool) { return "", 0, false }

func literals(b bool) {
	fmt.Printf("%d", []any{"x"}...)
	fmt.Printf("%d %d", []any{"x"}...)
	fmt.Printf("%d", []any{}...)
	fmt.Printf("%d", []any(nil)...)
	fmt.Printf("%d", nil...)
	fmt.Printf("x", []any{}...)
	fmt.Printf("%d %d", []any{1: "x"}...)
	fmt.Printf("%d %d", []any{1: "x", 0: 2}...)
	fmt.Printf("%d %s %d", []any{2: "x", 0: 1}...)
	fmt.Printf("%d", []any{2: 1}...)
	fmt.Printf("%d", []any{2: "x"}...)
	fmt.Printf("%d", []any{3: "x", 1, 2}...)
	fmt.Printf("%t", []any{2: b && len(global) > 0}...)
	fmt.Printf("%d", []any{2: b && len(global) > 0}...)
	fmt.Printf("%d", []any{2: any("x")}...)
	fmt.Printf("%d", []any{2: nil}...)
	fmt.Printf("%d", []any{2: []any{4: "x"}}...)
}

func locals(b bool, param []any) {
	xs := []any{}
	fmt.Printf("%d", xs...)
	var ys []any
	fmt.Printf("%d", ys...)
	zs := []any{2: "x"}
	fmt.Printf("%d", zs...)
	if b {
		fmt.Printf("%d", zs...)
		fmt.Printf("%d", ys...)
		fmt.Printf("%d", xs...)
	}
	zs[0] = 1
	fmt.Printf("%d", zs...)
	zs = []any{2: 1}
	fmt.Printf("%d", zs...)
	zs = []any{}
	fmt.Printf("%d", zs...)
	zs = nil
	fmt.Printf("%d", zs...)
	if b {
		zs = []any{}
	}
	fmt.Printf("%d", zs...)
	fmt.Printf("%d", param...)
	fmt.Printf("%d", param[:0]...)
	fmt.Printf("%d", multi()...)
	fmt.Printf("%d", global...)
	fmt.Printf("%d", append([]any{}, 1)...)
	fmt.Printf("%d", make([]any, 1)...)
	fmt.Printf("%d", make([]any, 0, 3)...)
	fmt.Printf("%d", make([]any, len(param))...)
	fmt.Printf("%d", (*new([]any))...)
	fmt.Printf("%d", param[1:2]...)
	fmt.Printf("%d", []any{2: "x"}[:1]...)
	const n = 0
	fmt.Printf("%d", make([]any, n)...)
}

func merged(b bool) {
	var xs []any
	if b {
		xs = nil
	}
	fmt.Printf("%d", xs...)
	var ys []any
	for range 3 {
		fmt.Printf("%d", ys...)
	}
}

func switched(b bool) {
	xs := []any{}
	for range 3 {
		fmt.Printf("%d", xs...)
	}
	xs = append(xs, 1)
	_ = xs
}

func escaping() {
	xs := []any{}
	f := func() { fmt.Printf("%d", xs...) }
	fmt.Printf("%d", xs...)
	xs = nil
	fmt.Printf("%d", xs...)
	f()
	ys := []any{}
	fmt.Printf("%d", ys...)
	p := &ys
	fmt.Printf("%d", *p...)
	fmt.Printf("%d", ys...)
}

func arrays(b bool) {
	var arr [2]any
	arr[0] = 1
	arr[1] = "x"
	fmt.Printf("%d %d", arr[:]...)
	fmt.Printf("%d %d", arr[:]...)
	var one [2]any
	one[0] = 1
	one[1] = "x"
	fmt.Printf("%d %d", one[:]...)
	p := new([2]any)
	fmt.Printf("%d %d", p[:]...)
	q := new([2]any)
	q[0] = "x"
	fmt.Printf("%d %d", q[:1]...)
	r := new([2]any)
	if b {
		r[0] = "x"
	}
	fmt.Printf("%d %d", r[:]...)
	s := &[2]any{}
	fmt.Printf("%d %d", s[:]...)
	t := &[2]any{1, "x"}
	fmt.Printf("%d %d", t[:]...)
	u := [2]any{1: "x"}
	fmt.Printf("%d %d", u[:]...)
	v := [2]any{}
	fmt.Printf("%d %d", v[:]...)
	w := new([2]any)
	i := 0
	w[i] = "x"
	fmt.Printf("%d", w[:]...)
	x := new([2]any)
	fmt.Println(x[0])
	fmt.Printf("%d", x[:]...)
	y := new([2]any)
	y[0], y[1] = "x", 1
	fmt.Printf("%d %d", y[:]...)
	z := new([2]any)
	z[0] = "x"
	fmt.Printf("%d %d", z[:]...)
	z[1] = "y"
}

func chained() {
	fmt.Printf(two())
	fmt.Printf(three2())
}

func three2() (string, []int) { return "", nil }

type args []any

func namedSlice() {
	fmt.Printf("%d", args{}...)
	fmt.Printf("%d", args(nil)...)
	fmt.Printf("%d", args{2: "x"}...)
	var a args
	fmt.Printf("%d", a...)
	b := args{}
	fmt.Printf("%d", b...)
	fmt.Printf("%d", []any(args{2: "x"})...)
	fmt.Printf("%d", []any(b)...)
}

type opts struct{ args []any }

func fields(o opts) {
	fmt.Printf("%d", o.args...)
	fmt.Printf("%d", opts{}.args...)
	var z opts
	fmt.Printf("%d", z.args...)
	l := opts{args: []any{}}
	fmt.Printf("%d", l.args...)
}

var (
	_ = fmt.Sprintf("%d", []any{}...)
	_ = fmt.Sprintf("%d", []any{2: "x"}...)
	_ = fmt.Sprintf("%d", []any(nil)...)
	_ = fmt.Sprintf("%d", "x")
)
