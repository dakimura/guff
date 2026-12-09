// Package afterdie calls a no-return helper from another package.
package afterdie

import (
	"net/http"

	"example.com/noctxup/shapes/die"
)

// Dead after die.Die(): not reported.
func after(u string) {
	die.Die()
	http.Get(u)
}

func live(u string) {
	http.Get(u)
}
