package shapes

import (
	"context"
	"database/sql"
)

type user interface{ Use(*sql.Rows) }

type consumer struct{}

func (consumer) Consume(r *sql.Rows)              { _ = r.Err() }
func (consumer) ConsumeMany(r ...*sql.Rows)       {}
func vfixed(r *sql.Rows, rest ...int)             {}
func vfixedTail(n int, rs ...*sql.Rows)           {}
func external(ctx context.Context, r *sql.Rows)   {}

func variadicFixed() {
	rows, _ := db.Query("")
	vfixed(rows, 1, 2)
}

func variadicFixedTail() {
	rows, _ := db.Query("")
	vfixedTail(1, rows)
}

func variadicSpread() {
	rows, _ := db.Query("")
	vfixedTail(1, []*sql.Rows{rows}...)
}

func invoke(u user) {
	rows, _ := db.Query("")
	u.Use(rows)
}

func staticMethod() {
	rows, _ := db.Query("")
	consumer{}.Consume(rows)
}

func staticMethodVariadic() {
	rows, _ := db.Query("")
	consumer{}.ConsumeMany(rows)
}

func boundMethod() {
	rows, _ := db.Query("")
	f := consumer{}.Consume
	f(rows)
}

func funcValue() {
	rows, _ := db.Query("")
	f := sink
	f(rows)
}

func twoArgs() {
	rows, _ := db.Query("")
	external(context.Background(), rows)
}

func loopClosure() {
	for i := 0; i < 2; i++ {
		rows, _ := db.Query("")
		defer func() { _ = rows.Err() }()
	}
}

func reassignLoop() {
	var rows *sql.Rows
	for i := 0; i < 2; i++ {
		rows, _ = db.Query("")
	}
	_ = rows.Err()
}

func closureAssigns() {
	var rows *sql.Rows
	func() {
		rows, _ = db.Query("")
	}()
	_ = rows.Err()
}

func addr() {
	rows, _ := db.Query("")
	p := &rows
	_ = (*p).Err()
}

func connQuery(c *sql.Conn) {
	rows, _ := c.QueryContext(context.Background(), "")
	_ = rows
}

func errAsValue() error {
	rows, _ := db.Query("")
	return rows.Err()
}

func closeOnly() {
	rows, _ := db.Query("")
	defer rows.Close()
}

// go/ssa passes the variadic slice even when the tail is empty (`nil:[]int`),
// so these calls never have the rows as their single argument.
func q() *sql.Rows { r, _ := db.Query(""); return r }

func useOpts(r *sql.Rows, opts ...int) {}

type taker struct{}

func (taker) Take(r *sql.Rows, opts ...int) {}

func emptyTail() {
	useOpts(q())
}

func nonEmptyTail() {
	useOpts(q(), 1)
}

func emptyTailMethod() {
	taker{}.Take(q())
}

func spreadTail() {
	useOpts(q(), []int{}...)
}
