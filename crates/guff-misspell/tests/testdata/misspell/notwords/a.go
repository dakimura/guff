// Package a has misspellings next to paths, addresses and URLs.
package a

// Two words around a slash are not a path: and/recieve, recieve/or, a/b/recieve.
// A path starts after a space: /usr/recieve and /recieve/x then recieve.
// In parentheses (/x recieve) recieve, in brackets [/x recieve] recieve.
// Other brackets do not count: {/x recieve} </recieve>.
// Not closed on the line (/x recieve
// The last thing on the line: /usr/recieve
//recieve right after the slashes, recieve
// A slash after a multi-byte character: é/recieve あ/recieve.

// Addresses: recieve@example.com, <recieve@example.com> and recieve@localhost.
// The last thing on the line: recieve@example.com
// Upper case, last thing on the line: recieve@Example.com

// Hosts: recieve.example.com, but recieve.Example.com is code.
// Escapes: \recieve \nrecieve.

// URLs: https://example.com/recieve recieve ftp://example.com?recieve
// Only an ASCII space ends one: https://example.com/a　recieve recieve

func f() string {
	return "and/recieve /usr/recieve recieve@example.com"
}
