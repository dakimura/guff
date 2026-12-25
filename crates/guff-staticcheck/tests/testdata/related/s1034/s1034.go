package s1034

import "fmt"

type T struct{ n int }

type inner interface{ M() }

func several(i any) {
	switch i.(type) {
	case int:
		_ = i.(int)
		fmt.Println(i.(int), i.(int))
	case string:
		if len(i.(string)) > 0 {
			_ = i.(string)
		}
	case T, *T:
		_ = i.(T)
	default:
		_ = i.(bool)
	}
}

// The second clause holds an unrelated assertion: no fix, still reported.
func unrelated(i, j any) {
	switch i.(type) {
	case int:
		_ = i.(int)
	case string:
		_ = i.(string)
		_ = j.(string)
	}
}

func unrelatedFirst(i, j any) {
	switch i.(type) {
	case string:
		_ = j.(string)
		_ = i.(string)
	case int:
		_ = i.(int)
	}
}

func otherType(i any) {
	switch i.(type) {
	case int:
		_ = i.(string)
	case string:
		_ = i.(string)
	}
}

func multiline(i any) {
	switch i.(type) {
	case T:
		_ = i.(
		T).n
		fmt.Println(
			i.(T).n,
			i.(T))
	}
}

func parens(i any) {
	switch (i).(type) {
	case int:
		_ = (i).(int)
	case string:
		_ = i.(string)
	}
}

func nested(i any) {
	switch i.(type) {
	case int:
		func() { _ = i.(int) }()
		switch i.(type) {
		case int:
			_ = i.(int)
		}
	}
}

func nestedAssert(i any) {
	switch i.(type) {
	case T:
		_ = any(i.(T)).(T)
	case int:
		_ = i.(int)
	}
}

func binding(i any) {
	switch x := i.(type) {
	case int:
		_, _ = x, i.(int)
	}
}

func withInit(i any) {
	switch j := i; j.(type) {
	case int:
		_ = j.(int)
	}
}

func sameName(i any) {
	type T struct{ s string }
	{
		type T struct{ s int }
		switch i.(type) {
		case T:
			_ = i.(T)
		}
	}
	switch i.(type) {
	case T:
		type T struct{ s string }
		_ = i.(T)
	case int:
		_ = i.(int)
	}
}

func aliased(i any) {
	type A = int
	switch i.(type) {
	case A:
		_ = i.(int)
	case byte:
		_ = i.(uint8)
	case any:
		_ = i.(interface{})
	case inner:
		_ = i.(interface{ M() })
	}
}

func nilCase(i any) {
	switch i.(type) {
	case nil:
		_ = i
	case error:
		_ = i.(error).Error()
	}
}

func nilCaseAssert(i any) {
	switch i.(type) {
	case nil:
		_ = i.(int)
	case int:
		_ = i.(int)
	}
}

func gen[P any](i any) {
	switch i.(type) {
	case P:
		_ = i.(P)
	case []P:
		_, ok := i.([]P)
		_ = ok
	}
}

func commaOK(i any) {
	switch i.(type) {
	case int:
		if v, ok := i.(int); ok {
			_ = v
		}
	}
}

var g any

func global() {
	switch g.(type) {
	case int:
		_ = g.(int)
	}
}

func closureTypeSwitch(i any) {
	switch i.(type) {
	case int:
		switch y := i.(type) {
		case int:
			_ = y
		}
		_ = i.(int)
	case bool:
		_ = i.(bool)
	}
}
