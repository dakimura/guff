package bytes

func Replace(s, old, new []byte, n int) []byte { return s }
func SplitN(s, sep []byte, n int) [][]byte     { return nil }
func Contains(b, subslice []byte) bool         { return false }
func Compare(a, b []byte) int                  { return 0 }
func Equal(a, b []byte) bool                   { return false }
func EqualFold(s, t []byte) bool               { return false }
func ToLower(s []byte) []byte                  { return s }
func ToUpper(s []byte) []byte                  { return s }
func HasPrefix(s, prefix []byte) bool          { return false }
func HasSuffix(s, suffix []byte) bool          { return false }
func Index(s, sep []byte) int                  { return -1 }
func Repeat(b []byte, count int) []byte        { return nil }

// dupArg patterns guff did not know.
func LastIndex(s, sep []byte) int               { return -1 }
func Split(s, sep []byte) [][]byte              { return nil }
func SplitAfter(s, sep []byte) [][]byte         { return nil }
func SplitAfterN(s, sep []byte, n int) [][]byte { return nil }
func ReplaceAll(s, old, new []byte) []byte      { return s }

// wrapperFunc's comparison, Map and Truncate rules.
func IndexAny(s []byte, chars string) int          { return -1 }
func IndexRune(s []byte, r rune) int               { return -1 }
func Map(mapping func(rune) rune, s []byte) []byte { return s }

type Buffer struct{}

func (b *Buffer) Truncate(n int)                   {}
func (b *Buffer) Write(p []byte) (int, error)       { return 0, nil }
func (b *Buffer) WriteString(s string) (int, error) { return 0, nil }

// preferWriteByte's `$w.WriteRune($c)`.
func (b *Buffer) WriteRune(r rune) (int, error) { return 0, nil }
func (b *Buffer) WriteByte(c byte) error        { return nil }
