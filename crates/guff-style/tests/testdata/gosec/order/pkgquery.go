package order

import "database/sql"

func byPackageVar(db *sql.DB) {
	_, _ = db.Query(pkgQuery)
}
