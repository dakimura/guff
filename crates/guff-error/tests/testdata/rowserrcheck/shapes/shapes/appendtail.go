package shapes

import (
	"database/sql"

	"example.com/shapes/rowsif"
)

// `append`'s tail is packed by go/ssa like any variadic call: the rows'
// referrer there is the Store into the varargs array, not the call. Neither
// counts as checking the rows (the array's address is referred to only by
// that Store; `append` is not named Err and has no body), so upstream
// reports each of these unless Err is called on the rows themselves.

var keep []*sql.Rows

func appendOnly() {
	rows, _ := db.Query("")
	keep = append(keep, rows)
}

func appendThenErr() {
	rows, _ := db.Query("")
	keep = append(keep, rows)
	_ = rows.Err()
}

func appendErrBefore() {
	rows, _ := db.Query("")
	_ = rows.Err()
	keep = append(keep, rows)
}

func appendTwo() {
	a, _ := db.Query("")
	b, _ := db.Query("")
	keep = append(keep, a, b)
	_ = b.Err()
}

func appendSameTwice() {
	rows, _ := db.Query("")
	keep = append(keep, rows, rows)
}

func appendCallResult() {
	keep = append(keep, q())
}

func appendSpread() {
	rows, _ := db.Query("")
	keep = append(keep, []*sql.Rows{rows}...)
}

func appendLocalIndex() {
	rows, _ := db.Query("")
	rs := append([]*sql.Rows(nil), rows)
	_ = rs[0].Err()
}

func appendInClosure() {
	rows, _ := db.Query("")
	func() { keep = append(keep, rows) }()
}

func appendInClosureErr() {
	rows, _ := db.Query("")
	func() {
		keep = append(keep, rows)
		_ = rows.Err()
	}()
}

func appendPhi(b bool) {
	r1, _ := db.Query("")
	r2, _ := db.Query("")
	r := r1
	if b {
		r = r2
	}
	keep = append(keep, r)
}

var keepIf []rowsif.Rows

func appendIface(c rowsif.Conn) {
	rows, _ := c.Query("")
	keepIf = append(keepIf, rows)
}

func appendIfaceErr(c rowsif.Conn) {
	rows, _ := c.Query("")
	keepIf = append(keepIf, rows)
	_ = rows.Err()
}
