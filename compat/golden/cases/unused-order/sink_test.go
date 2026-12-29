package unusedorder

// A package variable of a test file is met by a write to it.
func deadSink() { sink = 1 }

var bSink, sink int
