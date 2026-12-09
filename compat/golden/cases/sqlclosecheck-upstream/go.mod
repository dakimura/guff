module example.com/sqlclosecheck

go 1.25

require (
	github.com/go-sql-driver/mysql v1.7.1
	github.com/jackc/pgx/v5 v5.5.4
	github.com/jmoiron/sqlx v1.3.5
)

replace (
	github.com/go-sql-driver/mysql => ./stub/mysql
	github.com/jackc/pgx/v5 => ./stub/pgx
	github.com/jmoiron/sqlx => ./stub/sqlx
)
