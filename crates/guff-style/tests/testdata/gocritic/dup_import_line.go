// Five packages imported twice, all on one line: the final sort by line leaves
// the ten findings as they come.
package order

import (a0 "bytes"; b0 "bytes"; a1 "errors"; b1 "errors"; a2 "fmt"; b2 "fmt"; a3 "os"; b3 "os"; a4 "strings"; b4 "strings")

var _ = []any{
	a0.Contains, b0.Contains,
	a1.New, b1.New,
	a2.Println, b2.Println,
	a3.Exit, b3.Exit,
	a4.Contains, b4.Contains,
}
