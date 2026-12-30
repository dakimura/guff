package p

import (
	"errors"
	"fmt"
	"io"
	"log"
)

func sink(...string) {}

// Escapes.
func escapes() {
	sink("select\t*\tfrom t")
	sink("\x53ELECT * from t")
	sink("\123ELECT * from t")
	sink("SELECT \u002a FROM t")
	sink("select *\n-- the rest\nfrom t")
	sink("select -- all\n * from t")
	sink("select\v* from t")
	sink(`select\t* from t`)
	sink("ßelect * from t")
	sink("select t.* from t", "select a.*, b.* from a, b")
}

const (
	sel          = "SELECT * "
	first, other = "SELECT ", "* FROM t"
	repeated     = "SELECT * FROM "
	implicit
	typed string = "SELECT * "
	joined       = "SELECT " + "* FROM t"
	paren        = ("SELECT * FROM t")
	number       = 1
	quoted       = "\"SELECT * FROM t"
)

var variable = "SELECT * "

type table struct{ sel, name string }

func concat(name string, n int, t table) {
	sink("select * from " + name)
	sink("select * " + "from " + name)
	sink(name + " (select * from t)")
	sink("SEL" + "ECT * FROM t")
	sink("SELECT " + name + " * FROM t")
	sink(sel + "FROM t")
	sink("x" + sel + later)
	sink(first + name)
	sink(other + first)
	sink(implicit + "x")
	sink(typed + "FROM t")
	sink(joined + "x")
	sink(paren + "x")
	sink(variable + "FROM t")
	sink(otherFile + "FROM t")
	sink(t.sel + "FROM t")
	sink(quoted + "x")
	sink(("select * from " + name))
	sink(("select * " + "from ") + name)
	sink("select " + ("* from " + name))
	sink("select * from " + fmt.Sprint("a"+name))
	sink(fmt.Sprint("select * from "+name) + name)
	sink("SELECT\t" + "*\tFROM t")
	sink("SELECT \"" + "x2a FROM t")
	sink("SELECT * FROM \"" + name + "\"")
	sink("SELECT * FROM `" + name + "`")
	sink(`SELECT
		* FROM "t"
		WHERE a = ` + "'\\'")
	sink(`SELECT -- all
		* FROM ` + name)
	sink("SELECT -- all" + "\n* FROM " + name)
	sink("SELECT id FROM " + name)
	sink("SELECT COUNT(*) FROM " + name)
	sink("select * from information_schema." + name)
	_ = "select * from t" == name
	_ = n + n
	_ = "select * from t" + fmt.Sprint(n+1)
	name += "select * from t"
	name = "select * from t" + name
	var v = "select * from t" + name
	const c = "select * " + "from t"
	return_ := func() string { return "select * from " + name }
	_, _, _ = v, c, return_
}

const later = "FROM t"

func shadowed(sel string) {
	sink(sel + "FROM t")
	{
		const sel = "SELECT id "
		sink(sel + "FROM t")
	}
	{
		sel := "SELECT * "
		sink(sel + "FROM t")
	}
	const local = "SELECT * "
	sink(local + "FROM t")
	func(local string) { sink(local + "FROM t") }("")
	_ = table{sel: sel + "FROM t"}
}

func rangeKeys(m map[string]int, xs []int) {
	for m[sel+"FROM t"] = range xs {
	}
	for m[""], m[sel+"FROM t"] = range xs {
	}
	for sel := range m {
		sink(sel + "FROM t")
	}
}

func splitSelect(name string) {
	sink("select\\" + "x20* FROM t")
	sink("SEL" + "\x45CT * FROM t")
	sink("\xc5\xbfelect * FROM " + name)
	sink("\305\277elect * FROM " + name)
	sink("select-- all\n* FROM " + name)
	sink("select" + " " + "* FROM " + name)
	sink("select" + name + "* FROM t")
	sink(name + "select\"" + "x20*" + " FROM t")
	sink("selected * FROM " + name)
}

type logger struct{ Logger *log.Logger }

func (logger) S() logger                { return logger{} }
func (logger) Printf(string, ...any)    {}
func (logger) Infof(string, ...any)     {}
func Errorf(string, ...any) error       { return nil }
func (logger) Wrapf(error, string) error { return nil }

func format(w io.Writer, q logger, args []any, T, zap, Entry logger) {
	_ = fmt.Sprintf("select * from %s", "t")
	fmt.Printf("select * from %s", "t")
	fmt.Fprintf(w, "select * from %s", "t")
	fmt.Fprintf(w, "%s", "select * from t")
	_ = fmt.Errorf("select * from %s: %w", "t", errors.New("select * from t"))
	_ = fmt.Sprintf(sel)
	_ = fmt.Sprintf(sel + "FROM t")
	_ = fmt.Sprintf("select * from " + "%s", "t")
	_ = fmt.Sprintf(repeated)
	_ = fmt.Sprintf(implicit)
	_ = fmt.Sprintf(first)
	_ = fmt.Sprintf(variable)
	_ = fmt.Sprintf(quoted)
	_ = fmt.Sprintf(("select * from %s"), "t")
	_ = fmt.Sprintf("select\t*\tfrom %s", "t")
	_ = fmt.Sprintf("select t.* from %s", "t")
	_ = fmt.Sprintf("select count(*) from %s", "t")
	_ = fmt.Sprintf("%s", "select * from t")
	_ = fmt.Sprintf("select * from %s", fmt.Sprintf("(select * from %s)", "t"))
	_ = fmt.Sprintln("select * from t")
	_ = Errorf("select * from %s", "t")
	log.Printf("select * from %s", "t")
	q.Logger.Printf("select * from %s", "t")
	q.S().Logger.Printf("select * from %s", "t")
	q.S().Printf("select * from %s", "t")
	q.Printf("select * from %s", "t")
	Entry.Infof("select * from %s", "t")
	zap.S().Infof("select * from %s", "t")
	(fmt.Printf)("select * from %s", "t")
	func(string) {}("select * from t")
	for range args {
		defer fmt.Printf("select * from %s", "t")
		go fmt.Printf(
			"select * from %s", "t")
	}
}
