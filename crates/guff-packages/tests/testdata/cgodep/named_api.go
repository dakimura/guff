package named

// Raw names what cgo generates, which a file without an import "C" can.
type Raw struct{ N _Ctype_int }

// Get makes a Raw.
func Get() (*Raw, error) { return &Raw{}, nil }
