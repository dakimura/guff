package p

import (
	"database/sql"
	"html/template"
	"net/http"
	"os"
	"os/exec"
	"runtime"
)

type cmdName string

const base cmdName = "ls"
const flag = "-l"
const banner = "<b>hi</b>"

var dyn = "x"

type urlT string

const site urlT = "https://example.com"
const siteURL = "https://example.com"

func cmds(db *sql.DB, user string) {
	// G204 via TryResolve.
	_ = exec.Command("go", "build", "-o", os.DevNull, ".").Run() // other-package constant
	_ = exec.Command("go", "env", "GOOS="+runtime.GOOS).Run()    // other-package constant in +
	_ = exec.Command(string(base), flag).Run()                   // typed constant conversion
	_ = exec.Command((flag)).Run()                               // parenthesized constant
	_ = exec.Command(user).Run()                                 // reported
	_ = exec.Command("sh", "-c", string(base)+user).Run()        // reported
	_ = exec.Command(os.Args[0]).Run()                           // reported: variable
	_ = exec.Command("ls", string(rune(65)))                     // constant conversion of a constant

	// G304 via TryResolve. G107 (ResolveVar) looks only at a bare variable
	// identifier, so the http.Get calls are controls, not TryResolve cases.
	_, _ = os.Open(os.DevNull)           // other-package constant
	_, _ = os.ReadFile(("/tmp/" + flag)) // parenthesized constant expression
	_, _ = os.ReadFile(string(base))     // typed constant conversion
	_, _ = os.ReadFile(user)             // reported
	_, _ = http.Get(string(site))        // typed constant conversion
	_, _ = http.Get((siteURL))           // parenthesized constant
	_, _ = http.Get(dyn)                 // reported

	// G202 via its TryResolve.
	_, _ = db.Query("SELECT * FROM " + string(base) + " WHERE id = 1") // typed constant: silent
	_, _ = db.Query("SELECT * FROM " + (flag))                         // parenthesized: silent
	_, _ = db.Query("SELECT * FROM " + os.DevNull)                     // other-package constant: silent
	_, _ = db.Query("SELECT * FROM " + user)                           // reported

	// G203.
	_ = template.HTML(banner)         // named constant: silent
	_ = template.HTML("<b>" + banner) // constant expression: silent
	_ = template.HTML(("<i>x</i>"))   // parenthesized literal: silent
	_ = template.HTML("<b>" + user)   // reported
	_ = template.JS(string(base))     // typed constant conversion: silent
	_ = template.HTMLAttr(dyn)        // reported
}
