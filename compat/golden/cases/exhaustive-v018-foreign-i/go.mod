module test

go 1.26.0

// ext/ and other/ are modules of their own, so `./...` never analyses them.
require (
	example.com/ext v0.0.0
	example.com/other v0.0.0
)

replace example.com/ext => ./ext

replace example.com/other => ./other
