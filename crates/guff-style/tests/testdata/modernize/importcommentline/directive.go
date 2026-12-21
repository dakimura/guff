// The package clause sits after a //line directive: upstream reports the
// import comment, guff used to drop it (the adjusted line was out of range).

//line other.go:50
package importcommentline // import "example.com/modernizeimportcomment/importcommentline"

func G() {}
