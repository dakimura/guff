package sa

import (
	"regexp"
	"text/template"
)

func Regexps() {
	// Scripts Unicode 16 and 17 added: valid since go1.27.
	regexp.MustCompile(`\p{Garay}`)
	regexp.MustCompile(`\p{Tolong_Siki}+`)
	regexp.MustCompile(`[\p{Sunuwar}\P{Kirat_Rai}]`)
	// Script keys that are not canonical: go1.27 finds them through
	// canonicalName, go1.26 rejected them.
	regexp.MustCompile(`\p{Old_Italic}`)
	regexp.MustCompile(`\p{old italic}`)
	regexp.MustCompile(`\p{greek}`)
	// Control: a misspelt script.
	regexp.MustCompile(`\p{Old_Italics}`)
	// Control: never a script.
	regexp.MustCompile(`\p{NotAScript}`)
}

func Templates() {
	// Identifiers made of letters and digits Unicode 16 and 17 added.
	template.Must(template.New("a").Parse(`{{.AꟋ}}`))
	template.Must(template.New("b").Parse(`{{.࢏x}}`))
	template.Must(template.New("c").Parse(`{{$v𐵀 := 1}}{{$v𐵀}}`))
	// Control: a symbol is never part of an identifier.
	template.Must(template.New("d").Parse(`{{.A§}}`))
}
