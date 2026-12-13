package main

import (
	"net/http"
	"time"
)

func serve(timeout time.Duration) error {
	server := &http.Server{
		Addr:              ":1234",
		ReadHeaderTimeout: timeout,
	}
	return server.ListenAndServe()
}

func main() {
	if err := serve(3 * time.Second); err != nil {
		panic(err)
	}
}
