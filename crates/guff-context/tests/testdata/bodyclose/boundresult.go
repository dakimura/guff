package boundresult

import (
	"net/http"
	"net/http/httptest"
)

// A method value: StaticCallee is the `Result$bound` wrapper, whose name is
// not "Result" and whose Pkg is nil, so upstream does not exempt it.
func boundValue() int {
	rec := httptest.NewRecorder()
	f := rec.Result
	resp := f()
	return resp.StatusCode
}

// The direct call is exempt.
func direct() int {
	rec := httptest.NewRecorder()
	resp := rec.Result()
	return resp.StatusCode
}

// A method expression: StaticCallee is the method itself.
func methodExpr() int {
	rec := httptest.NewRecorder()
	resp := (*httptest.ResponseRecorder).Result(rec)
	return resp.StatusCode
}

var _ http.Handler
