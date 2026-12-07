package assert

import (
	"net/http"
	"net/url"
)

func httpCode(handler http.HandlerFunc, method, url string, values url.Values) (int, error) {
	panic("stub")
}
func HTTPSuccess(t TestingT, handler http.HandlerFunc, method, url string, values url.Values, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func HTTPRedirect(t TestingT, handler http.HandlerFunc, method, url string, values url.Values, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func HTTPError(t TestingT, handler http.HandlerFunc, method, url string, values url.Values, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func HTTPStatusCode(t TestingT, handler http.HandlerFunc, method, url string, values url.Values, statuscode int, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func HTTPBody(handler http.HandlerFunc, method, url string, values url.Values) string {
	panic("stub")
}
func HTTPBodyContains(t TestingT, handler http.HandlerFunc, method, url string, values url.Values, str interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func HTTPBodyNotContains(t TestingT, handler http.HandlerFunc, method, url string, values url.Values, str interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
