module example.com/protogetter

go 1.24

// The stub proto package as a nested module, as in cases/protogetter.
require example.com/pb v0.0.0

replace example.com/pb => ./pb
