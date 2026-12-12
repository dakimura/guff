package main

import "net/http"

func handler(w http.ResponseWriter, r *http.Request) {
	x := r.TLS == nil
	cookie := &http.Cookie{
		Name:     "session",
		Value:    "abc123",
		Secure:   true,
		HttpOnly: !x,
		SameSite: http.SameSiteStrictMode,
	}
	http.SetCookie(w, cookie)
}
