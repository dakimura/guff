module testdata

go 1.24

require (
	github.com/davecgh/go-spew v1.1.1
	github.com/pmezard/go-difflib v1.0.0
	github.com/stretchr/objx v0.5.2
	github.com/stretchr/testify v1.11.1
	gopkg.in/yaml.v3 v3.0.1
)

replace github.com/davecgh/go-spew => ./_stub/github.com/davecgh/go-spew
replace github.com/pmezard/go-difflib => ./_stub/github.com/pmezard/go-difflib
replace github.com/stretchr/objx => ./_stub/github.com/stretchr/objx
replace github.com/stretchr/testify => ./_stub/github.com/stretchr/testify
replace gopkg.in/yaml.v3 => ./_stub/gopkg.in/yaml.v3
