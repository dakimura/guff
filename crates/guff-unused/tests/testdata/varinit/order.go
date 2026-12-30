// Two findings on a line: the first one met is reported.
package order

var F1 = func() { type b1 int; type a1 int }

var F2 = func() { const b2, a2 = 1, 2; type c2 int }

var d3, F3 = 1, func() { type b3 int }

type leaf4 int; var F4 = func() { type b4 leaf4; const a4 leaf4 = 1 }

var F5 = func() { { type z5 int }; type a5 int }

type leaf6 int; var F6 = func() { if true { type z6 leaf6 }; type a6 struct{ l leaf6 } }
