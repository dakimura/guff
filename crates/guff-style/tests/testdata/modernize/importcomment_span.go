package importcomment /* a
b */ // import "example.com/span"

// A group that starts on the package line and ends later: not reported.
func span() {}
