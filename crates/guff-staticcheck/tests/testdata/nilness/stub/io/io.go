// Stub of the standard library's io package.
package io

type Reader interface {
	Read(p []byte) (n int, err error)
}
