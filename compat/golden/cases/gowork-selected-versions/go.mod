module example.com/a

go 1.22

require (
	example.com/plain/x v1.0.0
	example.com/plain/y v1.0.0
	example.com/quoted/x v1.0.0
	example.com/quoted/y v1.0.0
	example.com/pruned/x v1.0.0
	example.com/pruned/y v1.0.0
	example.com/unpruned/x v1.0.0
	example.com/unpruned/y v1.0.0
	example.com/noline/x v1.0.0
	example.com/noline/y v1.0.0
	example.com/raised/x v1.0.0
	example.com/raised/y v1.0.0
	example.com/raised/z v1.0.0
	example.com/excluded/x v1.0.0
	example.com/excluded/y v1.0.0
)

replace (
	example.com/plain/x v1.0.0 => ./mods/plain/x-low
	example.com/plain/x v1.2.0 => ./mods/plain/x-high
	example.com/plain/y v1.0.0 => ./mods/plain/y-v1_0_0
	example.com/quoted/x v1.0.0 => ./mods/quoted/x-low
	example.com/quoted/x v1.2.0 => ./mods/quoted/x-high
	example.com/quoted/y v1.0.0 => ./mods/quoted/y-v1_0_0
	example.com/pruned/x v1.0.0 => ./mods/pruned/x-low
	example.com/pruned/x v1.2.0 => ./mods/pruned/x-high
	example.com/pruned/y v1.0.0 => ./mods/pruned/y-v1_0_0
	example.com/pruned/z v1.0.0 => ./mods/pruned/z-v1_0_0
	example.com/unpruned/x v1.0.0 => ./mods/unpruned/x-low
	example.com/unpruned/x v1.2.0 => ./mods/unpruned/x-high
	example.com/unpruned/y v1.0.0 => ./mods/unpruned/y-v1_0_0
	example.com/unpruned/z v1.0.0 => ./mods/unpruned/z-v1_0_0
	example.com/noline/x v1.0.0 => ./mods/noline/x-low
	example.com/noline/x v1.2.0 => ./mods/noline/x-high
	example.com/noline/y v1.0.0 => ./mods/noline/y-v1_0_0
	example.com/noline/z v1.0.0 => ./mods/noline/z-v1_0_0
	example.com/raised/x v1.0.0 => ./mods/raised/x-low
	example.com/raised/x v1.2.0 => ./mods/raised/x-high
	example.com/raised/y v1.0.0 => ./mods/raised/y-v1_0_0
	example.com/raised/z v1.0.0 => ./mods/raised/z-v1_0_0
	example.com/raised/z v1.1.0 => ./mods/raised/z-v1_1_0
	example.com/raised/w v1.0.0 => ./mods/raised/w-v1_0_0
	example.com/excluded/x v1.0.0 => ./mods/excluded/x-low
	example.com/excluded/x v1.2.0 => ./mods/excluded/x-high
	example.com/excluded/y v1.0.0 => ./mods/excluded/y-v1_0_0
)

exclude example.com/excluded/x v1.2.0
