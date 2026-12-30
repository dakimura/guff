// Package rangefunc ranges over iterators that always panic. go/ssa ends the
// block behind a call that cannot return, but not behind the call a range
// statement makes.
package rangefunc

func boom(yield func() bool)             { panic("p") }
func boom1(yield func(int) bool)         { panic("p") }
func boom2(yield func(int, string) bool) { panic("p") }
func gboom[T any](yield func(T) bool)    { panic("p") }
func mk() func(func(int) bool)           { panic("p") }
func fine(yield func() bool)             { yield() }

type t struct{}

func (t) it(yield func(int) bool) { panic("p") }

func use(int) {}

func f1(a, b int) {
	for range boom {
	}
	println(a)
}

func f2(a, b int) {
	for range boom {
		println(b)
	}
	println(a)
}

func f3(a, b int) {
	for i := range boom1 {
		println(i)
	}
	println(a)
}

func f4(a, b int) {
	for i, s := range boom2 {
		println(i, s)
	}
	println(a)
}

func f5(a, b int) {
	for i := range (t{}).it {
		println(i)
	}
	println(a)
}

func f6(a, b int) {
	for i := range gboom[int] {
		println(i)
	}
	println(a)
}

func f7(a, b int) {
	for i := range mk() {
		println(i)
	}
	println(a)
}

func f8(a, b int) {
	for range fine {
	}
	println(a)
}

func f9(a, b int) {
	boom(nil)
	println(a)
}

func f10(a, b int) {
	for range func(yield func() bool) { panic("p") } {
	}
	println(a)
}

func f11(a, b int) int {
	for range boom {
		return b
	}
	return a
}

func f12(a, b int) {
	for i := range t.it2(t{}) {
		println(i)
	}
	println(a)
}

func (t) it2() func(func(int) bool) { return func(func(int) bool) { panic("p") } }

func Main() {
	f1(1, 2)
	f1(3, 4)
	f2(1, 2)
	f2(3, 4)
	f3(1, 2)
	f3(3, 4)
	f4(1, 2)
	f4(3, 4)
	f5(1, 2)
	f5(3, 4)
	f6(1, 2)
	f6(3, 4)
	f7(1, 2)
	f7(3, 4)
	f8(1, 2)
	f8(3, 4)
	f9(1, 2)
	f9(3, 4)
	f10(1, 2)
	f10(3, 4)
	println(f11(1, 2), f11(3, 4))
	f12(1, 2)
	f12(3, 4)
}
