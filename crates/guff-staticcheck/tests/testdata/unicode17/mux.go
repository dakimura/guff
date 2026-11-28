package mux

import "net/http"

func Register(h http.HandlerFunc) {
	// Wildcard names made of letters/digits Unicode 16 and 17 added.
	http.HandleFunc("/{Ɤ}", h)
	http.HandleFunc("/x/{࢏𐵀}", h)
	// Control: an ASCII wildcard.
	http.HandleFunc("/y/{id}", h)
	// Not a wildcard: a symbol.
	http.HandleFunc("/z/{§}", h)
}
