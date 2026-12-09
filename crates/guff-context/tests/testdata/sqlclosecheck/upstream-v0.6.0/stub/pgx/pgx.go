// Package pgx is a stub of github.com/jackc/pgx/v5 v5.5.4: Rows is an
// interface, Tx an interface and Conn a struct, each with Query returning
// (Rows, error), as upstream.
package pgx

import "context"

type Rows interface {
	Close()
	Err() error
	Next() bool
	Scan(dest ...any) error
	Values() ([]any, error)
	RawValues() [][]byte
	Conn() *Conn
}

type Tx interface {
	Commit(ctx context.Context) error
	Rollback(ctx context.Context) error
	Query(ctx context.Context, sql string, args ...any) (Rows, error)
}

type Conn struct {
	closed bool
}

func (c *Conn) Query(ctx context.Context, sql string, args ...any) (Rows, error) {
	return nil, nil
}
