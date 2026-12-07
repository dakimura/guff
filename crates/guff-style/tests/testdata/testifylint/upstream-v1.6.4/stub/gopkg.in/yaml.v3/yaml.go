package yaml

import (
	"io"
	"reflect"
	"sync"
)

type Unmarshaler interface{ UnmarshalYAML(value *Node) error }
type obsoleteUnmarshaler interface {
	UnmarshalYAML(unmarshal func(interface{}) error) error
}
type Marshaler interface{ MarshalYAML() (interface{}, error) }

func Unmarshal(in []byte, out interface{}) (err error) {
	panic("stub")
}

type Decoder struct {
	parser      *parser
	knownFields bool
}

func NewDecoder(r io.Reader) *Decoder {
	panic("stub")
}
func (dec *Decoder) KnownFields(enable bool) {
	panic("stub")
}
func (dec *Decoder) Decode(v interface{}) (err error) {
	panic("stub")
}
func (n *Node) Decode(v interface{}) (err error) {
	panic("stub")
}
func unmarshal(in []byte, out interface{}, strict bool) (err error) {
	panic("stub")
}
func Marshal(in interface{}) (out []byte, err error) {
	panic("stub")
}

type Encoder struct{ encoder *encoder }

func NewEncoder(w io.Writer) *Encoder {
	panic("stub")
}
func (e *Encoder) Encode(v interface{}) (err error) {
	panic("stub")
}
func (n *Node) Encode(v interface{}) (err error) {
	panic("stub")
}
func (e *Encoder) SetIndent(spaces int) {
	panic("stub")
}
func (e *Encoder) Close() (err error) {
	panic("stub")
}
func handleErr(err *error) {
	panic("stub")
}

type yamlError struct{ err error }

func fail(err error) {
	panic("stub")
}
func failf(format string, args ...interface{}) {
	panic("stub")
}

type TypeError struct{ Errors []string }

func (e *TypeError) Error() string {
	panic("stub")
}

type Kind uint32

const (
	DocumentNode Kind = 1 << iota
	SequenceNode
	MappingNode
	ScalarNode
	AliasNode
)

type Style uint32

const (
	TaggedStyle Style = 1 << iota
	DoubleQuotedStyle
	SingleQuotedStyle
	LiteralStyle
	FoldedStyle
	FlowStyle
)

type Node struct {
	Kind        Kind
	Style       Style
	Tag         string
	Value       string
	Anchor      string
	Alias       *Node
	Content     []*Node
	HeadComment string
	LineComment string
	FootComment string
	Line        int
	Column      int
}

func (n *Node) IsZero() bool {
	panic("stub")
}
func (n *Node) LongTag() string {
	panic("stub")
}
func (n *Node) ShortTag() string {
	panic("stub")
}
func (n *Node) indicatedString() bool {
	panic("stub")
}
func (n *Node) SetString(s string) {
	panic("stub")
}

type structInfo struct {
	FieldsMap          map[string]fieldInfo
	FieldsList         []fieldInfo
	InlineMap          int
	InlineUnmarshalers [][]int
}
type fieldInfo struct {
	Key       string
	Num       int
	OmitEmpty bool
	Flow      bool
	Id        int
	Inline    []int
}

var structMap = make(map[reflect.Type]*structInfo)
var fieldMapMutex sync.RWMutex
var unmarshalerType reflect.Type

func init() {
	panic("stub")
}
func getStructInfo(st reflect.Type) (*structInfo, error) {
	panic("stub")
}

type IsZeroer interface{ IsZero() bool }

func isZero(v reflect.Value) bool {
	panic("stub")
}
