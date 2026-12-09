// Package pgxpool is a stub of github.com/jackc/pgx/v5/pgxpool v5.5.4.
package pgxpool

import (
	"context"

	"github.com/jackc/pgx/v5"
)

type Pool struct {
	closed bool
}

func (p *Pool) Query(ctx context.Context, sql string, args ...any) (pgx.Rows, error) {
	return nil, nil
}
