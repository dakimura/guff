package yaml

import (
	"io"
	"reflect"
	"time"
)

type parser struct {
	parser   yaml_parser_t
	event    yaml_event_t
	doc      *Node
	anchors  map[string]*Node
	doneInit bool
	textless bool
}

func newParser(b []byte) *parser {
	panic("stub")
}
func newParserFromReader(r io.Reader) *parser {
	panic("stub")
}
func (p *parser) init() {
	panic("stub")
}
func (p *parser) destroy() {
	panic("stub")
}
func (p *parser) expect(e yaml_event_type_t) {
	panic("stub")
}
func (p *parser) peek() yaml_event_type_t {
	panic("stub")
}
func (p *parser) fail() {
	panic("stub")
}
func (p *parser) anchor(n *Node, anchor []byte) {
	panic("stub")
}
func (p *parser) parse() *Node {
	panic("stub")
}
func (p *parser) node(kind Kind, defaultTag, tag, value string) *Node {
	panic("stub")
}
func (p *parser) parseChild(parent *Node) *Node {
	panic("stub")
}
func (p *parser) document() *Node {
	panic("stub")
}
func (p *parser) alias() *Node {
	panic("stub")
}
func (p *parser) scalar() *Node {
	panic("stub")
}
func (p *parser) sequence() *Node {
	panic("stub")
}
func (p *parser) mapping() *Node {
	panic("stub")
}

type decoder struct {
	doc            *Node
	aliases        map[*Node]bool
	terrors        []string
	stringMapType  reflect.Type
	generalMapType reflect.Type
	knownFields    bool
	uniqueKeys     bool
	decodeCount    int
	aliasCount     int
	aliasDepth     int
	mergedFields   map[interface{}]bool
}

var (
	nodeType       = reflect.TypeOf(Node{})
	durationType   = reflect.TypeOf(time.Duration(0))
	stringMapType  = reflect.TypeOf(map[string]interface{}{})
	generalMapType = reflect.TypeOf(map[interface{}]interface{}{})
	ifaceType      = generalMapType.Elem()
	timeType       = reflect.TypeOf(time.Time{})
	ptrTimeType    = reflect.TypeOf(&time.Time{})
)

func newDecoder() *decoder {
	panic("stub")
}
func (d *decoder) terror(n *Node, tag string, out reflect.Value) {
	panic("stub")
}
func (d *decoder) callUnmarshaler(n *Node, u Unmarshaler) (good bool) {
	panic("stub")
}
func (d *decoder) callObsoleteUnmarshaler(n *Node, u obsoleteUnmarshaler) (good bool) {
	panic("stub")
}
func (d *decoder) prepare(n *Node, out reflect.Value) (newout reflect.Value, unmarshaled, good bool) {
	panic("stub")
}
func (d *decoder) fieldByIndex(n *Node, v reflect.Value, index []int) (field reflect.Value) {
	panic("stub")
}

const (
	alias_ratio_range_low  = 400000
	alias_ratio_range_high = 4000000
	alias_ratio_range      = float64(alias_ratio_range_high - alias_ratio_range_low)
)

func allowedAliasRatio(decodeCount int) float64 {
	panic("stub")
}
func (d *decoder) unmarshal(n *Node, out reflect.Value) (good bool) {
	panic("stub")
}
func (d *decoder) document(n *Node, out reflect.Value) (good bool) {
	panic("stub")
}
func (d *decoder) alias(n *Node, out reflect.Value) (good bool) {
	panic("stub")
}

var zeroValue reflect.Value

func resetMap(out reflect.Value) {
	panic("stub")
}
func (d *decoder) null(out reflect.Value) bool {
	panic("stub")
}
func (d *decoder) scalar(n *Node, out reflect.Value) bool {
	panic("stub")
}
func settableValueOf(i interface{}) reflect.Value {
	panic("stub")
}
func (d *decoder) sequence(n *Node, out reflect.Value) (good bool) {
	panic("stub")
}
func (d *decoder) mapping(n *Node, out reflect.Value) (good bool) {
	panic("stub")
}
func isStringMap(n *Node) bool {
	panic("stub")
}
func (d *decoder) mappingStruct(n *Node, out reflect.Value) (good bool) {
	panic("stub")
}
func failWantMap() {
	panic("stub")
}
func (d *decoder) merge(parent *Node, merge *Node, out reflect.Value) {
	panic("stub")
}
func isMerge(n *Node) bool {
	panic("stub")
}
