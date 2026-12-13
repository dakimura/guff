package main

import (
	"net/http"
	"time"
)

type app struct {
	server *http.Server
}

func (a *app) start() error {
	a.server = &http.Server{Addr: ":1234"}
	a.server.ReadHeaderTimeout = 3 * time.Second
	return a.server.ListenAndServe()
}

func main() {
	if err := (&app{}).start(); err != nil {
		panic(err)
	}
}
