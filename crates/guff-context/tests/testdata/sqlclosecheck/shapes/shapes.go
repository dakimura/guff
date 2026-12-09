package shapes

import (
	"context"
	"database/sql"
	"fmt"
	"log"
)

// Shapes where sqlclosecheck's SSA referrer walk (defer_only.go) and an AST
// reading of the same code part ways. Each function is one shape; the golden
// file records which of them upstream reports.

type holder struct {
	rows *sql.Rows
	stmt *sql.Stmt
}

var globalRows *sql.Rows

func use(r *sql.Rows)                {}
func useAny(v any)                   {}
func useMany(rs ...*sql.Rows)        {}
func useTail(n int, rs ...*sql.Rows) {}
func closeIt(r *sql.Rows)            { r.Close() }
func closeNothing(r *sql.Rows)       {}
func closeAny(r *sql.Rows)           { defer r.Close() }

// 1. Deferred close through a helper that closes.
func DeferHelperCloses(db *sql.DB) {
	rows, _ := db.Query("q")
	defer closeIt(rows)
}

// 2. Deferred helper that does not close.
func DeferHelperForgets(db *sql.DB) {
	rows, _ := db.Query("q")
	defer closeNothing(rows)
}

// 3. Passed to a call as the last use.
func PassedLast(db *sql.DB) {
	rows, _ := db.Query("q")
	use(rows)
}

// 4. Passed, then used again.
func PassedThenUsed(db *sql.DB) {
	rows, _ := db.Query("q")
	use(rows)
	rows.Next()
}

// 5. Passed into a variadic tail.
func PassedVariadic(db *sql.DB) {
	rows, _ := db.Query("q")
	useMany(rows)
}

// 6. Variadic tail after a fixed argument.
func PassedVariadicTail(db *sql.DB) {
	rows, _ := db.Query("q")
	useTail(1, rows)
}

// 7. Boxed into an interface.
func Boxed(db *sql.DB) {
	rows, _ := db.Query("q")
	useAny(rows)
	rows.Next()
}

// 8. Stored into a struct field.
func StoredField(db *sql.DB) *holder {
	h := &holder{}
	rows, _ := db.Query("q")
	h.rows = rows
	return h
}

// 9. Stored into a global.
func StoredGlobal(db *sql.DB) {
	rows, _ := db.Query("q")
	globalRows = rows
}

// 10. Stored into a slice element.
func StoredSlice(db *sql.DB) []*sql.Rows {
	s := make([]*sql.Rows, 1)
	rows, _ := db.Query("q")
	s[0] = rows
	return s
}

// 11. Stored into a map.
func StoredMap(db *sql.DB, m map[string]*sql.Rows) {
	rows, _ := db.Query("q")
	m["a"] = rows
}

// 12. Closed in a deferred closure.
func DeferClosure(db *sql.DB) {
	rows, _ := db.Query("q")
	defer func() {
		rows.Close()
	}()
}

// 13. Closed in a deferred closure that takes the rows as argument.
func DeferClosureArg(db *sql.DB) {
	rows, _ := db.Query("q")
	defer func(r *sql.Rows) {
		r.Close()
	}(rows)
}

// 14. Closed in a closure that is called, not deferred.
func CalledClosure(db *sql.DB) {
	rows, _ := db.Query("q")
	f := func() {
		rows.Close()
	}
	f()
}

// 15. Not closed; captured by a closure that reads it.
func CapturedRead(db *sql.DB) {
	rows, _ := db.Query("q")
	f := func() {
		rows.Next()
	}
	f()
}

// 16. Returned.
func Returned(db *sql.DB) (*sql.Rows, error) {
	rows, err := db.Query("q")
	return rows, err
}

// 17. Returned only on one path; closed on none.
func ReturnedSometimes(db *sql.DB, b bool) (*sql.Rows, error) {
	rows, err := db.Query("q")
	if b {
		return nil, err
	}
	return rows, err
}

// 18. Unrelated target-typed result returned.
func ReturnsOtherRows(db *sql.DB, other *sql.Rows) *sql.Rows {
	rows, _ := db.Query("q")
	rows.Next()
	return other
}

// 19. Closed, not deferred, in a loop.
func CloseInLoop(db *sql.DB) {
	for i := 0; i < 2; i++ {
		rows, _ := db.Query("q")
		rows.Close()
	}
}

// 20. Prepared statement, deferred close.
func StmtDeferred(db *sql.DB) {
	stmt, _ := db.Prepare("q")
	defer stmt.Close()
}

// 21. Prepared statement, never closed.
func StmtLeak(db *sql.DB) {
	stmt, _ := db.Prepare("q")
	stmt.Exec()
}

// 22. Statement stored in a struct field.
func StmtField(db *sql.DB) holder {
	var h holder
	stmt, _ := db.Prepare("q")
	h.stmt = stmt
	return h
}

// 23. tx.Stmt: one-result call.
func TxStmt(tx *sql.Tx, s *sql.Stmt) {
	st := tx.Stmt(s)
	st.Exec()
}

// 24. tx.Stmt deferred close.
func TxStmtDeferred(tx *sql.Tx, s *sql.Stmt) {
	st := tx.Stmt(s)
	defer st.Close()
}

// 25. Result discarded.
func Discarded(db *sql.DB) {
	db.Query("q")
}

// 26. Assigned to blank.
func Blank(db *sql.DB) {
	_, _ = db.Query("q")
}

// 27. Context variant, closed via defer.
func QueryContext(ctx context.Context, db *sql.DB) {
	rows, err := db.QueryContext(ctx, "q")
	if err != nil {
		log.Fatal(err)
	}
	defer rows.Close()
}

// 28. Both arms of an if close (not deferred).
func CloseBothArms(db *sql.DB, b bool) {
	rows, _ := db.Query("q")
	if b {
		rows.Close()
		return
	}
	rows.Close()
}

// 29. Deferred method value.
func DeferMethodValue(db *sql.DB) {
	rows, _ := db.Query("q")
	c := rows.Close
	defer c()
}

// 30. Closed through fmt (passed last via interface).
func Printed(db *sql.DB) {
	rows, _ := db.Query("q")
	fmt.Println(rows)
}

// 31. Closed through a pointer.
func ThroughPointer(db *sql.DB) {
	rows, _ := db.Query("q")
	p := &rows
	defer (*p).Close()
}

// 32. Closed in a go statement.
func GoClose(db *sql.DB) {
	rows, _ := db.Query("q")
	go rows.Close()
}

// 33. Deferred helper that defers the close.
func DeferHelperDefers(db *sql.DB) {
	rows, _ := db.Query("q")
	defer closeAny(rows)
}

// 34. Closed in a closure that is never called.
func UncalledClosure(db *sql.DB) {
	rows, _ := db.Query("q")
	_ = func() {
		rows.Close()
	}
}

// 35. Error check then deferred close, rows reassigned from a phi.
func PhiDeferred(db *sql.DB, b bool) {
	var rows *sql.Rows
	if b {
		rows, _ = db.Query("a")
	} else {
		rows, _ = db.Query("b")
	}
	defer rows.Close()
}

// 36. Close via a method on a struct embedding the rows.
type wrap struct{ *sql.Rows }

func Embedded(db *sql.DB) {
	rows, _ := db.Query("q")
	w := wrap{rows}
	defer w.Close()
}

// 37. Closed only in a deferred closure that does not reference rows.
func DeferUnrelatedClosure(db *sql.DB) {
	rows, _ := db.Query("q")
	rows.Next()
	defer func() {
		log.Println("done")
	}()
}

// 38. Close before Next — non-deferred, single.
func CloseEarly(db *sql.DB) {
	rows, _ := db.Query("q")
	rows.Close()
	rows.Next()
}

// 39. Passed as second argument, last.
func PassedSecond(db *sql.DB) {
	rows, _ := db.Query("q")
	fmt.Sprint(1, rows)
}

// 40. Passed twice to the same call.
func use2(a, b *sql.Rows) {}

func PassedTwice(db *sql.DB) {
	rows, _ := db.Query("q")
	use2(rows, rows)
}

// 41. Passed to a function literal called immediately.
func PassedToLiteral(db *sql.DB) {
	rows, _ := db.Query("q")
	func(r *sql.Rows) {
		r.Next()
	}(rows)
}

// 42. Close called on rows via a deferred closure, plus Next after.
func DeferClosureThenUse(db *sql.DB) {
	rows, _ := db.Query("q")
	defer func() { _ = rows.Close() }()
	for rows.Next() {
	}
}

// 43. (A deferred helper that defers itself is left out: upstream's
// checkClosed recurses into it until the stack overflows.)

// 44. Close inside a closure stored in a variable and deferred.
func DeferStoredClosure(db *sql.DB) {
	rows, _ := db.Query("q")
	cleanup := func() { rows.Close() }
	defer cleanup()
}

// 45. Generic function body.
func Generic[T any](db *sql.DB, v T) T {
	rows, _ := db.Query("q")
	rows.Next()
	return v
}

// 46. Close via a non-deferred helper.
func HelperNotDeferred(db *sql.DB) {
	rows, _ := db.Query("q")
	closeIt(rows)
}

// 47. Close assigned through a pointer to struct field and deferred close of field.
func FieldDeferred(db *sql.DB) {
	var h holder
	h.rows, _ = db.Query("q")
	defer h.rows.Close()
}

// 48. Close on a field loaded later, not deferred.
func FieldClosedLater(db *sql.DB) {
	h := &holder{}
	h.rows, _ = db.Query("q")
	h.rows.Close()
}

// 49. Reassigned in a loop and never read: the φs only feed each other.
func LoopNeverRead(db *sql.DB, n int) {
	var rows *sql.Rows
	for i := 0; i < n; i++ {
		rows, _ = db.Query("q")
	}
	_ = rows
}

// 50. Reassigned in a loop and read after it.
func LoopReadAfter(db *sql.DB, n int) {
	var rows *sql.Rows
	for i := 0; i < n; i++ {
		rows, _ = db.Query("q")
	}
	if rows != nil {
		defer rows.Close()
	}
}

// 51. Both arms assign; only a nil check reads the φ.
func ArmsNilCheck(db *sql.DB, b bool) bool {
	var rows *sql.Rows
	if b {
		rows, _ = db.Query("a")
	} else {
		rows, _ = db.Query("b")
	}
	return rows == nil
}

// Referrer order: a value whose last referrer is a pass is settled, and "last"
// is go/ssa's order (dominator-tree preorder as lift rewrites the loads).

func scanInto(r *sql.Rows, v *int) {}

type scanner interface{ ScanRows(r *sql.Rows, v *int) error }

// 52. Next in the loop header, passed in the body: the pass is last.
func LoopPassedInBody(db *sql.DB) int {
	rows, _ := db.Query("q")
	var n int
	for rows.Next() {
		scanInto(rows, &n)
	}
	return n
}

// 53. The same through an interface method.
func LoopPassedInBodyIface(db *sql.DB, s scanner) int {
	rows, _ := db.Query("q")
	var n int
	for rows.Next() {
		if err := s.ScanRows(rows, &n); err != nil {
			return 0
		}
	}
	return n
}

// 54. Passed in a loop body, then read after the loop: the read is last.
func LoopPassedThenRead(db *sql.DB) {
	rows, _ := db.Query("q")
	for i := 0; i < 3; i++ {
		use(rows)
	}
	rows.Next()
}

// 55. Passed in one arm, read in the other.
func ArmsPassRead(db *sql.DB, b bool) {
	rows, _ := db.Query("q")
	if b {
		rows.Next()
	} else {
		use(rows)
	}
}

// 56. Read in one arm, passed in the other.
func ArmsReadPass(db *sql.DB, b bool) {
	rows, _ := db.Query("q")
	if b {
		use(rows)
	} else {
		rows.Next()
	}
}

// Order is the order lift reaches the *loads*, not where their users sit; and
// `append` packs its tail like any variadic call.

func check(r *sql.Rows, e error)       {}
func helper(r *sql.Rows) any           { return nil }
func headTail(a *sql.Rows, b ...*sql.Rows) {}

// 57. Appended: go/ssa stores it into append's varargs array.
func Appended(db *sql.DB) []*sql.Rows {
	var out []*sql.Rows
	rows, _ := db.Query("q")
	out = append(out, rows)
	return out
}

// 58. Passed first, read in a later argument: the read is last.
func PassedThenReadInArgs(db *sql.DB) {
	rows, _ := db.Query("q")
	check(rows, rows.Err())
}

// 59. The same through an interface conversion.
func BoxedThenReadInArgs(db *sql.DB) {
	rows, _ := db.Query("q")
	fmt.Println(rows, rows.Err())
}

// 60. Receiver loaded before the argument that passes it: the pass is last.
func ReceiverThenPassed(db *sql.DB) {
	rows, _ := db.Query("q")
	rows.Scan(helper(rows))
}

// 61. Once as a fixed argument, once in the variadic tail.
func HeadAndTail(db *sql.DB) {
	rows, _ := db.Query("q")
	headTail(rows, rows)
}

// 62. Closed by defer, then appended.
func DeferredThenAppended(db *sql.DB) {
	rows, _ := db.Query("q")
	defer rows.Close()
	_ = append([]*sql.Rows{}, rows)
}
