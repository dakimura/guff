package httptest

import (
	"io"
	"net/http"
)

func NewRequest(method, target string, body io.Reader) *http.Request { return &http.Request{} }
