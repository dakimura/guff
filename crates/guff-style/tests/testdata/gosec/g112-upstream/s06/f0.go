package main

import (
	"net/http"
	"time"
)

func main() {
	var server = http.Server{Addr: ":1234"}
	server.ReadTimeout = time.Second
	if err := server.ListenAndServe(); err != nil {
		panic(err)
	}
}
