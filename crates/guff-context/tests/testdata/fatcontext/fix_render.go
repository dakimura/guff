package p

import "context"

type fixKey struct{}

// The suggested fix replaces the whole statement with a go/printer copy whose
// token is `:=`: operands on later lines keep their line breaks, and comments
// inside the statement are dropped (golangci-lint 2.16.0, fatcontext v0.10.1).

func fixMultiLine(ctx context.Context) {
	for i := 0; i < 3; i++ {
		ctx = context.WithValue(ctx,
			fixKey{}, i)
	}
}

func fixInlineComment(ctx context.Context) {
	for i := 0; i < 3; i++ {
		ctx = context.WithValue(ctx /* c */, fixKey{}, i) // trailing
	}
}

func fixLineComment(ctx context.Context) {
	for i := 0; i < 3; i++ {
		ctx = context.WithValue(
			ctx, // first
			fixKey{},
			i,
		)
	}
}

func fixParen(ctx context.Context) {
	for i := 0; i < 3; i++ {
		ctx = (context.WithValue(ctx, fixKey{}, i))
	}
}

func fixCompositeArg(ctx context.Context) {
	for i := 0; i < 3; i++ {
		ctx = context.WithValue(ctx, fixKey{}, struct {
			A int
		}{i})
	}
}

func fixFuncLit(ctx context.Context) {
	go func() {
		ctx = context.WithValue(ctx, // in a literal
			fixKey{}, 1)
	}()
}
