// Package iface has an interface sink only, and it is in the second file.
package iface

import "net/http"

// Handler is an entry point: its request is tainted.
func Handler(w http.ResponseWriter, r *http.Request) {
	write(w, []byte(r.FormValue("q")))
	own(w)
}
