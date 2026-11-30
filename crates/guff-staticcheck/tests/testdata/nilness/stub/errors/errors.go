// Stub of the standard library's errors package. The nilness fact of
// errors.New comes from guff's std table, not from this body.
package errors

type errorString struct{ s string }

func (e *errorString) Error() string { return e.s }

func New(text string) error { panic("stub") }
