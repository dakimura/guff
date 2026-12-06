// Package sqlplain: the plain spelling, for comparison.
package sqlplain

import s "database/sql"

func Query(db *s.DB) {
	rows, err := db.Query("select 1")
	if err != nil {
		return
	}
	for rows.Next() {
	}
}
