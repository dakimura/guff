package main

import "net/http"

func main() {
	server := &http.Server{Addr: ":1234"}
	server.ReadTimeout = 0
	if err := server.ListenAndServe(); err != nil {
		panic(err)
	}
}
