// Package pgx has the names of github.com/jackc/pgx/v5 the check looks at.
package pgx

type Conn struct{}

type Tx interface {
	Query(ctx any, sql string, args ...any) error
}

func (c *Conn) Query(ctx any, sql string, args ...any) error     { return nil }
func (c *Conn) QueryRow(ctx any, sql string, args ...any) error  { return nil }
func (c *Conn) Exec(ctx any, sql string, args ...any) error      { return nil }
func (c *Conn) Prepare(ctx any, name, sql string) error          { return nil }
func (c *Conn) QueryFunc(ctx any, sql string, args ...any) error { return nil }
func (c *Conn) SendBatch(ctx any, sql string) error              { return nil }
