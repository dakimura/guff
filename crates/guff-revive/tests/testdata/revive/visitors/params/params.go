// Package params holds parameters and receivers that are only spelled, not
// used, in the body.
package params

type pair struct{ name, value int }

func (pair) name2() {}

func shadowed(name int) int {
	{
		name := 1
		_ = name
	}
	return 0
}

func field(name int, p pair) int  { return p.name }
func label(name int) {
name:
	for {
		break name
	}
}
func structField(name int) { _ = struct{ name int }{} }
func litKey(name int) { _ = pair{name: 1} }
func litKeyUsed(name, value int) { _ = pair{name: name, value: 1} }
func nested(name int) { _ = func(name int) { _ = name } }
func inner(name int) { _ = func(other int) { _ = name } }
func reassigned(name int) { name, x := 1, 2; _ = x }
func selfInit(name int) { { name := name; _ = name } }
func typeName(name any) { { type name int; _ = name(1) } }
func switched(x any) {
	switch x := x.(type) {
	case int:
		_ = x
	}
}
func rangeVar(i int) {
	for i := range 3 {
		_ = i
	}
}
func variadic(rest ...int) {}
func blank(_ int, used int) { _ = used }
func proto(func(inner int))  {}

var lit = func(name int) { _ = pair{}.name }

func (p pair) recvShadowed() {
	{
		p := 1
		_ = p
	}
}
func (value pair) recvField() int { return pair{}.value }
func (p pair) recvUsed() int      { return p.name }
func (p *pair) recvLit()          { _ = struct{ p int }{p: 1} }

func generic[T any](v T, w T) T {
	var zero T
	_ = w
	return zero
}
