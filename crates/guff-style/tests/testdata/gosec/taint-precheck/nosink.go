// Package nosink has tainted values and nothing to pour them into: a `go` or a
// `defer` of a sink is not a sink call.
package nosink

import (
	"log"
	"net/http"
	"os"
	"strings"
)

func other(s string) string { return strings.ToUpper(s) }

// Handler is an entry point.
func Handler(w http.ResponseWriter, r *http.Request) {
	defer log.Print(r.FormValue("a"))
	go log.Print(os.Getenv("B"))
	_ = other(r.FormValue("c"))
}
