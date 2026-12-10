package p

import (
	"io/ioutil"
	"os"
	"path"
	"path/filepath"
)

type tmpPath string

const (
	tmpFile           = "/tmp/out.txt"
	varTmpDir         = "/var/tmp"
	homeFile          = "/home/u/out.txt"
	typedTmp  tmpPath = "/usr/tmp/x"
)

func temps(name string, data []byte) {
	_, _ = os.Create("/tmp/a")                          // literal
	_, _ = os.Create(tmpFile)                           // named constant
	_, _ = os.Create(homeFile)                          // not under /tmp
	_, _ = os.Create("/tmp/" + "b")                     // constant concatenation
	_, _ = os.Create("/tm" + "p/c")                     // constant only as a whole
	_, _ = os.Create("/tm" + "p/" + name)               // leftmost operand "/tm"
	_, _ = os.Create("/tmp/" + "d/" + name)             // leftmost operand "/tmp/"
	_, _ = os.Create("/tmp" + name)                     // leftmost literal
	_, _ = os.Create(name + "/tmp")                     // leftmost non-constant
	_, _ = os.Create(("/tmp/e"))                        // parenthesized
	_, _ = os.Create(string(typedTmp))                  // typed constant converted
	_, _ = os.Create(filepath.Join(os.TempDir(), name)) // os.TempDir
	_, _ = os.Create(filepath.Join(varTmpDir, name))    // constant inside Join
	_, _ = os.Create(path.Join("/var/tmp", name))       // literal inside path.Join
	_ = os.WriteFile(tmpFile, data, 0o600)              // os.WriteFile
	_ = ioutil.WriteFile(varTmpDir+"/f", data, 0o600)   // ioutil.WriteFile, constant +
	_ = os.WriteFile(filepath.Join(homeFile, name), data, 0o600)
	_, _ = os.Create(filepath.Join("/tmp", name) + ".x") // Join as the leftmost operand
	_, _ = os.Create(os.TempDir() + "/x")                // os.TempDir as the leftmost operand
	_, _ = os.Create(("/tmp/" + name) + "x")             // parens are not stripped

	local := "/tmp/g"
	_, _ = os.Create(local) // variable
}
