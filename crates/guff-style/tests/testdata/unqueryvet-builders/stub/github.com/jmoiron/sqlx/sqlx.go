// Package sqlx has the names of github.com/jmoiron/sqlx the check looks at.
package sqlx

type DB struct{}

func Get(db *DB, dest any, query string) error { return nil }

func (db *DB) Select(dest any, query string, args ...any) error { return nil }
func (db *DB) Get(dest any, query string, args ...any) error    { return nil }
func (db *DB) Queryx(query string, args ...any) error           { return nil }
func (db *DB) QueryRowx(query string, args ...any) error        { return nil }
func (db *DB) MustExec(query string, args ...any) error         { return nil }
func (db *DB) NamedExec(query string, arg any) error            { return nil }
func (db *DB) NamedQuery(query string, arg any) error           { return nil }
func (db *DB) Preparex(query string) error                      { return nil }
