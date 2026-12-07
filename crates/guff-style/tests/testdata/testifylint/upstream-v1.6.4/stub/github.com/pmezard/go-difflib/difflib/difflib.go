package difflib

import (
	"io"
)

func min(a, b int) int {
	panic("stub")
}
func max(a, b int) int {
	panic("stub")
}
func calculateRatio(matches, length int) float64 {
	panic("stub")
}

type Match struct {
	A    int
	B    int
	Size int
}
type OpCode struct {
	Tag byte
	I1  int
	I2  int
	J1  int
	J2  int
}
type SequenceMatcher struct {
	a              []string
	b              []string
	b2j            map[string][]int
	IsJunk         func(string) bool
	autoJunk       bool
	bJunk          map[string]struct{}
	matchingBlocks []Match
	fullBCount     map[string]int
	bPopular       map[string]struct{}
	opCodes        []OpCode
}

func NewMatcher(a, b []string) *SequenceMatcher {
	panic("stub")
}
func NewMatcherWithJunk(a, b []string, autoJunk bool, isJunk func(string) bool) *SequenceMatcher {
	panic("stub")
}
func (m *SequenceMatcher) SetSeqs(a, b []string) {
	panic("stub")
}
func (m *SequenceMatcher) SetSeq1(a []string) {
	panic("stub")
}
func (m *SequenceMatcher) SetSeq2(b []string) {
	panic("stub")
}
func (m *SequenceMatcher) chainB() {
	panic("stub")
}
func (m *SequenceMatcher) isBJunk(s string) bool {
	panic("stub")
}
func (m *SequenceMatcher) findLongestMatch(alo, ahi, blo, bhi int) Match {
	panic("stub")
}
func (m *SequenceMatcher) GetMatchingBlocks() []Match {
	panic("stub")
}
func (m *SequenceMatcher) GetOpCodes() []OpCode {
	panic("stub")
}
func (m *SequenceMatcher) GetGroupedOpCodes(n int) [][]OpCode {
	panic("stub")
}
func (m *SequenceMatcher) Ratio() float64 {
	panic("stub")
}
func (m *SequenceMatcher) QuickRatio() float64 {
	panic("stub")
}
func (m *SequenceMatcher) RealQuickRatio() float64 {
	panic("stub")
}
func formatRangeUnified(start, stop int) string {
	panic("stub")
}

type UnifiedDiff struct {
	A        []string
	FromFile string
	FromDate string
	B        []string
	ToFile   string
	ToDate   string
	Eol      string
	Context  int
}

func WriteUnifiedDiff(writer io.Writer, diff UnifiedDiff) error {
	panic("stub")
}
func GetUnifiedDiffString(diff UnifiedDiff) (string, error) {
	panic("stub")
}
func formatRangeContext(start, stop int) string {
	panic("stub")
}

type ContextDiff UnifiedDiff

func WriteContextDiff(writer io.Writer, diff ContextDiff) error {
	panic("stub")
}
func GetContextDiffString(diff ContextDiff) (string, error) {
	panic("stub")
}
func SplitLines(s string) []string {
	panic("stub")
}
