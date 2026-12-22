package query

import (
	"database/sql"
	"fmt"
)

// G201: a constant declared in another file has no `ast.Object`, so the format
// string is unknown.
func otherFile(db *sql.DB, name string) {
	a := fmt.Sprintf("SELECT a "+selectPlain, name)
	_, _ = db.Query(a)
	b := fmt.Sprintf(selectPlain, name)
	_, _ = db.Query(b)
}
