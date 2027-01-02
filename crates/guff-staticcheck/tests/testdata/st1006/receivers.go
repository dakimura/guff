package pkg

// ST1006 looks at the methods of a type's method set whose receiver type is
// that very type. "want" marks the lines golangci-lint 2.16.0 reports.

type T int

func (this T) M1() {} // want
func (_ T) M2()    {} // want

// A method named _ is in no method set.
func (this T) _() {}
func (_ T) _()    {}

// Parentheses change nothing.
func (self *(T)) M3()  {} // want
func (self (*T)) M4()  {} // want

// An alias of the type is not the type.
type (
	A = T
	B = A
)

func (self A) M5()   {}
func (self *A) M6()  {}
func (_ B) M7()      {}
func (self *B) M8()  {}
func (self (A)) M9() {}

// An alias of a pointer is looked through ...
type (
	P  = *T
	PP = P
)

func (self P) N1()   {} // want
func (_ P) N2()      {} // want
func (self PP) N3()  {} // want
func (self (P)) N4() {} // want

// ... but not twice.
type PA = *A

func (self PA) N5() {}

// The receiver of a generic type's method is an instantiation.
type (
	G[X any]              struct{ v X }
	H[X any]              int
	G2[K comparable, V any] struct{}
)

func (this G[X]) M()     {}
func (_ *G[Y]) N()       {}
func (self H[_]) M()     {}
func (self *G2[K, V]) M() {}

// Embedding: the promoted methods are reported once, where they are declared.
type E struct{ T }

func (this E) M1() {} // want

type I interface{ Do() }
type J struct{ I }

func (self *J) K() {} // want
