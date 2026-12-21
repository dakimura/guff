package shapes

// Ünïcödé identifiers make the comment scan fall back to the real scanner.
var ñ = 1

//go:genrate after non-ASCII code
var _ = ñ
