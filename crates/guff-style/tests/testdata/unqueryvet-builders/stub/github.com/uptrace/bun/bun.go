// Package bun has the names of github.com/uptrace/bun the check looks at.
package bun

type DB struct{}

type SelectQuery struct{}

func (db *DB) NewSelect() *SelectQuery                                 { return nil }
func (db *DB) NewRaw(query string, args ...any) *SelectQuery           { return nil }
func (db *DB) Raw(query string, args ...any) *SelectQuery              { return nil }
func (q *SelectQuery) NewSelect() *SelectQuery                         { return q }
func (q *SelectQuery) Model(m any) *SelectQuery                        { return q }
func (q *SelectQuery) Column(columns ...string) *SelectQuery           { return q }
func (q *SelectQuery) ColumnExpr(expr string, args ...any) *SelectQuery { return q }
func (q *SelectQuery) Scan(ctx any, dest ...any) *SelectQuery          { return q }
func (q *SelectQuery) Exec(ctx any, dest ...any) *SelectQuery          { return q }
