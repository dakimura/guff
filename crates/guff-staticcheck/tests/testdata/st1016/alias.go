package alias

// Which methods ST1016 counts: those whose receiver type is the type itself.
// "want" marks the lines golangci-lint 2.16.0 reports.

// Silent: only `a` counts. An alias is not the type, and a method named _ is in
// no method set.
type C1 int
type C1A = C1

func (a C1) M()   {}
func (b C1A) N()  {}
func (c C1) _()   {}
func (d *C1A) O() {}

// Reported: an alias of a pointer is looked through.
type C2 int
type C2P = *C2

func (a C2) M()  {} // want 1x "a", 1x "b"
func (b C2P) N() {}

// Reported at Mid: Apex sorts first but does not count.
type C3 int
type C3A = C3

func (z C3A) Apex() {}
func (c C3) _()     {}
func (b C3) Zeta()  {}
func (a C3) Mid()   {} // want 1x "a", 1x "b"

// Silent: a pointer to an alias.
type C4 int
type C4A = C4
type C4P = *C4A

func (a C4) M()  {}
func (b C4P) N() {}

// Reported once for the type, not once per spelling.
type C5 int
type C5P = *C5
type C5Q = C5P

func (p C5Q) B()    {} // want 1x "p", 1x "q", 2x "r"
func (q C5P) C()    {}
func (r C5) D()     {}
func (r (*C5)) E()  {}

// Silent: the alias alone.
type C6 int
type C6A = C6

func (p C6A) B() {}
func (q C6A) C() {}

// Silent: the other method is named _.
type C7 int

func (p C7) Q()  {}
func (q *C7) _() {}

// C8 has a method in alias_more.go.
type C8 int
type C8P = *C8

func (a C8) Zeta() {}
