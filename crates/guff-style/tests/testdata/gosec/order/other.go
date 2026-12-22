package order

import (
	"database/sql"
	"math/rand"
)

// The query is declared in this file and run in another one or further down.
func byParam(db *sql.DB, p string) {
	query := "SELECT * FROM t WHERE a = " + p; _ = rand.Int()
	db.Query(query)
}

var table = pick(rand.Int())

func pick(int) string { return "" }

var pkgQuery = "SELECT * FROM " + table + pick(rand.Int())
