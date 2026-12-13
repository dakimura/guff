package main

import (
	"net/http"
	"time"
)

func main() {
	server := &http.Server{
		Addr:              ":1234",
		ReadHeaderTimeout: 0,
		ReadTimeout:       5 * time.Second,
	}
	if err := server.ListenAndServe(); err != nil {
		panic(err)
	}
}
