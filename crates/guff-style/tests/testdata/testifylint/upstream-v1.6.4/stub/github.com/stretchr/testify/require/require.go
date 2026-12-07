package require

import (
	assert "github.com/stretchr/testify/assert"
	http "net/http"
	url "net/url"
	time "time"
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
func EqualExportedValues(t TestingT, expected interface{}, actual interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func EqualExportedValuesf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) {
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
func ErrorAs(t TestingT, err error, target interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func ErrorAsf(t TestingT, err error, target interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func ErrorContains(t TestingT, theError error, contains string, msgAndArgs ...interface{}) {
	panic("stub")
}
func ErrorContainsf(t TestingT, theError error, contains string, msg string, args ...interface{}) {
	panic("stub")
}
func ErrorIs(t TestingT, err error, target error, msgAndArgs ...interface{}) {
	panic("stub")
}
func ErrorIsf(t TestingT, err error, target error, msg string, args ...interface{}) {
	panic("stub")
}
func Errorf(t TestingT, err error, msg string, args ...interface{}) {
	panic("stub")
}
func Eventually(t TestingT, condition func() bool, waitFor time.Duration, tick time.Duration, msgAndArgs ...interface{}) {
	panic("stub")
}
func EventuallyWithT(t TestingT, condition func(collect *assert.CollectT), waitFor time.Duration, tick time.Duration, msgAndArgs ...interface{}) {
	panic("stub")
}
func EventuallyWithTf(t TestingT, condition func(collect *assert.CollectT), waitFor time.Duration, tick time.Duration, msg string, args ...interface{}) {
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
func HTTPStatusCode(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, statuscode int, msgAndArgs ...interface{}) {
	panic("stub")
}
func HTTPStatusCodef(t TestingT, handler http.HandlerFunc, method string, url string, values url.Values, statuscode int, msg string, args ...interface{}) {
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
func IsDecreasing(t TestingT, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func IsDecreasingf(t TestingT, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func IsIncreasing(t TestingT, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func IsIncreasingf(t TestingT, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func IsNonDecreasing(t TestingT, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func IsNonDecreasingf(t TestingT, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func IsNonIncreasing(t TestingT, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func IsNonIncreasingf(t TestingT, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func IsNotType(t TestingT, theType interface{}, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func IsNotTypef(t TestingT, theType interface{}, object interface{}, msg string, args ...interface{}) {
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
func Negative(t TestingT, e interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Negativef(t TestingT, e interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func Never(t TestingT, condition func() bool, waitFor time.Duration, tick time.Duration, msgAndArgs ...interface{}) {
	panic("stub")
}
func Neverf(t TestingT, condition func() bool, waitFor time.Duration, tick time.Duration, msg string, args ...interface{}) {
	panic("stub")
}
func Nil(t TestingT, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Nilf(t TestingT, object interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NoDirExists(t TestingT, path string, msgAndArgs ...interface{}) {
	panic("stub")
}
func NoDirExistsf(t TestingT, path string, msg string, args ...interface{}) {
	panic("stub")
}
func NoError(t TestingT, err error, msgAndArgs ...interface{}) {
	panic("stub")
}
func NoErrorf(t TestingT, err error, msg string, args ...interface{}) {
	panic("stub")
}
func NoFileExists(t TestingT, path string, msgAndArgs ...interface{}) {
	panic("stub")
}
func NoFileExistsf(t TestingT, path string, msg string, args ...interface{}) {
	panic("stub")
}
func NotContains(t TestingT, s interface{}, contains interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotContainsf(t TestingT, s interface{}, contains interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotElementsMatch(t TestingT, listA interface{}, listB interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotElementsMatchf(t TestingT, listA interface{}, listB interface{}, msg string, args ...interface{}) {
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
func NotEqualValues(t TestingT, expected interface{}, actual interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotEqualValuesf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotEqualf(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotErrorAs(t TestingT, err error, target interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotErrorAsf(t TestingT, err error, target interface{}, msg string, args ...interface{}) {
	panic("stub")
}
func NotErrorIs(t TestingT, err error, target error, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotErrorIsf(t TestingT, err error, target error, msg string, args ...interface{}) {
	panic("stub")
}
func NotImplements(t TestingT, interfaceObject interface{}, object interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotImplementsf(t TestingT, interfaceObject interface{}, object interface{}, msg string, args ...interface{}) {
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
func NotSame(t TestingT, expected interface{}, actual interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func NotSamef(t TestingT, expected interface{}, actual interface{}, msg string, args ...interface{}) {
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
func PanicsWithError(t TestingT, errString string, f assert.PanicTestFunc, msgAndArgs ...interface{}) {
	panic("stub")
}
func PanicsWithErrorf(t TestingT, errString string, f assert.PanicTestFunc, msg string, args ...interface{}) {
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
func Positive(t TestingT, e interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Positivef(t TestingT, e interface{}, msg string, args ...interface{}) {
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
func WithinRange(t TestingT, actual time.Time, start time.Time, end time.Time, msgAndArgs ...interface{}) {
	panic("stub")
}
func WithinRangef(t TestingT, actual time.Time, start time.Time, end time.Time, msg string, args ...interface{}) {
	panic("stub")
}
func YAMLEq(t TestingT, expected string, actual string, msgAndArgs ...interface{}) {
	panic("stub")
}
func YAMLEqf(t TestingT, expected string, actual string, msg string, args ...interface{}) {
	panic("stub")
}
func Zero(t TestingT, i interface{}, msgAndArgs ...interface{}) {
	panic("stub")
}
func Zerof(t TestingT, i interface{}, msg string, args ...interface{}) {
	panic("stub")
}
