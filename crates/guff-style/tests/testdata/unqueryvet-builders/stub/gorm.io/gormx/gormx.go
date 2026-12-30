// Package gormx has the names of gorm.io/gormx the check looks at.
package gormx

type DB struct{}

func (db *DB) Select(query any, args ...any) *DB { return db }
