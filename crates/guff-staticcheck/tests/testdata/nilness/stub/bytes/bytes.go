// Stub of the standard library's bytes package (signature only; the nilness
// fact of NewReader comes from guff's std table).
package bytes

type Reader struct{ s []byte }

func (r *Reader) Read(b []byte) (int, error) { panic("stub") }

func NewReader(b []byte) *Reader { panic("stub") }
