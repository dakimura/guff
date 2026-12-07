package mock

import (
	"reflect"
	"regexp"
	"runtime"
	"sync"
	"time"
	"github.com/davecgh/go-spew/spew"
	"github.com/stretchr/objx"
)

var gccgoRE = regexp.MustCompile(`\.pN\d+_`)

type TestingT interface {
	Logf(format string, args ...interface{})
	Errorf(format string, args ...interface{})
	FailNow()
}
type Call struct {
	Parent          *Mock
	Method          string
	Arguments       Arguments
	ReturnArguments Arguments
	callerInfo      []string
	Repeatability   int
	totalCalls      int
	optional        bool
	WaitFor         <-chan time.Time
	waitTime        time.Duration
	RunFn           func(Arguments)
	PanicMsg        *string
	requires        []*Call
}

func newCall(parent *Mock, methodName string, callerInfo []string, methodArguments Arguments, returnArguments Arguments) *Call {
	panic("stub")
}
func (c *Call) lock() {
	panic("stub")
}
func (c *Call) unlock() {
	panic("stub")
}
func (c *Call) Return(returnArguments ...interface{}) *Call {
	panic("stub")
}
func (c *Call) Panic(msg string) *Call {
	panic("stub")
}
func (c *Call) Once() *Call {
	panic("stub")
}
func (c *Call) Twice() *Call {
	panic("stub")
}
func (c *Call) Times(i int) *Call {
	panic("stub")
}
func (c *Call) WaitUntil(w <-chan time.Time) *Call {
	panic("stub")
}
func (c *Call) After(d time.Duration) *Call {
	panic("stub")
}
func (c *Call) Run(fn func(args Arguments)) *Call {
	panic("stub")
}
func (c *Call) Maybe() *Call {
	panic("stub")
}
func (c *Call) On(methodName string, arguments ...interface{}) *Call {
	panic("stub")
}
func (c *Call) Unset() *Call {
	panic("stub")
}
func (c *Call) NotBefore(calls ...*Call) *Call {
	panic("stub")
}
func InOrder(calls ...*Call) {
	panic("stub")
}

type Mock struct {
	ExpectedCalls []*Call
	Calls         []Call
	test          TestingT
	testData      objx.Map
	mutex         sync.Mutex
}

func (m *Mock) String() string {
	panic("stub")
}
func (m *Mock) TestData() objx.Map {
	panic("stub")
}
func (m *Mock) Test(t TestingT) {
	panic("stub")
}
func (m *Mock) fail(format string, args ...interface{}) {
	panic("stub")
}
func (m *Mock) On(methodName string, arguments ...interface{}) *Call {
	panic("stub")
}
func (m *Mock) findExpectedCall(method string, arguments ...interface{}) (int, *Call) {
	panic("stub")
}

type matchCandidate struct {
	call      *Call
	mismatch  string
	diffCount int
}

func (c matchCandidate) isBetterMatchThan(other matchCandidate) bool {
	panic("stub")
}
func (m *Mock) findClosestCall(method string, arguments ...interface{}) (*Call, string) {
	panic("stub")
}
func callString(method string, arguments Arguments, includeArgumentValues bool) string {
	panic("stub")
}
func (m *Mock) Called(arguments ...interface{}) Arguments {
	panic("stub")
}
func (m *Mock) MethodCalled(methodName string, arguments ...interface{}) Arguments {
	panic("stub")
}

type assertExpectationiser interface{ AssertExpectations(TestingT) bool }

func AssertExpectationsForObjects(t TestingT, testObjects ...interface{}) bool {
	panic("stub")
}
func (m *Mock) AssertExpectations(t TestingT) bool {
	panic("stub")
}
func (m *Mock) checkExpectation(call *Call) (bool, string) {
	panic("stub")
}
func (m *Mock) AssertNumberOfCalls(t TestingT, methodName string, expectedCalls int) bool {
	panic("stub")
}
func (m *Mock) AssertCalled(t TestingT, methodName string, arguments ...interface{}) bool {
	panic("stub")
}
func (m *Mock) AssertNotCalled(t TestingT, methodName string, arguments ...interface{}) bool {
	panic("stub")
}
func (m *Mock) IsMethodCallable(t TestingT, methodName string, arguments ...interface{}) bool {
	panic("stub")
}
func isArgsEqual(expected Arguments, args []interface{}) bool {
	panic("stub")
}
func (m *Mock) methodWasCalled(methodName string, expected []interface{}) bool {
	panic("stub")
}
func (m *Mock) expectedCalls() []*Call {
	panic("stub")
}
func (m *Mock) calls() []Call {
	panic("stub")
}

type Arguments []interface{}

const (
	Anything = "mock.Anything"
)

type AnythingOfTypeArgument = anythingOfTypeArgument
type anythingOfTypeArgument string

func AnythingOfType(t string) AnythingOfTypeArgument {
	panic("stub")
}

type IsTypeArgument struct{ t reflect.Type }

func IsType(t interface{}) *IsTypeArgument {
	panic("stub")
}

type FunctionalOptionsArgument struct{ values []interface{} }

func (f *FunctionalOptionsArgument) String() string {
	panic("stub")
}
func FunctionalOptions(values ...interface{}) *FunctionalOptionsArgument {
	panic("stub")
}

type argumentMatcher struct{ fn reflect.Value }

func (f argumentMatcher) Matches(argument interface{}) bool {
	panic("stub")
}
func (f argumentMatcher) String() string {
	panic("stub")
}
func MatchedBy(fn interface{}) argumentMatcher {
	panic("stub")
}
func (args Arguments) Get(index int) interface{} {
	panic("stub")
}
func (args Arguments) Is(objects ...interface{}) bool {
	panic("stub")
}
func (args Arguments) Diff(objects []interface{}) (string, int) {
	panic("stub")
}
func (args Arguments) Assert(t TestingT, objects ...interface{}) bool {
	panic("stub")
}
func (args Arguments) String(indexOrNil ...int) string {
	panic("stub")
}
func (args Arguments) Int(index int) int {
	panic("stub")
}
func (args Arguments) Error(index int) error {
	panic("stub")
}
func (args Arguments) Bool(index int) bool {
	panic("stub")
}
func typeAndKind(v interface{}) (reflect.Type, reflect.Kind) {
	panic("stub")
}
func diffArguments(expected Arguments, actual Arguments) string {
	panic("stub")
}
func diff(expected interface{}, actual interface{}) string {
	panic("stub")
}

var spewConfig = spew.ConfigState{Indent: " ", DisablePointerAddresses: true, DisableCapacities: true, SortKeys: true}

type tHelper interface{ Helper() }

func assertOpts(expected, actual interface{}) (expectedFmt, actualFmt string) {
	panic("stub")
}
func runtimeFunc(opt interface{}) *runtime.Func {
	panic("stub")
}
func funcName(f *runtime.Func) string {
	panic("stub")
}
func isFuncSame(f1, f2 *runtime.Func) bool {
	panic("stub")
}
