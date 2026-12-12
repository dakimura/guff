package main

import "net/http"

func handler(w http.ResponseWriter, r *http.Request) {
	cookie := &http.Cookie{
		Name:  "session",
		Value: "abc123",
	}
	http.SetCookie(w, cookie)
}
