//go:build ignore

package twins

func twin(a, b int) int { return b + 1 }

func (Foo) m(a, b int) int { return b + 1 }

func (*Foo) n(a, b int) int { return b + 1 }

func (g Gen[T]) k(a, b int) int { return b + 1 }
