package os

const PathSeparator = '/'

func Remove(name string) error { return nil }
func Exit(code int)            {}

// preferFprint's `io.WriteString(os.Stdout, fmt.Sprint(…))`.
type File struct{}

func (f *File) Write(p []byte) (int, error)       { return 0, nil }
func (f *File) WriteString(s string) (int, error) { return 0, nil }

var Stdout *File

var Args []string
