// Package sqlraw: database/sql imported as a raw string literal.
package sqlraw

import s `database/sql`

func Query(db *s.DB) {
	rows, err := db.Query("select 1")
	if err != nil {
		return
	}
	for rows.Next() {
	}
}
