package main

import (
	"net/http"
	"time"
)

type app struct {
	server http.Server
}

func main() {
	var a app
	a.server = http.Server{Addr: ":1234"}
	a.server.ReadTimeout = 3 * time.Second
	if err := a.server.ListenAndServe(); err != nil {
		panic(err)
	}
}
