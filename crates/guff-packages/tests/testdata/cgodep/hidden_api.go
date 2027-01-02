package hidden

type kind _C_int

var buf = kind(_C_SIZE)

func (k kind) size() _C_int { return _C_int(k) + limit }

func fill(r *_C_rec) { *_C_n(r) = buf.size() }

// Limit does not come from C.
const Limit = 7

// User has no C field.
type User struct{ Name string }

// Size is a method whose body alone uses C.
func (u *User) Size() (int, error) {
	var r _C_rec
	fill(&r)
	return int(r.n), nil
}

// Current makes a User.
func Current() (*User, error) { return &User{}, nil }
