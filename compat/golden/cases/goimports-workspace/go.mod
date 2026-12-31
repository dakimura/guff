module example.com/ws

go 1.22

require (
	example.com/lib v0.0.0
	example.com/repl v1.0.0
)

replace (
	example.com/lib => ./lib
	example.com/repl => ./other
)
