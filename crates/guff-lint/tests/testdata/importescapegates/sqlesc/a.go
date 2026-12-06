// Package sqlesc: database/sql imported through an octal escape.
package sqlesc

import s "database/\163ql"

func Query(db *s.DB) {
	rows, err := db.Query("select 1")
	if err != nil {
		return
	}
	for rows.Next() {
	}
}
