// Package names holds declarations whose names matter.
package names

import "strings"

// Exported is not local.
var Exported = func(Param int) (Result int) {
	Local := Param
	Local = func(Hidden int) int {
		Inner := Hidden
		return Inner
	}(1)
	var Declared, Second int
	const Konst = 1
	var (
		First  int
		Unseen int
	)
	type Ty struct {
		F func(Arg int)
	}
	_ = func(Lit int) { Deep := 1; _ = Deep }
	_ = struct{ F func(Field int) }{func(Fine int) {}}
	return Local + Declared + Second + Konst + First + Unseen
}

func function(Param int, _ func(Nested int)) (Result int) {
	for Index := range 3 {
		Result += Index
	}
	if V, OK := any(1).(int); OK {
		Result = V
	}
	return
}

// GetValue and friends promise a value.
func GetValue()        {}
func getValue()        {}
func GETVALUE()        {}
func Getter()          {}
func Get()             {}
func Get1()            {}
func Get_it()          {}
func GetÜber()         {}
func getwd()           {}
func GetErr() error    { return nil }
func GetInto(p *int)   {}

type holder struct{}

func (holder) GetName()       {}
func (holder) getAll(n int)   {}
func (holder) GetOK() (int, bool) { return 0, true }

func confusing() (int, int)                { return 0, 0 }
func confusingMap() (map[string]int, map[string]int) { return nil, nil }
func confusingFunc() (func(a int) error, func(a int) error) { return nil, nil }
func confusingIface() (interface{ M() }, interface{ M() }) { return nil, nil }
func confusingTwo() (int, string, int)     { return 0, "", 0 }
func confusingNamed() (a int, b int)       { return 0, 0 }
func confusingChan() (<-chan int, chan<- int) { return nil, nil }

func modifies(a, b int, s []int, p *int) {
	a = 1
	a++
	b += 2
	(b) = 3
	s[0] = 1
	*p = 2
	a, c := 3, 4
	_ = c
	_ = func(d int) {
		d = 1
		a = 2
	}
	{
		b := 5
		b = 6
		_ = b
	}
	for a = range 3 {
	}
}

func after() {
	var a int
	a = 1
	_ = a
}

func flagNested(a, b bool) {
	if a {
		if b {
		}
	}
}
func flagBinary(b bool, n int)    { if n == 1 && !b {} }
func flagCall(b bool)             { if check(b) {} }
func flagField(a bool, h holder2) { if h.a {} }
func flagLit(b bool)              { if func() bool { return b }() {} }
func flagInner(a, b bool, n int) {
	if n == 1 {
		if b || a {
		}
	}
}
func flagElse(a, b bool, n int) {
	if n == 1 {
	} else if b {
	} else if a {
	}
}
func flagNever(a bool) {
	for a {
	}
	switch {
	case a:
	}
}

func parenBool(a (bool)) {
	if a {
	}
}

type holder2 struct{ a, b bool }

func check(bool) bool { return true }

func Test_function()   {}
func Exported_func()   {}
func has_underscore()  {}

var _ = strings.ToUpper

func builtins(max int) { min := max; _ = min }
