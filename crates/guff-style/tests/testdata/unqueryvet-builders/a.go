package p

import (
	"fmt"

	"entgo.io/ent"
	sq "github.com/Masterminds/squirrel"
	. "github.com/go-jet/jet/v2/postgres"
	"github.com/go-jet/jet/v2/postgres"
	"github.com/jackc/pgx/v5"
	"github.com/jmoiron/sqlx"
	"github.com/uptrace/bun"
	"github.com/volatiletech/sqlboiler/v4/queries/qm"
	mods "github.com/volatiletech/sqlboiler/v4/queries/qm"
	"gorm.io/gorm"
	"gorm.io/gormx"
)

const star = "*"

func use(...any) {}

func squirrel(b sq.SelectBuilder, p *sq.SelectBuilder) {
	use(sq.Select())
	use(sq.Select("*"))
	use(sq.Select(`*`))
	use(sq.Select(""))
	use(sq.Select("id", "*"))
	use(sq.Select("id"))
	use(sq.Select(star))
	use(sq.Select("\x2a"))
	use(sq.Select(("*")))
	use((sq.Select)("*"))
	use(sq.StatementBuilder.Select("*").From("t"))
	use(sq.Select().From("t"))
	use(sq.Select().Columns("id").From("t"))
	use(sq.Select().Columns("*").From("t"))
	use(sq.Select("id").Column("*").Where("a"))
	use(b.From("t").Select())
	use(b.From("t").Where("x").LeftJoin("u").Select())
	use(b.From("t").Limit(1).Select().Columns("id"))
	use(b.From("t").Columns("id").Select())
	use((b.From("t")).Select())
	use(p.Columns("*"))
	use(b.Limit(1).Columns("a", "*").Limit(2))
	use(sq.Select("SELECT * FROM t"))
	use(b.Where("SELECT * FROM t"))
	use(sq.SelectBuilder.Columns(b, "*"))
	use((*sq.SelectBuilder).Columns(p, "*"))
	b = b.Columns(
		"id",
	).Columns(
		"*",
	)
}

type repo struct {
	*gorm.DB
	db   gorm.DB
	all  []*gorm.DB
	by   map[string]gorm.DB
	next **gorm.DB
}

type (
	aliased = gorm.DB
	defined gorm.DB
	pointer *gorm.DB
)

func orm(db *gorm.DB, r repo, a *aliased, al gorm.Alias, x *gormx.DB, pt pointer, u any) {
	db.Select("*")
	db.Select("id")
	db.Select("id", "*")
	db.Select("id, (select * from t)")
	db.Select("SELECT\t* FROM t")
	db.Select("ſelect * from t")
	db.Select("SELECT t.* FROM t")
	db.Select("a", "(SELECT * FROM t)")
	db.Raw("select * from t")
	db.Raw(`SELECT *`)
	db.Raw("SELECT *", "SELECT * FROM t")
	db.Raw("SELECT COUNT(*), (SELECT * FROM t)")
	db.Raw("SELECT * " + "FROM t")
	db.Raw(fmt.Sprintf("SELECT * FROM %s", "t"))
	db.Exec("insert into u select * from t")
	db.Exec("insert into u select id from t")
	db.Where("id in (select * from t)")
	db.Model(u).Find(u)
	db.Model(u).Select("*").Find(u)
	db.Find(u).Model(u)
	db.First(u).Where("a").Table("t")
	db.Scan(u).Select("id").Model(u)
	db.Find(u).Model(u).Select("*").Model(u)
	db.Find(u).Model(u).Find(u).Model(u)
	r.Select("*")
	r.DB.Select("*")
	r.db.Select("*")
	r.all[0].Select("*")
	(*r.next).Select("*")
	(db).Select("*")
	(*db).Select("*")
	a.Select("*")
	al.Select("*")
	x.Select("*")
	db.Select("*").Error.Error()
	gorm.Raw("SELECT * FROM t")
	gorm.G[int](db).Select("*")
	func() *gorm.DB { return db }().Select("*")
	(*gorm.DB).Select(db, "*")
	use(func() any { return db.Select("*") }, db.Raw, pt)
	row := db.Where(db.Select("*")).Find(u, db.Raw("SELECT * FROM t"))
	defer row.Select("*")
	go row.Select("*")
}

func generic[T *gorm.DB, U interface{ Select(any, ...any) *gorm.DB }](t T, u U) {
	(*gorm.DB)(t).Select("*")
	u.Select("*")
}

func extensions(db *sqlx.DB, u any) {
	use(db.Select(u, "SELECT * FROM t"))
	use(db.Select("SELECT * FROM t", "SELECT id FROM t"))
	use(db.Get(u, "SELECT * FROM t WHERE id = ?", 1))
	use(db.Queryx("SELECT * FROM t"))
	use(db.QueryRowx("SELECT * FROM t"))
	use(db.MustExec("SELECT * FROM t"))
	use(db.NamedExec("SELECT * FROM t", u))
	use(db.NamedQuery("SELECT * FROM t", u))
	use(db.NamedQuery("SELECT id FROM t", "SELECT * FROM u"))
	use(db.Queryx("SELECT * x"))
	use(db.Queryx("SELECT COUNT(*), SELECT * FROM t"))
	use(db.Preparex("SELECT * FROM t"))
	use(sqlx.Get(db, u, "SELECT * FROM t"))
}

func entities(c *ent.Client, q *ent.Query) {
	use(c.Query().All(1))
	use(c.Query().Where().Select("id").All(1))
	use(q.All(1).Query())
	use(q.All(1).Where().Only(1).Query())
	use(q.All(1).Select("id").Query())
	use(q.All(1).Query().Select("id"))
}

func postgresDriver(c *pgx.Conn, tx pgx.Tx, ctx any) {
	use(c.Query(ctx, "SELECT * FROM t"))
	use(c.QueryRow(ctx, "SELECT * FROM t"))
	use(c.Exec(ctx, `
		select * from t`))
	use(c.Prepare(ctx, "SELECT *", "SELECT * FROM t"))
	use(c.Prepare(ctx, "name", "SELECT * FROM t"))
	use(c.QueryFunc(ctx, "SELECT * FROM t"))
	use(c.SendBatch(ctx, "SELECT * FROM t"))
	use(c.Query("SELECT * FROM t", "SELECT id FROM t"))
	use(c.Query(ctx, "SELECT id FROM t", "SELECT * FROM t"))
	use(tx.Query(ctx, "SELECT * FROM t"))
	use(c.Query(call(ctx, "SELECT * FROM t")))
}

func call(ctx any, s string) (any, string) { return ctx, s }

func buns(db *bun.DB, q *bun.SelectQuery, ctx any) {
	use(q.Column("*"))
	use(q.ColumnExpr("*"))
	use(q.Column("id", "*", "*").Model(nil))
	use(db.NewSelect().Column("*").ColumnExpr("*").Scan(ctx))
	use(db.NewSelect().Scan(ctx))
	use(q.Scan(ctx).NewSelect())
	use(q.Exec(ctx).Column("id").NewSelect())
	use(q.Exec(ctx).Model(nil).NewSelect().Column("id"))
	use(db.NewRaw("SELECT * FROM t"))
	use(db.Raw("select * from t"))
	use(db.Raw("select id from t", "SELECT *"))
}

func users(...qm.QueryMod) *qm.Query { return nil }

func boiler(ctx any) {
	use(qm.Select("*"))
	use(qm.Select("id", `*`))
	use(mods.Select("*"))
	use(users(qm.Select("*")).All(ctx))
	use(users().All(ctx))
	use(users().One(ctx))
	use(users().Count(ctx))
	use(users(qm.Where("a")).All(ctx))
	use(users(qm.Where("a"), qm.Select("id")).One(ctx))
	use(qm.NewQuery().All(ctx))
	use((users()).All(ctx))
	q := users()
	use(q.All(ctx))
	{
		qm := sq.StatementBuilder
		use(qm.Select("*"))
	}
}

var AllColumn Projection

func jet(t postgres.Table, v postgres.View) {
	use(SELECT(STAR))
	use(SELECT(AllColumn, STAR, t.AllColumns))
	use(SELECT(t.AllColumns).FROM(t))
	use(SELECT(v.AllColumns()))
	use(SELECT(v.Star()))
	use(SELECT(AllColumns))
	use(SELECT((STAR)))
	use(SELECT(AllColumn).UNION(postgres.STAR))
	use(SELECT(AllColumn).UNION(postgres.STAR, STAR).FROM(t))
	use(postgres.SELECT(postgres.STAR))
	use(postgres.SELECT(postgres.STAR).FROM(t))
	use(RawStatement("SELECT * FROM t"))
	use(RawStatement("SELECT id FROM t"))
	use(postgres.RawStatement("SELECT * FROM t"))
	use(SELECT(AllColumn).RawStatement("SELECT * FROM t"))
	use(v.Raw("select *"))
	use(use, STAR, v.AllColumns)
	{
		SELECT := func(Projection) int { return 0 }
		use(SELECT(STAR))
	}
}

type own struct{}

func (own) Select(...string) own { return own{} }
func (own) Raw(string) own       { return own{} }

func notABuilder(o own, d defined) {
	o.Select("*").Raw("SELECT * FROM t")
	use(d)
}
