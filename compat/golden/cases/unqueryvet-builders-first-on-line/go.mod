module example.com/unqueryvetbuilders

go 1.22

require (
	github.com/Masterminds/squirrel v0.0.0
	gorm.io/gorm v0.0.0
	gorm.io/gormx v0.0.0
	github.com/jmoiron/sqlx v0.0.0
	entgo.io/ent v0.0.0
	github.com/jackc/pgx/v5 v5.0.0
	github.com/uptrace/bun v0.0.0
	github.com/volatiletech/sqlboiler/v4 v4.0.0
	github.com/go-jet/jet/v2 v2.0.0
)

replace (
	github.com/Masterminds/squirrel => ./stub/github.com/Masterminds/squirrel
	gorm.io/gorm => ./stub/gorm.io/gorm
	gorm.io/gormx => ./stub/gorm.io/gormx
	github.com/jmoiron/sqlx => ./stub/github.com/jmoiron/sqlx
	entgo.io/ent => ./stub/entgo.io/ent
	github.com/jackc/pgx/v5 => ./stub/github.com/jackc/pgx/v5
	github.com/uptrace/bun => ./stub/github.com/uptrace/bun
	github.com/volatiletech/sqlboiler/v4 => ./stub/github.com/volatiletech/sqlboiler/v4
	github.com/go-jet/jet/v2 => ./stub/github.com/go-jet/jet/v2
)
