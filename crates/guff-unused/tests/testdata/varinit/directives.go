// Which line a `//lint:ignore U1000` covers: that of the node `ast.NewCommentMap`
// attaches the comment to.
package directives

var V1 = func() int {
	type (
		//lint:ignore U1000 kept
		t1 int
		t2 int
	)
	const (
		//lint:ignore U1000 kept
		c1 = 1

		c2 = 2
	)
	type t3 int
	return 0
}()

func after1() {}

type S2 struct {
	//lint:ignore U1000 kept
	f1 int
	f2 int //lint:ignore U1000 kept
	f3 int
	//lint:ignore U1000 the field above, an empty line follows

	f4 int

	//lint:ignore U1000 kept
	f5, f6 int
}

func after2() {}

type (
	//lint:ignore U1000 kept
	s3 struct{ q int }

	s4 struct{ q int }
)

//lint:ignore U1000 the group, not what is in it
type (
	s5 int
)

//lint:ignore U1000 kept
func f6() {
}

func f7() {
} //lint:ignore U1000 the function that ends here

func f8() {
}

//lint:ignore U1000 kept, the line below a declaration that has one below it
func f9() {}

func f10() {}
//lint:ignore U1000 the function above

func f11() {}

//lint:ignore U1000 the first line only
var a12,
	b12 int

type S13 struct {
	f struct {
		//lint:ignore U1000 kept
		g int
	}
	//lint:ignore U1000 at the end of the struct
}

func f14() {
	//lint:ignore U1000 inside
}

type s15 struct { //lint:ignore U1000 after the brace
	q int
}

type s16 struct {
	q int
} //lint:ignore U1000 after the end

//lint:ignore U1000,SA1000 a list
var v17 int

//lint:ignore SA1000,U1000 a list
var v18 int

//lint:ignore SA1000 another check
var v19 int

//lint:ignore  U1000 two blanks
var v20 int

//lint:ignore U1000
var v21 int

/* a */ //lint:ignore U1000 the second comment of the group
var v22 int

//lint:ignore U1000 the last in the file
