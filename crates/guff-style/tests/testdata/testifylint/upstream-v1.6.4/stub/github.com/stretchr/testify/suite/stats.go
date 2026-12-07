package suite

import (
	"time"
)

type SuiteInformation struct {
	Start, End time.Time
	TestStats  map[string]*TestInformation
}
type TestInformation struct {
	TestName   string
	Start, End time.Time
	Passed     bool
}

func newSuiteInformation() *SuiteInformation {
	panic("stub")
}
func (s *SuiteInformation) start(testName string) {
	panic("stub")
}
func (s *SuiteInformation) end(testName string, passed bool) {
	panic("stub")
}
func (s *SuiteInformation) Passed() bool {
	panic("stub")
}
