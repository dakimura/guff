package assert

import (
	http "net/http"
	url "net/url"
	time "time"
)

func Conditionf(t TestingT, comp Comparison, msg string, args ...interface{}) bool {
	panic("stub")
}
func Containsf(t TestingT, s interface{}, contains interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func DirExistsf(t TestingT, path string, msg string, args ...interface{}) bool {
	panic("stub")
}
func ElementsMatchf(t TestingT, listA interface{}, listB interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Emptyf(t TestingT, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Equalf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func EqualErrorf(t TestingT, theError error, errString string, msg string, args ...interface{}) bool {
	panic("stub")
}
func EqualExportedValuesf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func EqualValuesf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Errorf(t TestingT, err error, msg string, args ...interface{}) bool {
	panic("stub")
}
func ErrorAsf(t TestingT, err error, target interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func ErrorContainsf(t TestingT, theError error, contains string, msg string, args ...interface{}) bool {
	panic("stub")
}
func ErrorIsf(t TestingT, err error, target error, msg string, args ...interface{}) bool {
	panic("stub")
}
func Eventuallyf(t TestingT, condition func() bool, waitFor time.Duration, tick time.Duration, msg string, args ...interface{}) bool {
	panic("stub")
}
func EventuallyWithTf(t TestingT, condition func(collect *CollectT), waitFor time.Duration, tick time.Duration, msg string, args ...interface{}) bool {
	panic("stub")
}
func Exactlyf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Failf(t TestingT, failureMessage string, msg string, args ...interface{}) bool {
	panic("stub")
}
func FailNowf(t TestingT, failureMessage string, msg string, args ...interface{}) bool {
	panic("stub")
}
func Falsef(t TestingT, value bool, msg string, args ...interface{}) bool {
	panic("stub")
}
func FileExistsf(t TestingT, path string, msg string, args ...interface{}) bool {
	panic("stub")
}
func Greaterf(t TestingT, e1 interface{}, e2 interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func GreaterOrEqualf(t TestingT, e1 interface{}, e2 interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func HTTPBodyContainsf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, str interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func HTTPBodyNotContainsf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, str interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func HTTPErrorf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, msg string, args ...interface{}) bool {
	panic("stub")
}
func HTTPRedirectf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, msg string, args ...interface{}) bool {
	panic("stub")
}
func HTTPStatusCodef(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, statuscode int, msg string, args ...interface{}) bool {
	panic("stub")
}
func HTTPSuccessf(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, msg string, args ...interface{}) bool {
	panic("stub")
}
func Implementsf(t TestingT, interfaceObject interface{}, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func InDeltaf(t TestingT, expected interface{}, actual interface{}, delta float64, msg string, args ...interface{}) bool {
	panic("stub")
}
func InDeltaMapValuesf(t TestingT, expected interface{}, actual interface{}, delta float64, msg string, args ...interface{}) bool {
	panic("stub")
}
func InDeltaSlicef(t TestingT, expected interface{}, actual interface{}, delta float64, msg string, args ...interface{}) bool {
	panic("stub")
}
func InEpsilonf(t TestingT, expected interface{}, actual interface{}, epsilon float64, msg string, args ...interface{}) bool {
	panic("stub")
}
func InEpsilonSlicef(t TestingT, expected interface{}, actual interface{}, epsilon float64, msg string, args ...interface{}) bool {
	panic("stub")
}
func IsDecreasingf(t TestingT, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func IsIncreasingf(t TestingT, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func IsNonDecreasingf(t TestingT, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func IsNonIncreasingf(t TestingT, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func IsNotTypef(t TestingT, theType interface{}, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func IsTypef(t TestingT, expectedType interface{}, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func JSONEqf(t TestingT, expected string, actual string, msg string, args ...interface{}) bool {
	panic("stub")
}
func Lenf(t TestingT, object interface{}, length int, msg string, args ...interface{}) bool {
	panic("stub")
}
func Lessf(t TestingT, e1 interface{}, e2 interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func LessOrEqualf(t TestingT, e1 interface{}, e2 interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Negativef(t TestingT, e interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Neverf(t TestingT, condition func() bool, waitFor time.Duration, tick time.Duration, msg string, args ...interface{}) bool {
	panic("stub")
}
func Nilf(t TestingT, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NoDirExistsf(t TestingT, path string, msg string, args ...interface{}) bool {
	panic("stub")
}
func NoErrorf(t TestingT, err error, msg string, args ...interface{}) bool {
	panic("stub")
}
func NoFileExistsf(t TestingT, path string, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotContainsf(t TestingT, s interface{}, contains interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotElementsMatchf(t TestingT, listA interface{}, listB interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotEmptyf(t TestingT, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotEqualf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotEqualValuesf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotErrorAsf(t TestingT, err error, target interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotErrorIsf(t TestingT, err error, target error, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotImplementsf(t TestingT, interfaceObject interface{}, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotNilf(t TestingT, object interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotPanicsf(t TestingT, f PanicTestFunc, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotRegexpf(t TestingT, rx interface{}, str interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotSamef(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotSubsetf(t TestingT, list interface{}, subset interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func NotZerof(t TestingT, i interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Panicsf(t TestingT, f PanicTestFunc, msg string, args ...interface{}) bool {
	panic("stub")
}
func PanicsWithErrorf(t TestingT, errString string, f PanicTestFunc, msg string, args ...interface{}) bool {
	panic("stub")
}
func PanicsWithValuef(t TestingT, expected interface{}, f PanicTestFunc, msg string, args ...interface{}) bool {
	panic("stub")
}
func Positivef(t TestingT, e interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Regexpf(t TestingT, rx interface{}, str interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Samef(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Subsetf(t TestingT, list interface{}, subset interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
func Truef(t TestingT, value bool, msg string, args ...interface{}) bool {
	panic("stub")
}
func WithinDurationf(t TestingT, expected time.Time, actual time.Time, delta time.Duration, msg string, args ...interface{}) bool {
	panic("stub")
}
func WithinRangef(t TestingT, actual time.Time, start time.Time, end time.Time, msg string, args ...interface{}) bool {
	panic("stub")
}
func YAMLEqf(t TestingT, expected string, actual string, msg string, args ...interface{}) bool {
	panic("stub")
}
func Zerof(t TestingT, i interface{}, msg string, args ...interface{}) bool {
	panic("stub")
}
