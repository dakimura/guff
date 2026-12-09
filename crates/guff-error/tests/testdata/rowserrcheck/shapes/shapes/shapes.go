package shapes

import (
	"database/sql"
	"fmt"

	"example.com/shapes/rowsif"
)

var db *sql.DB

var globalRows *sql.Rows

type holder struct{ rows *sql.Rows }

func variadicSink(rs ...*sql.Rows) {}

func sink(rs *sql.Rows) {}

func extSink(r *sql.Rows) { fmt.Println(r) }

func variadic() {
	rows, _ := db.Query("") // go/ssa packs the argument
	variadicSink(rows)
}

func plainSink() {
	rows, _ := db.Query("") // callee has a body
	sink(rows)
}

func printed() {
	rows, _ := db.Query("")
	fmt.Println(rows)
}

func methodValue() {
	rows, _ := db.Query("")
	f := rows.Err
	_ = f()
}

func methodExpr() {
	rows, _ := db.Query("")
	_ = (*sql.Rows).Err(rows)
}

func field() {
	rows, _ := db.Query("")
	h := holder{rows: rows}
	_ = h.rows.Err()
}

func fieldPtr() {
	rows, _ := db.Query("")
	h := &holder{}
	h.rows = rows
	_ = h.rows.Err()
}

func global() {
	globalRows, _ = db.Query("")
}

func deferClosure() {
	rows, _ := db.Query("")
	defer func() {
		_ = rows.Err()
	}()
}

func goClosure() {
	rows, _ := db.Query("")
	go func() {
		_ = rows.Err()
	}()
}

func uncalledClosure() {
	rows, _ := db.Query("")
	_ = func() error { return rows.Err() }
}

func closureNoUse() {
	rows, _ := db.Query("")
	f := func() { fmt.Println("x") }
	f()
	_ = rows
}

func reassignedClosure() {
	var rows *sql.Rows
	f := func() { _ = rows.Err() }
	rows, _ = db.Query("")
	f()
}

func deferErr() {
	rows, _ := db.Query("")
	defer rows.Err()
}

func loop() {
	for i := 0; i < 3; i++ {
		rows, _ := db.Query("")
		for rows.Next() {
		}
	}
}

func unreachable() {
	panic("x")
	rows, _ := db.Query("")
	_ = rows
}

func recursive(rs *sql.Rows, n int) {
	if n > 0 {
		recursive(rs, n-1)
	}
}

func callsRecursive() {
	rows, _ := db.Query("")
	recursive(rows, 3)
}

func namedResult() (rows *sql.Rows, err error) {
	rows, err = db.Query("")
	return
}

func stmt(s *sql.Stmt) {
	rows, _ := s.Query()
	_ = rows
}

func tx(t *sql.Tx) error {
	rows, err := t.Query("")
	if err != nil {
		return err
	}
	return rows.Err()
}

func ifaceRows(c rowsif.Conn) {
	rows, _ := c.Query("")
	for rows.Next() {
	}
}

func ifaceRowsOK(c rowsif.Conn) {
	rows, _ := c.Query("")
	_ = rows.Err()
}

func ifaceImpl(c rowsif.Conn) {
	r, _ := c.QueryImpl("")
	_ = r
}

func slices() {
	var all []*sql.Rows
	rows, _ := db.Query("")
	all = append(all, rows)
	_ = all
}

func mapRows() {
	m := map[string]*sql.Rows{}
	rows, _ := db.Query("")
	m["a"] = rows
}

func chanRows(ch chan *sql.Rows) {
	rows, _ := db.Query("")
	ch <- rows
}

func returnsAny() any {
	rows, _ := db.Query("")
	return rows
}

func generic[T any](x T) {
	rows, _ := db.Query("")
	_ = rows
}

type S struct{}

func (S) method() {
	rows, _ := db.Query("")
	_ = rows.Next()
}

func (s *S) ptrMethod() {
	rows, _ := db.QueryContext(nil, "")
	_ = rows.Err()
}

var _ = func() int {
	rows, _ := db.Query("") // package var initializer: not in SrcFuncs
	_ = rows
	return 0
}()

func init() {
	rows, _ := db.Query("")
	_ = rows
}

func ifElse(b bool) {
	var rows *sql.Rows
	if b {
		rows, _ = db.Query("a")
	} else {
		rows, _ = db.Query("b")
	}
	_ = rows.Err()
}

func switchErr(b bool) {
	rows, _ := db.Query("a")
	switch {
	case b:
		_ = rows.Err()
	}
}

func closurePassed() {
	rows, _ := db.Query("")
	run(func() { _ = rows.Err() })
}

func run(f func()) { f() }

func errInClosureArg() {
	rows, _ := db.Query("")
	func(r *sql.Rows) { _ = r.Err() }(rows)
}

func nestedClosure() {
	func() {
		rows, _ := db.Query("")
		func() {
			_ = rows.Err()
		}()
	}()
}
