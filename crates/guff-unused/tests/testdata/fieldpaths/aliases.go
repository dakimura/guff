// An alias that writes a struct out owns its fields.
package aliases

// al1

type SAl1 = struct{ a, b int }

func FAl1(s SAl1) any { return s.a }

// al2

type SAl2 = struct{ a, b int }

func deadAl2(s SAl2) any { return s.a }

// al3

type leafAl3 struct{}

type SAl3 = struct {
	a leafAl3
	B leafAl3
	leafAl3
}

func FAl3(s SAl3) any { return 1 }

// al4

type SAl4[P any] = struct{ a, b P }

func FAl4(s SAl4[int]) any { return s.a }

// al5

type AAl5 = BAl5

type BAl5 = struct{ a, b int }

func FAl5(s AAl5) any { return s.a }

// al6

func FAl6() any {
	type S = struct{ a, b int }
	var s S
	return s.a
}

// al7

type SAl7 = *struct{ a, b int }

func FAl7(s SAl7) any { return s.a }

// al8

type SAl8 struct {
	in struct{ a, b int }
	c  []struct{ d int }
}

func FAl8(s SAl8) any { return s.in }

// al9

type coreAl9 struct{}

func (coreAl9) run() {}

type SAl9 = struct{ coreAl9 }

type IAl9 interface{ run() }

func FAl9(i IAl9) { i.run() }

func GAl9(SAl9) {}

// al10

type SAl10 = struct{ a, b int }

func FAl10() any { return SAl10{1, 2} }

func GAl10() any { return []*SAl10{{a: 1}} }
