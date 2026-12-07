package http

import (
	"net/http"
)

type TestResponseWriter struct {
	StatusCode int
	Output     string
	header     http.Header
}

func (rw *TestResponseWriter) Header() http.Header {
	panic("stub")
}
func (rw *TestResponseWriter) Write(bytes []byte) (int, error) {
	panic("stub")
}
func (rw *TestResponseWriter) WriteHeader(i int) {
	panic("stub")
}
