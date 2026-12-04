package p

import "unsafe"

// append(bytes, y...) special case: go/types takes it when the first
// argument is assignable to []byte and every term in y's type set is a
// []byte or a string, with at least one string.

type MyBytes []byte
type MyString string
type MB []byte

const c = "abc"

func plain(b []byte, s string)                { _ = append(b, s...) }
func bytesSpread(b, d []byte)                  { _ = append(b, d...) }
func uint8First(b []uint8, s string)           { _ = append(b, s...) }
func uint8Spread(b []byte, d []uint8)          { _ = append(b, d...) }
func namedBytes(b MyBytes, s string)           { _ = append(b, s...) }
func namedBoth(b MyBytes, s MyString)          { _ = append(b, s...) }
func namedString(b []byte, s MyString)         { _ = append(b, s...) }
func literal(b []byte)                         { _ = append(b, "x"...) }
func constant(b []byte)                        { _ = append(b, c...) }
func tpString[T ~string](b []byte, s T)        { _ = append(b, s...) }
func tpExactString[T string](b []byte, s T)    { _ = append(b, s...) }
func tpBoth[T ~[]byte | ~string](b []byte, s T) { _ = append(b, s...) }
func tpBothExact[T []byte | string](b []byte, s T) { _ = append(b, s...) }
func tpBothUint8[T ~[]uint8 | ~string](b []uint8, s T) { _ = append(b, s...) }
func tpNamedBytes[T MB | string](b []byte, s T) { _ = append(b, s...) }
func tpBytesOnly[T ~[]byte](b []byte, s T)     { _ = append(b, s...) }
func tpFirst[S ~[]byte](b S, s string)         { _ = append(b, s...) }
func tpFirstBoth[S ~[]byte, T ~[]byte | ~string](b S, s T) { _ = append(b, s...) }
func notDots(b []byte, s string)               { _ = append(b, s[0]) }

// Indexing or slicing a string yields go/types' universeByte, spelled byte.
func indexTp[T ~[]byte | ~string](b []byte, s T)  { _ = append(b, s[0]) }
func sliceTp[T ~[]byte | ~string](b []byte, s T)  { _ = append(b, s[1:]...) }
func sliceStr(b []byte, s string)                 { _ = append(b, s[1:]...) }
func stringData(b []byte, s string)               { _ = append(b, *unsafe.StringData(s)) }
func unsafeString(b []byte, p *byte)              { _ = append(b, unsafe.String(p, 1)...) }
