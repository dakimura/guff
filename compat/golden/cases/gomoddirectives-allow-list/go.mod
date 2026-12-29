module example.com/gomoddirectives/allow

go 1.25

replace example.com/local => ./local

replace example.com/other => example.com/z v1.2.3

replace "example.com/quoted" v1.0.0 => example.com/z v1.2.3

replace example.com/not-listed => example.com/z v1.2.3
