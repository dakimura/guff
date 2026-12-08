package require

import (
	http "net/http"
	url "net/url"
	time "time"
	assert "github.com/ghetzel/testify/assert"
)

func Condition(t TestingT, comp assert.Comparison, msgAndArgs ...interface{}) {
	panic("stub")
}
func Conditionf(t TestingT, comp assert.Comparison, msg string, args ...interface{}) {
	panic("stub")
}
func Contains(t TestingT, s interface{}, contains interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Containsf(t TestingT, s interface{}, contains interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func DirExists(t TestingT, path string, msgAndArgs ...interface{}) {
	panic("stub")
}
func DirExistsf(t TestingT, path string, msg string, args ...interface{}) {
	panic("stub")
}
func ElementsMatch(t TestingT, listA interface{}, listB interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func ElementsMatchf(t TestingT, listA interface{}, listB interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Empty(t TestingT, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Emptyf(t TestingT, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Equal(t TestingT, expected interface{}, actual interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func EqualError(t TestingT, theError error, errString string, msgAndArgs ...interface{}) {
	panic("stub")
}
func EqualErrorf(t TestingT, theError error, errString string, msg string, args ...interface{}) {
	panic("stub")
}
func EqualValues(t TestingT, expected interface{}, actual interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func EqualValuesf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Equalf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Error(t TestingT, err error, msgAndArgs ...interface{}) {
	panic("stub")
}
func Errorf(t TestingT, err error, msg string, args ...interface{}) {
	panic("stub")
}
func Eventually(t TestingT, condition func() bool, waitFor time.Duration, tick time.Duration, msgAndArgs ...interface{}) {
	panic("stub")
}
func Eventuallyf(t TestingT, condition func() bool, waitFor time.Duration, tick time.Duration, msg string, args ...interface{}) {
	panic("stub")
}
func Exactly(t TestingT, expected interface{}, actual interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Exactlyf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Fail(t TestingT, failureMessage string, msgAndArgs ...interface{}) {
	panic("stub")
}
func FailNow(t TestingT, failureMessage string, msgAndArgs ...interface{}) {
	panic("stub")
}
func FailNowf(t TestingT, failureMessage string, msg string, args ...interface{}) {
	panic("stub")
}
func Failf(t TestingT, failureMessage string, msg string, args ...interface{}) {
	panic("stub")
}
func False(t TestingT, value bool, msgAndArgs ...interface{}) {
	panic("stub")
}
func Falsef(t TestingT, value bool, msg string, args ...interface{}) {
	panic("stub")
}
func FileExists(t TestingT, path string, msgAndArgs ...interface{}) {
	panic("stub")
}
func FileExistsf(t TestingT, path string, msg string, args ...interface{}) {
	panic("stub")
}
func Greater(t TestingT, e1 interface{}, e2 interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func GreaterOrEqual(t TestingT, e1 interface{}, e2 interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func GreaterOrEqualf(t TestingT, e1 interface{}, e2 interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Greaterf(t TestingT, e1 interface{}, e2 interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func HTTPBodyContains(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, str interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func HTTPBodyContainsf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, str interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func HTTPBodyNotContains(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, str interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func HTTPBodyNotContainsf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, str interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func HTTPError(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, msgAndArgs ...interface{}) {
	panic("stub")
}
func HTTPErrorf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, msg string, args ...interface{}) {
	panic("stub")
}
func HTTPRedirect(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, msgAndArgs ...interface{}) {
	panic("stub")
}
func HTTPRedirectf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, msg string, args ...interface{}) {
	panic("stub")
}
func HTTPSuccess(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, msgAndArgs ...interface{}) {
	panic("stub")
}
func HTTPSuccessf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, msg string, args ...interface{}) {
	panic("stub")
}
func Implements(t TestingT, interfaceObject interface{}, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Implementsf(t TestingT, interfaceObject interface{}, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func InDelta(t TestingT, expected interface{}, actual interface{}, delta float64, msgAndArgs ...interface{}) {
	panic("stub")
}
func InDeltaMapValues(t TestingT, expected interface{}, actual interface{}, delta float64, msgAndArgs ...interface{}) {
	panic("stub")
}
func InDeltaMapValuesf(t TestingT, expected interface{}, actual interface{}, delta float64, msg string, args ...interface{}) {
	panic("stub")
}
func InDeltaSlice(t TestingT, expected interface{}, actual interface{}, delta float64, msgAndArgs ...interface{}) {
	panic("stub")
}
func InDeltaSlicef(t TestingT, expected interface{}, actual interface{}, delta float64, msg string, args ...interface{}) {
	panic("stub")
}
func InDeltaf(t TestingT, expected interface{}, actual interface{}, delta float64, msg string, args ...interface{}) {
	panic("stub")
}
func InEpsilon(t TestingT, expected interface{}, actual interface{}, epsilon float64, msgAndArgs ...interface{}) {
	panic("stub")
}
func InEpsilonSlice(t TestingT, expected interface{}, actual interface{}, epsilon float64, msgAndArgs ...interface{}) {
	panic("stub")
}
func InEpsilonSlicef(t TestingT, expected interface{}, actual interface{}, epsilon float64, msg string, args ...interface{}) {
	panic("stub")
}
func InEpsilonf(t TestingT, expected interface{}, actual interface{}, epsilon float64, msg string, args ...interface{}) {
	panic("stub")
}
func IsType(t TestingT, expectedType interface{}, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func IsTypef(t TestingT, expectedType interface{}, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func JSONEq(t TestingT, expected string, actual string, msgAndArgs ...interface{}) {
	panic("stub")
}
func JSONEqf(t TestingT, expected string, actual string, msg string, args ...interface{}) {
	panic("stub")
}
func YAMLEq(t TestingT, expected string, actual string, msgAndArgs ...interface{}) {
	panic("stub")
}
func YAMLEqf(t TestingT, expected string, actual string, msg string, args ...interface{}) {
	panic("stub")
}
func Len(t TestingT, object interface{}, length int, msgAndArgs ...interface{}) {
	panic("stub")
}
func Lenf(t TestingT, object interface{}, length int, msg string, args ...interface{}) {
	panic("stub")
}
func Less(t TestingT, e1 interface{}, e2 interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func LessOrEqual(t TestingT, e1 interface{}, e2 interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func LessOrEqualf(t TestingT, e1 interface{}, e2 interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Lessf(t TestingT, e1 interface{}, e2 interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Nil(t TestingT, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Nilf(t TestingT, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NoError(t TestingT, err error, msgAndArgs ...interface{}) {
	panic("stub")
}
func NoErrorf(t TestingT, err error, msg string, args ...interface{}) {
	panic("stub")
}
func NotContains(t TestingT, s interface{}, contains interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotContainsf(t TestingT, s interface{}, contains interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotEmpty(t TestingT, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotEmptyf(t TestingT, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotEqual(t TestingT, expected interface{}, actual interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotEqualf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotNil(t TestingT, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotNilf(t TestingT, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotPanics(t TestingT, f assert.PanicTestFunc, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotPanicsf(t TestingT, f assert.PanicTestFunc, msg string, args ...interface{}) {
	panic("stub")
}
func NotRegexp(t TestingT, rx interface{}, str interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotRegexpf(t TestingT, rx interface{}, str interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotSubset(t TestingT, list interface{}, subset interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotSubsetf(t TestingT, list interface{}, subset interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotZero(t TestingT, i interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotZerof(t TestingT, i interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Panics(t TestingT, f assert.PanicTestFunc, msgAndArgs ...interface{}) {
	panic("stub")
}
func PanicsWithValue(t TestingT, expected interface{}, f assert.PanicTestFunc, msgAndArgs ...interface{}) {
	panic("stub")
}
func PanicsWithValuef(t TestingT, expected interface{}, f assert.PanicTestFunc, msg string, args ...interface{}) {
	panic("stub")
}
func Panicsf(t TestingT, f assert.PanicTestFunc, msg string, args ...interface{}) {
	panic("stub")
}
func Regexp(t TestingT, rx interface{}, str interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Regexpf(t TestingT, rx interface{}, str interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Same(t TestingT, expected interface{}, actual interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Samef(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Subset(t TestingT, list interface{}, subset interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Subsetf(t TestingT, list interface{}, subset interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func True(t TestingT, value bool, msgAndArgs ...interface{}) {
	panic("stub")
}
func Truef(t TestingT, value bool, msg string, args ...interface{}) {
	panic("stub")
}
func WithinDuration(t TestingT, expected time.Time, actual time.Time, delta time.Duration, msgAndArgs ...interface{}) {
	panic("stub")
}
func WithinDurationf(t TestingT, expected time.Time, actual time.Time, delta time.Duration, msg string, args ...interface{}) {
	panic("stub")
}
func Zero(t TestingT, i interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Zerof(t TestingT, i interface{}, msg string, args ...interface{}) {
	panic("stub")
}
