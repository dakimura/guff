package confusingfiles

type T struct{}

func (T) Foo() {}

func Bar() {}

func (T) Baz() {}
func (T) baz() {}
