module example.com/self

go 1.24

require (
	example.com/a v1.2.3
	example.com/ab v1.0.0
	example.com/Mixed/Case v1.4.0
	example.com/v v1.0.0
	example.com/v/v2 v2.1.0
	example.com/ind v1.0.0 // indirect
	example.com/pre v1.0.0-rc.1
	example.com/pseudo v0.0.0-20230102030405-abcdefabcdef
	example.com/inc v3.1.0+incompatible
)

replace (
	example.com/a => ./stub/fork
	example.com/ab => ./stub/ab
	example.com/Mixed/Case => ./stub/Mixed/Case
	example.com/v => ./stub/v
	example.com/v/v2 => ./stub/v/v2
	example.com/ind v1.0.0 => ./stub/ind-fork
	example.com/pre => ./stub/pre
	example.com/pseudo => ./stub/pseudo
	example.com/inc => ./stub/inc
)
