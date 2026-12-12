package main

import "net/http"

func handler(w http.ResponseWriter, r *http.Request) {
	x := true
	cookie := &http.Cookie{
		Name:     "session",
		Value:    "abc123",
		Secure:   !x,
		HttpOnly: true,
		SameSite: http.SameSiteStrictMode,
	}
	http.SetCookie(w, cookie)
}
