package p

import _ "embed"

//go:embed data.txt
var crlfEmbed string

var crlfPlain = 1
