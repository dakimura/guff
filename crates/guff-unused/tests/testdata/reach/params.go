package params

type runner interface{ run() }

type impl struct{}

func (impl) run() {}
func (impl) other() {}

func apply[T runner](t T) { t.run() }

func Live() { apply(impl{}) }

type deadRunner interface{ goNow() }

type deadImpl struct{}

func (deadImpl) goNow() {}

func deadApply[T deadRunner](t T) { t.goNow() }

func dead() { deadApply(deadImpl{}) }

// A constraint naming its own pointer type.
type setter[T any] interface {
	*T
	set(string)
}

type conf struct{ s string }

func (c *conf) set(s string) { c.s = s }

func build[T any, P setter[T]]() { var t T; P(&t).set("x") }

func Build() { build[conf]() }
