package p

// No struct in this file embeds anything, so the analyzer skips its
// comment-aware re-parse. Every struct here must still report nothing.
type Plain struct {
	// X is documented.
	X int
	Y string
}

func plain() {
	_ = struct {
		A int
		B int
	}{}
}
