// Package postgres has the names of github.com/go-jet/jet/v2/postgres the check looks at.
package postgres

type Projection interface{ Project() }

type ColumnList []Projection

func (ColumnList) Project() {}

type Table struct{ AllColumns ColumnList }

type View struct{}

func (View) AllColumns() ColumnList { return nil }
func (View) Star() ColumnList       { return nil }
func (View) Raw(sql string) int     { return 0 }

type Statement struct{}

var STAR Projection

var AllColumns Projection

func SELECT(p Projection, ps ...Projection) Statement         { return Statement{} }
func RawStatement(sql string, args ...any) Statement          { return Statement{} }
func (s Statement) FROM(t any) Statement                      { return s }
func (s Statement) UNION(p ...Projection) Statement           { return s }
func (s Statement) RawStatement(sql string, a ...any) Statement { return s }
