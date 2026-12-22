package names

// A local variable with a dead type's name does not keep its methods.
type cluster struct{}

func (c *cluster) Start() {}
func (c *cluster) stop()  {}

type gcluster[T any] struct{}

func (c *gcluster[T]) Start() {}
func (c *gcluster[T]) stop()  {}

func Live() int {
	cluster := 1
	gcluster := 2
	return cluster + gcluster
}

// Two types share a method name; only one is called.
type a[T any] struct{ v T }
type b[T any] struct{ v T }

func (x a[T]) get() T { return x.v }
func (x b[T]) get() T { return x.v }

func A() { a[int]{}.get(); _ = b[int]{} }

// A dead type named like a used function.
type S struct{ stop2 int }

type stopper interface{ halt() }

type shadow struct{}

func (shadow) halt() {}

func UseShadow(shadow stopper) { shadow.halt() }

func Field() int { return S{}.stop2 }
type stop2 struct{}
func (stop2) Exported() {}
