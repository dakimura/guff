module example.com/importliterals

go 1.24

require (
	example.org/bad v0.0.0
	example.org/yaml.v3 v0.0.0
	github.com/stretchr/testify v1.0.0
	mylib v0.0.0
)

replace example.org/bad => ./bad

replace example.org/yaml.v3 => ./yaml

replace mylib => ./mylib

replace github.com/stretchr/testify => ./testify
