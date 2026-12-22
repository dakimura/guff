// Package creds holds G101's four node kinds with literals whose value differs
// from their spelling. gosec measures `strconv.Unquote`'s result: its length,
// its first 16 bytes, its entropy, and the secret patterns.
package creds

type server struct {
	Help     string
	Password string
	Note     string
}

// A URL with a password, closed by an escaped quote.
func urlInQuotes(s string) bool {
	help := "Use a URL like \"https://user:pass@example.com\" to log in"
	var usage = "Use a URL like \"https://user:pass@example.com\" to log in"
	_ = server{Help: "Use a URL like \"https://user:pass@example.com\" to log in"}
	_, _ = help, usage
	return s == "Use a URL like \"https://user:pass@example.com\" to log in"
}

const urlConst = "Use a URL like \"https://user:pass@example.com\" to log in"

// The byte after the host decides: white space ends the URL, a letter does not.
func urlTerminators() {
	a := "Log in at https://user:pass@example.com\nthen wait"
	b := "Log in at https://user:pass@example.com\tthen wait"
	c := "Log in at https://user:pass@example.com\rthen wait"
	d := "Log in at https://user:pass@example.com\fthen wait"
	e := "Log in at https://user:pass@example.com\vthen wait"
	f := "Log in at https://user:pass@example.com\\then wait"
	g := "Log in at https://user:pass@example.com\u00a0then wait"
	h := "Log in at https://user:pass@example.com/a\u00a0b then wait"
	i := "Log in at https://user:pass@example.com/a\u2003\"b"
	j := `Log in at \"https://user:pass@example.com\" then wait`
	k := "Log in at https://user:pass@example.com\x20then wait"
	_, _, _, _, _, _, _, _, _, _, _ = a, b, c, d, e, f, g, h, i, j, k
}

// A pattern that only the value spells.
func spelledByEscapes() {
	a := "\x41KIAI44QH8DHBEXAMPLE"
	b := "\u0041KIAI44QH8DHBEXAMPLE"
	c := "\101KIAI44QH8DHBEXAMPLE"
	d := "\U00000041KIAI44QH8DHBEXAMPLE"
	e := `\x41KIAI44QH8DHBEXAMPLE`
	f := "xAKIA\nI44QH8DHBEXAMPLE"
	g := "{\"type\": \"service_account\", \"id\": 7}"
	h := `{\"type\": \"service_account\", \"id\": 7}`
	i := "api_key = \"0123456789abcdefghijABCDEFGHIJ0123\""
	j := "api_key\n\"0123456789abcdefghijABCDEFGHIJ0123\""
	_, _, _, _, _, _, _, _, _, _ = a, b, c, d, e, f, g, h, i, j
}

// Lengths and entropies of the value.
func measured() {
	passwordShort := "\x71\x7a\x4b\x39\x21\x5f\x76"
	passwordEight := "\x71\x7a\x4b\x39\x21\x5f\x76\x33"
	passwordCut := "\\\\\\\\\\\\\\\\\\\\\\\\\\\\\\\\"
	passwordRepeat := "\x61\x61\x61\x61\x61\x61\x61\x61\x61\x61\x61\x61\x61\x61\x61\x61"
	passwordWord := "\u0070\u0061\u0073\u0073\u0077\u006f\u0072\u0064\u0070\u0061\u0073\u0073"
	passwordNames := "\tpassword\tsecret\n"
	passwordLines := "\n\nHv7#kQ2\n\nzR9!"
	passwordRaw := `\n\nHv7#kQ2\n\nzR9!`
	passwordTabs := "\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t"
	passwordAfter := "aaaaaaaa\x61\x61\x61\x61\x61\x61\x61\x61Hv7#kQ2zR9!"
	_, _, _, _, _ = passwordShort, passwordEight, passwordCut, passwordRepeat, passwordWord
	_, _, _, _, _ = passwordNames, passwordLines, passwordRaw, passwordTabs, passwordAfter
}

// A date's separators include every white space character.
func dates() {
	passwordSpace := "12 31 1999Hv7#kQ"
	passwordTab := "12\t31\t1999Hv7#kQ"
	passwordNewline := "12\n31\n1999Hv7#kQ"
	passwordFeed := "12\f31\f1999Hv7#kQ"
	passwordVertical := "12\v31\v1999Hv7#kQ"
	passwordTwice := "1\t1\t99x1\t1\t99Hv7#"
	_, _, _, _, _, _ = passwordSpace, passwordTab, passwordNewline, passwordFeed, passwordVertical, passwordTwice
}

// Bytes: the value need not be UTF-8, and the cut at 16 can split a character.
func bytes() {
	passwordHigh := "\xff\xfe\xfd\xfc\xfb\xfa\xf9\xf8"
	passwordSeven := "\xff\xfe\xfd\xfc\xfb\xfa\xf9"
	passwordOctal := "\377\376\375\374\373\372\371\370"
	passwordKana := "\u3042\u3044\u3046"
	passwordKanaTwo := "\u3042\u3044"
	passwordSplit := "aaaaaaaaaaaaaaa\u3042\u3044\u3046"
	passwordOrdinal := "\u00aa\u00ba\u00aa\u00ba"
	passwordFraction := "\u00bd\u00bc\u00be\u00b2\u00b3\u00b9"
	passwordRoman := "\u2160\u2161\u2170\u2171"
	passwordDotted := "\u0130\u0130\u0130password"
	tokenURL := "https://user:pass@example.com/\xff\xfe\"x"
	tail := "https://user:pass@example.com/\xff\xfe"
	_, _, _, _, _, _ = passwordHigh, passwordSeven, passwordOctal, passwordKana, passwordKanaTwo, passwordSplit
	_, _, _, _, _, _ = passwordOrdinal, passwordFraction, passwordRoman, passwordDotted, tokenURL, tail
}

// A map key is matched by its value as well.
func keys() {
	_ = map[string]string{"pass\x77ord": "Hv7#kQ2zR9!xW4mT"}
	_ = map[string]string{"\x70\x61\x73\x73": "Hv7#kQ2zR9!xW4mT"}
	_ = map[string]string{"pa\x73s": "Hv7#kQ2zR9!xW4mT"}
	_ = map[string]string{"pa\nss": "Hv7#kQ2zR9!xW4mT"}
	_ = map[string]string{`pa\x73s`: "Hv7#kQ2zR9!xW4mT"}
	_ = server{Note: "\x48v7#kQ2zR9!xW4mT"}
	_ = server{Password: "\x48v7#kQ2zR9!xW4mT"}
}

// Comparisons, on either side.
func compare(password, s string) bool {
	a := password == "\x71\x7a\x4b\x39\x21\x5f\x76"
	b := "\x71\x7a\x4b\x39\x21\x5f\x76\x33" != password
	c := "\x41KIAI44QH8DHBEXAMPLE" == s
	d := s != "\x41KIAI44QH8DHBEXAMPLE"
	return a || b || c || d
}
