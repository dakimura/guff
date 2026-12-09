// Package sqlx is a stub of github.com/jmoiron/sqlx v1.3.5: the types and
// methods sqlclosecheck's testdata touches, with the real field and method
// shapes (the embedded *sql.Rows / *sql.Stmt / *sql.DB, NamedStmt's Stmt).
package sqlx

import "database/sql"

type DB struct {
	*sql.DB
	driverName string
}

type Rows struct {
	*sql.Rows
	started bool
}

type Stmt struct {
	*sql.Stmt
	unsafe bool
}

type NamedStmt struct {
	Params      []string
	QueryString string
	Stmt        *Stmt
}

func (n *NamedStmt) Close() error { return n.Stmt.Close() }

func (db *DB) Queryx(query string, args ...interface{}) (*Rows, error) {
	r, err := db.DB.Query(query, args...)
	if err != nil {
		return nil, err
	}
	return &Rows{Rows: r}, err
}

func (db *DB) Preparex(query string) (*Stmt, error) {
	s, err := db.DB.Prepare(query)
	return &Stmt{Stmt: s}, err
}

func (db *DB) PrepareNamed(query string) (*NamedStmt, error) {
	s, err := db.Preparex(query)
	return &NamedStmt{QueryString: query, Stmt: s}, err
}

func (r *Rows) StructScan(dest interface{}) error { return nil }
