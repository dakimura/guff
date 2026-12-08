module testdata

go 1.24

require (
	github.com/davecgh/go-spew v1.1.1
	github.com/ghetzel/testify v1.4.1
	github.com/go-logr/logr v1.4.2
	github.com/onsi/ginkgo/v2 v2.22.2
	github.com/pmezard/go-difflib v1.0.0
	github.com/stretchr/objx v0.5.2
	github.com/stretchr/testify v1.11.1
	gopkg.in/yaml.v3 v3.0.1
)

replace github.com/davecgh/go-spew => ./_stub/github.com/davecgh/go-spew
replace github.com/ghetzel/testify => ./_stub/github.com/ghetzel/testify
replace github.com/go-logr/logr => ./_stub/github.com/go-logr/logr
replace github.com/onsi/ginkgo/v2 => ./_stub/github.com/onsi/ginkgo/v2
replace github.com/pmezard/go-difflib => ./_stub/github.com/pmezard/go-difflib
replace github.com/stretchr/objx => ./_stub/github.com/stretchr/objx
replace github.com/stretchr/testify => ./_stub/github.com/stretchr/testify
replace gopkg.in/yaml.v3 => ./_stub/gopkg.in/yaml.v3
