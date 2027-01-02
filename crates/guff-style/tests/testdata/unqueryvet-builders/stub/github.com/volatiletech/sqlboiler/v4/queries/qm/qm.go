// Package qm has the names of github.com/volatiletech/sqlboiler/v4/queries/qm the check looks at.
package qm

type QueryMod interface{ Apply() }

type Query struct{}

func Select(columns ...string) QueryMod { return nil }
func Where(clause string) QueryMod      { return nil }

func NewQuery(mods ...QueryMod) *Query { return nil }

func (q *Query) All(ctx any) error   { return nil }
func (q *Query) One(ctx any) error   { return nil }
func (q *Query) Count(ctx any) error { return nil }
