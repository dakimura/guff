// Shapes for govet cgocall beyond x/tools' own testdata. The raw file is
// type-checked again with the cooked package dot-imported, so only exported
// package-level names resolve; arguments are not unparenthesized.
package shapes

// void f(void *ptr) {}
// void g(void *a, void *b) {}
// void h(void) {}
import "C"

import "unsafe"

var pkgSlice []int
var PkgSlice []int

type s struct{ f []int }
type T struct{ f []int }
type U struct{ F []int }
type Alias = T

var PkgT T
var PkgU U

func (v s) m() {
	C.f(unsafe.Pointer(&v)) // receiver of an unexported type: invalid
}

func (v T) M() {
	C.f(unsafe.Pointer(&v)) // receiver of an exported type
}

func (v *T) PM() {
	C.f(unsafe.Pointer(v))
	C.f(unsafe.Pointer(&v.f)) // unexported field through an exported type
}

func helper() []int { return nil }
func Helper() []int { return nil }

func Shapes() {
	C.f(unsafe.Pointer(&pkgSlice)) // unexported package var
	C.f(unsafe.Pointer(&PkgSlice)) // exported package var
	C.f(unsafe.Pointer(&sibling))  // unexported, declared in a non-cgo file
	C.f(unsafe.Pointer(&Sibling))  // exported, declared in a non-cgo file
	var ls s
	C.f(unsafe.Pointer(&ls)) // unexported type
	var lt T
	C.f(unsafe.Pointer(&lt))
	var la Alias
	C.f(unsafe.Pointer(&la))
	h := helper()
	C.f(unsafe.Pointer(&h))
	H := Helper()
	C.f(unsafe.Pointer(&H))
	C.f(unsafe.Pointer(&PkgT.f)) // unexported field of an exported var
	C.f(unsafe.Pointer(&PkgU.F))
	C.f(unsafe.Pointer(&PkgU))
	C.f(unsafe.Pointer(&PkgSlice[0]))

	var c chan int
	C.f((unsafe.Pointer(&c)))
	C.f(unsafe.Pointer((&c)))
	C.f(*(*unsafe.Pointer)((unsafe.Pointer(&c))))
	C.f(*(*unsafe.Pointer)(unsafe.Pointer((&c))))
	C.f(*((*unsafe.Pointer)(unsafe.Pointer(&c))))
	(C.f)(unsafe.Pointer(&c))
	C.g(unsafe.Pointer(&c), unsafe.Pointer(&c))
	C.g(unsafe.Pointer(nil), unsafe.Pointer(&c))
	C.g(unsafe.Pointer(&pkgSlice), unsafe.Pointer(&c))
	C.h()
	_ = C.CBytes([]byte("x"))

	func() {
		var m map[int]int
		C.f(unsafe.Pointer(&m))
	}()
	type local struct{ p *local }
	C.f(unsafe.Pointer(&local{}))
	type bad struct{ f func() }
	C.f(unsafe.Pointer(&bad{}))
	var arr [2]chan int
	C.f(unsafe.Pointer(&arr))
	var pp **[]int
	C.f(unsafe.Pointer(pp))
}

var _ = func() int {
	var m map[int]int
	C.f(unsafe.Pointer(&m))
	return 0
}()

const k = 3

func K() {
	C.f(unsafe.Pointer(uintptr(k)))
}
