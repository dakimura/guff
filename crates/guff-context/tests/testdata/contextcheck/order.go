// Eight findings of one check. Upstream ranges over a map to report them; guff
// must return them in the order they stand here (`contextcheck_reports_replaced_contexts_in_source_order`).
package order

import "context"

func use(func()) {}

func f(ctx context.Context, n int) {
	use(func() { _ = ctx })
	switch n {
	case 0:
		ctx = context.TODO()
	case 1:
		ctx = context.TODO()
	case 2:
		ctx = context.TODO()
	case 3:
		ctx = context.TODO()
	case 4:
		ctx = context.TODO()
	case 5:
		ctx = context.TODO()
	case 6:
		ctx = context.TODO()
	case 7:
		ctx = context.TODO()
	}
}
