// Package noimport never imports net/http or database/sql, so upstream's
// typeFuncs resolves none of those keys (direct imports only) and nothing
// here is reported.
package noimport

import (
	"log"

	"example.com/noctxup/shapes/helper"
)

func noImport(url string) {
	helper.Client().Get(url)
	helper.DB().Query("x")
	var w helper.Wrap
	w.Get(url)
}

func afterFatal() {
	log.Fatal("x")
	helper.Client().Get("u")
}
