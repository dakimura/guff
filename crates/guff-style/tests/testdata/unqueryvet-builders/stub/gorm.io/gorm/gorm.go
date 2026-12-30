// Package gorm has the names of gorm.io/gorm the check looks at.
package gorm

type DB struct{ Error error }

type Alias = DB

type Chain[T any] struct{}

func G[T any](db *DB) Chain[T] { return Chain[T]{} }

func (c Chain[T]) Select(query string, args ...any) Chain[T] { return c }

func Raw(sql string) *DB { return nil }

func (db *DB) Model(value any) *DB                { return db }
func (db *DB) Table(name string) *DB              { return db }
func (db *DB) Select(query any, args ...any) *DB  { return db }
func (db *DB) Where(query any, args ...any) *DB   { return db }
func (db *DB) Raw(sql string, values ...any) *DB  { return db }
func (db *DB) Exec(sql string, values ...any) *DB { return db }
func (db *DB) Find(dest any, conds ...any) *DB    { return db }
func (db *DB) First(dest any, conds ...any) *DB   { return db }
func (db *DB) Scan(dest any) *DB                  { return db }
