package assert

import (
	"reflect"
	"time"
	"github.com/davecgh/go-spew/spew"
)

type TestingT interface {
	Errorf(format string, args ...interface{})
}
type ComparisonAssertionFunc func(TestingT, interface{}, interface{}, ...interface{}) bool
type ValueAssertionFunc func(TestingT, interface{}, ...interface{}) bool
type BoolAssertionFunc func(TestingT, bool, ...interface{}) bool
type ErrorAssertionFunc func(TestingT, error, ...interface{}) bool
type PanicAssertionFunc = func(t TestingT, f PanicTestFunc, msgAndArgs ...interface{}) bool
type Comparison func() (success bool)

func ObjectsAreEqual(expected, actual interface{}) bool {
	panic("stub")
}
func copyExportedFields(expected interface{}) interface{} {
	panic("stub")
}
func ObjectsExportedFieldsAreEqual(expected, actual interface{}) bool {
	panic("stub")
}
func ObjectsAreEqualValues(expected, actual interface{}) bool {
	panic("stub")
}
func isNumericType(t reflect.Type) bool {
	panic("stub")
}
func CallerInfo() []string {
	panic("stub")
}
func isTest(name, prefix string) bool {
	panic("stub")
}
func messageFromMsgAndArgs(msgAndArgs ...interface{}) string {
	panic("stub")
}
func indentMessageLines(message string, longestLabelLen int) string {
	panic("stub")
}

type failNower interface{ FailNow() }

func FailNow(t TestingT, failureMessage string, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func Fail(t TestingT, failureMessage string, msgAndArgs ...interface{}) bool {
	panic("stub")
}

type labeledContent struct {
	label   string
	content string
}

func labeledOutput(content ...labeledContent) string {
	panic("stub")
}
func Implements(t TestingT, interfaceObject interface{}, object interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotImplements(t TestingT, interfaceObject interface{}, object interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func isType(expectedType, object interface{}) bool {
	panic("stub")
}
func IsType(t TestingT, expectedType, object interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func IsNotType(t TestingT, theType, object interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func Equal(t TestingT, expected, actual interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func validateEqualArgs(expected, actual interface{}) error {
	panic("stub")
}
func Same(t TestingT, expected, actual interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotSame(t TestingT, expected, actual interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func samePointers(first, second interface{}) (same bool, ok bool) {
	panic("stub")
}
func formatUnequalValues(expected, actual interface{}) (e string, a string) {
	panic("stub")
}
func truncatingFormat(data interface{}) string {
	panic("stub")
}
func EqualValues(t TestingT, expected, actual interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func EqualExportedValues(t TestingT, expected, actual interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func Exactly(t TestingT, expected, actual interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotNil(t TestingT, object interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func isNil(object interface{}) bool {
	panic("stub")
}
func Nil(t TestingT, object interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func isEmpty(object interface{}) bool {
	panic("stub")
}
func isEmptyValue(objValue reflect.Value) bool {
	panic("stub")
}
func Empty(t TestingT, object interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotEmpty(t TestingT, object interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func getLen(x interface{}) (length int, ok bool) {
	panic("stub")
}
func Len(t TestingT, object interface{}, length int, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func True(t TestingT, value bool, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func False(t TestingT, value bool, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotEqual(t TestingT, expected, actual interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotEqualValues(t TestingT, expected, actual interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func containsElement(list interface{}, element interface{}) (ok, found bool) {
	panic("stub")
}
func Contains(t TestingT, s, contains interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotContains(t TestingT, s, contains interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func Subset(t TestingT, list, subset interface{}, msgAndArgs ...interface{}) (ok bool) {
	panic("stub")
}
func NotSubset(t TestingT, list, subset interface{}, msgAndArgs ...interface{}) (ok bool) {
	panic("stub")
}
func ElementsMatch(t TestingT, listA, listB interface{}, msgAndArgs ...interface{}) (ok bool) {
	panic("stub")
}
func isList(t TestingT, list interface{}, msgAndArgs ...interface{}) (ok bool) {
	panic("stub")
}
func diffLists(listA, listB interface{}) (extraA, extraB []interface{}) {
	panic("stub")
}
func formatListDiff(listA, listB interface{}, extraA, extraB []interface{}) string {
	panic("stub")
}
func NotElementsMatch(t TestingT, listA, listB interface{}, msgAndArgs ...interface{}) (ok bool) {
	panic("stub")
}
func Condition(t TestingT, comp Comparison, msgAndArgs ...interface{}) bool {
	panic("stub")
}

type PanicTestFunc func()

func didPanic(f PanicTestFunc) (didPanic bool, message interface{}, stack string) {
	panic("stub")
}
func Panics(t TestingT, f PanicTestFunc, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func PanicsWithValue(t TestingT, expected interface{}, f PanicTestFunc, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func PanicsWithError(t TestingT, errString string, f PanicTestFunc, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotPanics(t TestingT, f PanicTestFunc, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func WithinDuration(t TestingT, expected, actual time.Time, delta time.Duration, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func WithinRange(t TestingT, actual, start, end time.Time, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func toFloat(x interface{}) (float64, bool) {
	panic("stub")
}
func InDelta(t TestingT, expected, actual interface{}, delta float64, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func InDeltaSlice(t TestingT, expected, actual interface{}, delta float64, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func InDeltaMapValues(t TestingT, expected, actual interface{}, delta float64, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func calcRelativeError(expected, actual interface{}) (float64, error) {
	panic("stub")
}
func InEpsilon(t TestingT, expected, actual interface{}, epsilon float64, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func InEpsilonSlice(t TestingT, expected, actual interface{}, epsilon float64, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NoError(t TestingT, err error, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func Error(t TestingT, err error, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func EqualError(t TestingT, theError error, errString string, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func ErrorContains(t TestingT, theError error, contains string, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func matchRegexp(rx interface{}, str interface{}) bool {
	panic("stub")
}
func Regexp(t TestingT, rx interface{}, str interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotRegexp(t TestingT, rx interface{}, str interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func Zero(t TestingT, i interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotZero(t TestingT, i interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func FileExists(t TestingT, path string, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NoFileExists(t TestingT, path string, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func DirExists(t TestingT, path string, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NoDirExists(t TestingT, path string, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func JSONEq(t TestingT, expected string, actual string, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func YAMLEq(t TestingT, expected string, actual string, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func typeAndKind(v interface{}) (reflect.Type, reflect.Kind) {
	panic("stub")
}
func diff(expected interface{}, actual interface{}) string {
	panic("stub")
}
func isFunction(arg interface{}) bool {
	panic("stub")
}

var spewConfig = spew.ConfigState{Indent: " ", DisablePointerAddresses: true, DisableCapacities: true, SortKeys: true, DisableMethods: true, MaxDepth: 10}
var spewConfigStringerEnabled = spew.ConfigState{Indent: " ", DisablePointerAddresses: true, DisableCapacities: true, SortKeys: true, MaxDepth: 10}

type tHelper = interface{ Helper() }

func Eventually(t TestingT, condition func() bool, waitFor time.Duration, tick time.Duration, msgAndArgs ...interface{}) bool {
	panic("stub")
}

type CollectT struct{ errors []error }

func (CollectT) Helper() {
	panic("stub")
}
func (c *CollectT) Errorf(format string, args ...interface{}) {
	panic("stub")
}
func (c *CollectT) FailNow() {
	panic("stub")
}
func (*CollectT) Reset() {
	panic("stub")
}
func (*CollectT) Copy(TestingT) {
	panic("stub")
}
func (c *CollectT) fail() {
	panic("stub")
}
func (c *CollectT) failed() bool {
	panic("stub")
}
func EventuallyWithT(t TestingT, condition func(collect *CollectT), waitFor time.Duration, tick time.Duration, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func Never(t TestingT, condition func() bool, waitFor time.Duration, tick time.Duration, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func ErrorIs(t TestingT, err, target error, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotErrorIs(t TestingT, err, target error, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func ErrorAs(t TestingT, err error, target interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func NotErrorAs(t TestingT, err error, target interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func unwrapAll(err error) (errs []error) {
	panic("stub")
}
func buildErrorChainString(err error, withType bool) string {
	panic("stub")
}
