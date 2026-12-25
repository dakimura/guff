package strings

type Builder struct{ buf []byte }

func (b *Builder) Write(p []byte) (int, error)       { return len(p), nil }
func (b *Builder) WriteString(s string) (int, error) { return len(s), nil }

func Index(s, substr string) int            { return -1 }
func IndexRune(s string, r rune) int        { return -1 }
func Replace(s, old, new string, n int) string { return s }
