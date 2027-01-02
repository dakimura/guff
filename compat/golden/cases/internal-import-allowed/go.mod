module example.com/m

go 1.22

require (
	example.com v0.0.0
	example.com/dep v0.0.0
)

replace (
	example.com => ./up
	example.com/dep => ./dep
)
