// Package uses pins which uses of a string variable stringsbuilder accepts,
// where the variable may be declared, and in what order the uses may come.
// Each function is one shape; the comment says what golangci-lint answers.
package uses

import "fmt"

func use(...any) {}

// --- where the variable lives ---

// want: a package-level function literal.
var PkgLit = func(xs []string) string {
	s := ""
	for _, x := range xs {
		s += x
	}
	return s
}

// want: a function literal inside a package-level composite literal.
var PkgMap = map[string]func([]string) string{
	"a": func(xs []string) string {
		var s string
		for _, x := range xs {
			s += x
		}
		return s
	},
}

type T struct{ f string }

// want: a method.
func (T) Method(xs []string) string {
	s := ""
	for _, x := range xs {
		s += x
	}
	return s
}

// want: a nested function literal.
func Nested(xs []string) func() string {
	return func() string {
		s := ""
		for _, x := range xs {
			s += x
		}
		return s
	}
}

// want: the += is in a closure inside the loop.
func ClosureAssign(xs []string) string {
	s := ""
	for _, x := range xs {
		func() { s += x }()
	}
	return s
}

// want: the += is in a closure that a loop encloses only from within.
func LoopInClosure(xs []string) string {
	s := ""
	func() {
		for _, x := range xs {
			s += x
		}
	}()
	return s
}

// --- the declaration ---

// no: the init statement of an if.
func IfInit(xs []string) {
	if s := ""; len(xs) > 0 {
		for _, x := range xs {
			s += x
		}
		use(s)
	}
}

// no: the init statement of a switch.
func SwitchInit(xs []string) {
	switch s := ""; {
	default:
		for _, x := range xs {
			s += x
		}
		use(s)
	}
}

// no: the init statement of a for.
func ForInit(xs []string) {
	for s := ""; len(s) < 10; {
		s += "x"
		use(s)
	}
}

// no: the label stands between the block and the assignment.
func Labeled(xs []string) string {
	goto l
l:
	s := ""
	for _, x := range xs {
		s += x
	}
	return s
}

// want: a case clause and a comm clause body.
func Clauses(xs []string, c chan int) {
	switch len(xs) {
	case 1:
		s := ""
		for _, x := range xs {
			s += x
		}
		use(s)
	}
	select {
	case <-c:
		s := "a"
		for _, x := range xs {
			s += x
		}
		use(s)
	}
}

// no: two variables in one :=.
func TwoShort(xs []string) string {
	s, n := "", 1
	for _, x := range xs {
		s += x
	}
	use(n)
	return s
}

// want: the last spec of a group.
func GroupLast(xs []string) string {
	var (
		n int
		s string
	)
	for _, x := range xs {
		s += x
	}
	use(n)
	return s
}

// want: the last spec of a group, with an initializer.
func GroupLastInit(xs []string) string {
	var (
		n int
		s = "a"
	)
	for _, x := range xs {
		s += x
	}
	use(n)
	return s
}

// no: not the last spec.
func GroupFirst(xs []string) string {
	var (
		s string
		n int
	)
	for _, x := range xs {
		s += x
	}
	use(n)
	return s
}

// no: two names in one spec.
func TwoNames(xs []string) string {
	var s, t string
	for _, x := range xs {
		s += x
	}
	use(t)
	return s
}

// no: a parameter and a named result are not local variables.
func ParamResult(xs []string, p string) (r string) {
	for _, x := range xs {
		p += x
		r += x
	}
	use(p)
	return r
}

// no: a type switch's variable has no definition of its own.
func TypeSwitch(xs []string, v any) {
	switch s := v.(type) {
	case string:
		for _, x := range xs {
			s += x
		}
		use(s)
	}
}

type str string

// no: a named string type.
func NamedString(xs []str) str {
	var s str
	for _, x := range xs {
		s += x
	}
	return s
}

// want: an empty constant, spelled three ways.
func EmptyInits(xs []string) {
	const empty = ""
	a := ("")
	for _, x := range xs {
		a += x
	}
	use(a)
	b := empty
	for _, x := range xs {
		b += x
	}
	use(b)
	var c = "" + ""
	for _, x := range xs {
		c += x
	}
	use(c)
}

// --- assignments ---

// no: a plain assignment.
func Assign(xs []string) string {
	s := ""
	for _, x := range xs {
		s += x
	}
	s = "z"
	return s
}

// no: a plain assignment to the parenthesized variable.
func AssignParen(xs []string) string {
	s := ""
	for _, x := range xs {
		s += x
	}
	(s) = "z"
	return s
}

// no: one of several assigned variables, either side.
func AssignFirst(xs []string) {
	s := ""
	for _, x := range xs {
		s += x
	}
	s, _ = "", 1
}

// no: the last of several.
func AssignLast(xs []string) {
	s := ""
	for _, x := range xs {
		s += x
	}
	_, s = 1, ""
}

// no: := that reuses the variable.
func Redeclare(xs []string) {
	s := ""
	for _, x := range xs {
		s += x
	}
	s, n := "", 1
	use(s, n)
}

// want: the variable is on both sides of one +=, which is a use after it; no
// later assignment.
func Double(xs []string) {
	s := "a"
	for range xs {
		s += s
	}
}

// want: a parenthesized += next to a plain one.
func ParenAssign(xs []string) string {
	s := ""
	for _, x := range xs {
		(s) += x
		s += x
	}
	return s
}

// no: only a parenthesized +=, which makes no candidate.
func ParenAssignOnly(xs []string) string {
	s := ""
	for _, x := range xs {
		(s) += x
	}
	return s
}

// no: the += comes after a use.
func UseThenAssign(xs []string) string {
	s := ""
	for _, x := range xs {
		use(s)
		s += x
	}
	return s
}

// no: a += after the loop, after a use.
func UseBetween(xs []string) string {
	s := ""
	for _, x := range xs {
		s += x
	}
	use(s)
	s += "z"
	return s
}

// no: no += in a loop.
func NoLoop(x string) string {
	s := ""
	s += x
	s += x
	return s
}

// no: the loop encloses the declaration too.
func DeclInLoop(xs []string) {
	for _, x := range xs {
		s := "a"
		s += x
		use(s)
	}
}

// want: a loop inside the one that holds the declaration.
func InnerLoop(xs []string) {
	for range xs {
		s := "a"
		s += "b"
		for _, x := range xs {
			s += x
		}
		use(s)
	}
}

// want: the += is in the loop's own post statement.
func PostStmt() string {
	s := ""
	for i := 0; i < 3; s += "x" {
		i++
	}
	return s
}

// no: nothing reads the variable.
func NeverRead(xs []string) {
	var s string
	for _, x := range xs {
		s += x
	}
}

// --- other uses ---

// no: its address.
func Addr(xs []string) {
	s := ""
	for _, x := range xs {
		s += x
	}
	use(&s)
}

// no: its address, parenthesized.
func AddrParen(xs []string) {
	s := ""
	for _, x := range xs {
		s += x
	}
	use(&(s))
}

// want: every way to read it.
func Reads(xs []string, c chan string, m map[string]int) string {
	s := ""
	for _, x := range xs {
		s += x
	}
	use(s[0], s[1:], xs[0][len(s):], len(s), (s), ((s)))
	use(T{f: s}, []string{s}, map[string]string{s: s}, [1]string{0: s})
	use(any(s).(string), m[s], []byte(s), s == "", !(s == ""), -len(s))
	go use(s)
	defer use(s)
	defer func() { use(s) }()
	c <- s
	select {
	case c <- s:
	}
	switch s {
	case "a", s:
	}
	switch any(s).(type) {
	}
	for range s {
	}
	for i := len(s); i < len(s); i += len(s) {
	}
	for i := range len(s) {
		use(i)
	}
	if t := s; t == s {
		use(t)
	} else if s == "" {
		use(t)
	}
	m[s]++
	m[s] = 1
	var v, w = s, fmt.Sprint(s)
	use(v, w)
	var arr [3]int
	arr[len(s)] += 1
	goto done
done:
	use(s)
	return s
}

// want: the variable's name also names a field, a key and a label.
func SameName(xs []string) string {
	type box struct{ s string }
	s := ""
	for _, x := range xs {
		s += x
	}
	b := box{s: "k"}
	b.s = "z"
	use(&b.s)
	return s
}

// --- two candidates ---

// The outer fix spans the inner variable: only the outer one is reported.
func Overlap(xs []string) string {
	a := ""
	for _, x := range xs {
		b := ""
		for _, y := range xs {
			b += y
		}
		a += x + b
	}
	return a
}

// The outer variable is rejected, so the inner one is reported.
func OverlapRejected(xs []string) string {
	a := ""
	for _, x := range xs {
		b := ""
		for _, y := range xs {
			b += y
		}
		a += x + b
	}
	a = "z"
	return a
}

// want: two variables of one name, one inside the other's scope.
func Shadowed(xs []string) string {
	s := "o"
	if len(xs) > 3 {
		s := "i"
		for _, x := range xs {
			s += x
		}
		use(s)
	}
	return s
}
