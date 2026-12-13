package main

import (
	"net/http"
	"time"
)

func main() {
	server := &http.Server{Addr: ":1234"}
	server.WriteTimeout = 3 * time.Second
	if err := server.ListenAndServe(); err != nil {
		panic(err)
	}
}
