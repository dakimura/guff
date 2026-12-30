// The blank identifier inside a function is used by whatever owns it: in a
// function nothing calls it keeps nothing alive.
package blank

type leaf1 int
type leaf2 int
type leaf3 int
type leaf4 int
type leaf5 int
type leaf6 int

func dead1() {
	type _ leaf1
	type _ struct{ l leaf2 }
}

func Live2() {
	type _ leaf3
	type _ struct{ l leaf4 }
}

var dead3 = func() { type _ leaf5 }

var Live4 = func() { type _ leaf6 }

const base1 = 1
const base2 = 2
const base3 = 3
const base4 = 4

func dead5() { const _ = base1 }

func Live6() { const _ = base2 }

var dead7 = func() { const _ = base3 }

var Live8 = func() { const _, x = base4, 1 }

type leaf9 int
type leaf10 int

func dead9() { var _ leaf9 }

func Live10() { var _ leaf10 }

// owned by a variable in use and by one that is not

func two(func()) (int, int) { return 1, 2 }

var a11, b11 = two(func() { type _ struct{ q leaf11 } })

type leaf11 int

func Use11() int { return a11 }
