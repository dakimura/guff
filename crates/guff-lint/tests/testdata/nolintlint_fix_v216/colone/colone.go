package colone

var X = 1
//nolint:lll // column 1 between two declarations: the whole line goes
var Y = 2

const (
	A = 1
//nolint:lll // column 1 inside a const block
	B = 2
)

func f() int {
//nolint:lll // column 1 inside a function body
	return X
}

	//nolint:lll // indented at top level: only the comment goes

var Z = 3 //nolint:lll // after code: only the comment goes

/*nolint:lll*/ var W = 4

//nolint:lll // two in a row, both at column 1
//nolint:lll // second of the pair
var V = 5
