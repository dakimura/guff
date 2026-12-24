package iface

import (
	"net/http"
	"os"
)

func write(w http.ResponseWriter, b []byte) {
	_, _ = w.Write(b) // want: from Handler
}

func own(w http.ResponseWriter) {
	_, _ = w.Write([]byte(os.Args[0])) // want
}
