module example.com/errorlintup

go 1.24

require (
	example.com/pkg v0.0.0
	golang.org/x/sys v0.0.0
)

replace example.com/pkg => ./expkg

replace golang.org/x/sys => ./xsys
