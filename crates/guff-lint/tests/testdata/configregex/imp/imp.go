// Package imp imports under the wrong names.
package imp

import (
	b "bufio"
	y "bytes"
	h "crypto/sha256"
	j "encoding/json"
	x "encoding/xml"
	f "fmt"
	"go/ast"
	t "go/token"
	a "math/big"
	w "net/http"
	u "net/url"
	"os"
	p "path/filepath"
	s "strings"
	c "unicode/utf8"
)

var (
	_ = b.NewReader
	_ = y.ToUpper
	_ = h.New
	_ = j.Marshal
	_ = x.Marshal
	_ = f.Sprint
	_ = ast.Print
	_ = t.NewFileSet
	_ = a.NewInt
	_ = w.StatusText
	_ = u.Parse
	_ = os.Args
	_ = p.Join
	_ = s.ToUpper
	_ = c.RuneLen
)
