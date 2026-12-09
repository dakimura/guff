// Package rowsif declares a Rows interface, as pgx does.
package rowsif

type Rows interface {
	Next() bool
	Err() error
	Close()
}

type impl struct{}

func (impl) Next() bool { return false }
func (impl) Err() error { return nil }
func (impl) Close()     {}

type Conn struct{}

func (Conn) Query(string) (Rows, error) { return impl{}, nil }

func (Conn) QueryImpl(string) (*impl2, error) { return nil, nil }

type impl2 struct{ impl }
