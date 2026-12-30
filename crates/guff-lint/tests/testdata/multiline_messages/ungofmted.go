package forbid

func ungofmted(f func(int, int) *box) {
	f(1,
2).p.String()
	f(1,2).p.String()
	f(1 ,2).p.String()
	f( 1, 2 ).p.String()
	f(0XF, 2).p.String()
}
