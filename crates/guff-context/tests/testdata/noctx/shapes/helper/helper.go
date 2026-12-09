// Package helper hands out net/http and database/sql values to a package
// that imports neither.
package helper

import (
	"database/sql"
	"net/http"
)

func Client() *http.Client { return nil }
func DB() *sql.DB          { return nil }

type Wrap struct{ http.Client }
