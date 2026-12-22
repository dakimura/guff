package keys

import (
	"net/http"
	h "net/http"
)

type opener struct{ http http1 }

type http1 struct{}

func (http1) Dir(string) http.Dir          { return "" }
func (http1) Dirs(string, string) http.Dir { return "" }
func (http1) Open(string) http.Dir         { return "" }

// dirs is G111: a regular expression over `x.Name(literal)`, one argument at a
// time, that never looks at what the names mean.
func dirs() []http.Dir {
	var myhttp http1
	var o opener
	return []http.Dir{
		http.Dir("/"),
		(http.Dir)("/"),
		http.Dir(("/")),
		http.Dir(`/`),
		http.Dir("\x2f"),
		http.Dir("/srv"),
		h.Dir("/"),
		h.Dir("/srv"),
		myhttp.Dir("/"),
		myhttp.Dirs("/", "/srv"),
		myhttp.Open("/srv"),
		o.http.Dir("/"),
	}
}

// shadowed calls a method on a variable named like the package.
func shadowed() http.Dir {
	var http http1
	http.Open("/")
	return http.Dir("/")
}
