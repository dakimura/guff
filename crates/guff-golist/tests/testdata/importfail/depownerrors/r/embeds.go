package r

import (
	"fmt"
	"net/http"

	"example.com/dep/a"
)

// A struct that embeds a type of the failed import may have any method: nothing
// is said of an interface it does not seem to implement.

type iface interface{ M() }

type direct struct{ a.T }

type pointer struct{ *a.T }

type indirect struct{ direct }

type viaPointer struct{ *indirect }

type loop struct {
	*loop
	a.T
}

type generic[P any] struct {
	a.T
	p P
}

func (direct) Wrong(int) {}

type wrong interface{ Wrong(string) }

func wants[P iface](P) {}

func wantsBoth[P interface {
	comparable
	M()
}](P) {
}

type holds[P iface] struct{ p P }

var (
	_ iface            = direct{}
	_ iface            = &direct{}
	_ iface            = pointer{}
	_ iface            = (*indirect)(nil)
	_ iface            = viaPointer{}
	_ iface            = loop{}
	_ iface            = generic[int]{}
	_ iface            = &generic[string]{}
	_ iface            = struct{ a.T }{}
	_ wrong            = direct{}
	_                  = iface(direct{})
	_                  = []iface{direct{}, &indirect{}}
	_                  = map[string]iface{"": pointer{}}
	_ holds[direct]
	_ holds[*indirect]
	_ fmt.Stringer     = direct{}
)

func returns() error { return &direct{} }

func uses(i iface, c chan iface, d direct) {
	http.ListenAndServe("", &direct{})
	wants(direct{})
	wants[direct](direct{})
	wants(&indirect{})
	wantsBoth(direct{})
	c <- d
	i = d
	_ = i == d
	_ = i.(direct)
	_ = i.(*indirect)
	switch i.(type) {
	case direct, *pointer:
	}
	defer wants(d)
	panic(d)
}

// An embedded type that is known says what it lacks, and so does a field that is
// not embedded.

type known struct{ S }

type named struct{ t a.T }

type basic interface{ ~int }

func wantsInt[P basic](P) {}

var (
	_ iface = known{}
	_ iface = named{}
	_ iface = &named{}
	_ holds[named]
)

func still(i iface) error {
	wants(known{})
	wantsInt(direct{})
	_ = i.(named)
	_ = complex(1, "s")
	_ = complex(float32(1), float64(2))
	_ = complex("s", "t")
	_ = real("s")
	_ = imag(1 == 2)
	return named{}
}

// The same with a type the package itself lacks.

type lacks struct{ undefinedT }

var _ iface = lacks{}

func init() int { return 1 }

func init(a int) {}

func init[P any]() {}

func init() () {}

func main() int { return 1 }
