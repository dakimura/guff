package p

func sink(...string) {}

func queries() {
	sink("select * from t")
	sink("SeLeCt * FrOm t")
	sink("(select * from t)")
	sink("ſelect * from t")
	sink("SELECT *")
	sink("select * -- from t")
	sink("-- select * from t")
	sink("sel ect * from t")
	sink("select", "* from t")
	sink("select id from t")
	sink("select count(*) from t")
	sink("select count(*), * from t")
	sink("select max(*) from t")
	sink("select * from information_schema.tables")
	sink("select * from pg_catalog.pg_class")
	sink("select * from sys.objects")
	sink("s", "S", "selec", "xselect * from t")
	sink(`
		select
			*
		from t
	`)
	sink(`select -- the columns
		* from t`)
}
