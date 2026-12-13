package main

import (
	"net/http"
	"time"
)

type app struct {
	public   *http.Server
	internal *http.Server
}

func (a *app) start() error {
	a.public = &http.Server{Addr: ":1234"}
	a.internal = &http.Server{Addr: ":5678"}
	a.internal.ReadHeaderTimeout = 3 * time.Second
	go func() { _ = a.internal.ListenAndServe() }()
	return a.public.ListenAndServe()
}

func main() {
	if err := (&app{}).start(); err != nil {
		panic(err)
	}
}
