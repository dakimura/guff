// Package query holds the SQL rules, which match the value of a literal and
// join the values of a `+` chain or of an identifier's declaration.
package query

import (
	"database/sql"
	"fmt"
)

const (
	selectPlain   = "SELECT a FROM t WHERE b = %s"
	selectJoined  = "SELECT a FROM t " + "WHERE b = %s"
	selectParen   = ("SELECT a FROM t WHERE b = %s")
	selectEscaped = "SELECT\ta\tFROM\tt\tWHERE\tb = %s"
	selectVerb    = "SELECT a FROM t WHERE b = \x25s"
	selectSplit   = "SELECT" + " a, %" + "s"
	noVerb        = "SELECT\ta\tFROM\tt"
)

// G202: the first operand of the argument itself.
func direct(db *sql.DB, name string) {
	_, _ = db.Query("SELECT\ta\tFROM\tt" + name)
	_, _ = db.Query("SELECT\nFROM" + name)
	_, _ = db.Query("\x53ELECT a" + name)
	_, _ = db.Query("SELECT\x20a" + name)
	_, _ = db.Query(`SELECT\ta` + name)
	_, _ = db.Query("SELECT\va" + name)
	_, _ = db.Query("SELECT\\n" + name)
}

// G202: the declaration of the variable, then a later append.
func later(db *sql.DB, name string) {
	tabs := "SELECT\ta"
	tabs += name
	_, _ = db.Query(tabs)

	hex := "\x53ELECT a"
	hex += name
	_, _ = db.Query(hex)

	raw := `SELECT\ta`
	raw += name
	_, _ = db.Query(raw)

	joined := "SELECT" + " a"
	joined += name
	_, _ = db.Query(joined)

	paren := ("SELECT a FROM t")
	paren += name
	_, _ = db.Query(paren)

	half := "SELECT" + (" a")
	half += name
	_, _ = db.Query(half)
}

// G201: the format string.
func format(db *sql.DB, name string) {
	a := fmt.Sprintf("SELECT\ta\tFROM\tt WHERE b = '%s'", name)
	_, _ = db.Query(a)
	b := fmt.Sprintf("SELECT\ta, b\x25s", name)
	_, _ = db.Query(b)
	c := fmt.Sprintf(`SELECT\ta%s`, name)
	_, _ = db.Query(c)
	d := fmt.Sprintf(selectPlain, name)
	_, _ = db.Query(d)
	e := fmt.Sprintf(selectJoined, name)
	_, _ = db.Query(e)
	f := fmt.Sprintf(selectParen, name)
	_, _ = db.Query(f)
	g := fmt.Sprintf(selectEscaped, name)
	_, _ = db.Query(g)
	h := fmt.Sprintf(selectVerb, name)
	_, _ = db.Query(h)
	i := fmt.Sprintf(selectSplit, name)
	_, _ = db.Query(i)
	j := fmt.Sprintf(noVerb, name)
	_, _ = db.Query(j)
	k := fmt.Sprintf(noVerb+"%s", name)
	_, _ = db.Query(k)
	l := fmt.Sprintf(("SELECT a %s"), name)
	_, _ = db.Query(l)
}

// G201: a local format string, and one that is not a literal at all.
func local(db *sql.DB, name string) {
	head, tail := "SELECT a ", "FROM t WHERE b = %s"
	a := fmt.Sprintf(head, name)
	_, _ = db.Query(a)
	b := fmt.Sprintf(head+tail, name)
	_, _ = db.Query(b)

	sum := "SELECT a " + "FROM t WHERE b = %s"
	c := fmt.Sprintf(sum, name)
	_, _ = db.Query(c)

	alias := selectPlain
	d := fmt.Sprintf(alias, name)
	_, _ = db.Query(d)
	e := fmt.Sprintf("SELECT a %s"+alias, name)
	_, _ = db.Query(e)
}
