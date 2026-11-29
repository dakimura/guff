package c

// A type named println: the bare conversion is a type (excluded).
type println int

func conv() {
	_ = println(1)
	_ = (println)(2)
	_ = []println{println(3)}
}
