// Several names in one spec: names[i] reads values[i], and one value is read by
// every name. An object with an unused owner is not reported.
package names

func help1() int { return 1 }
func help2() int { return 1 }
func help3() int { return 1 }
func help4() int { return 1 }

// only one of the two is used

var a1, b1 = help1(), func() int { type gone1 int; return help2() }

func Use1() int { return a1 }

var a2, b2 = help3(), func() int { type gone2 int; return help4() }

func Use2() int { return b2() }

// one value for both

func two(func()) (int, int) { return 1, 2 }

type leaf3 int

var a3, b3 = two(func() {
	type gone int
	type kept struct{ dead int }
	type live leaf3
	const c = 1
	_ = kept{}
	_ = live(c)
})

func Use3() int { return a3 }

var a4, b4 = two(func() {
	type gone int
	type kept struct{ dead int }
	_ = kept{}
})

func Use4() int { return a4 + b4 }

var a5, b5 = two(func() { type gone int })

var a6, _ = two(func() { type gone int })

var a7, _ = two(func() { type gone int })

func Use7() int { return a7 }

var _, _ = two(func() { type gone int })

var A8, b8 = two(func() { type gone int })

// the type of the spec is read by every name

type typ9 int

var a9, b9 typ9 = 1, 2

func Use9() any { return a9 }

type typ10 func()

var a10, b10 typ10 = func() { type gone int }, func() { type gone int }

func Use10() { a10() }

// constants

const base11 = 1
const base12 = 2

const c11, c12 = base11, base12

func Use11() int { return c11 }

const base13 = 1
const base14 = 2

const c13, C14 = base13, base14
