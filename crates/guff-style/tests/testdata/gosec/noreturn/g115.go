package noreturn

import (
	"log"
	"os"
	"runtime"
)

// The body of a range check, in every form: when it cannot return, the
// conversion after it is guarded.

func g115Panic(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		panic("x")
	}
	return uint8(x)
}

func g115Local(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		fail()
	}
	return uint8(x)
}

func g115Paren(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		(fail)()
	}
	return uint8(x)
}

func g115Chain(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		fail2()
	}
	return uint8(x)
}

func g115Ping(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		pingFail(x)
	}
	return uint8(x)
}

func g115Pong(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		pongFail(x)
	}
	return uint8(x)
}

func g115Forever(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		forever()
	}
	return uint8(x)
}

func g115Block(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		block()
	}
	return uint8(x)
}

func g115Goto(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		gotoFail(x)
	}
	return uint8(x)
}

func g115Switch(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		bothFail(x)
	}
	return uint8(x)
}

func g115Value(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		failValue()
	}
	return uint8(x)
}

func g115AssignValue(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		_ = failValue()
	}
	return uint8(x)
}

func g115Pair(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		_, _ = failPair()
	}
	return uint8(x)
}

func g115Generic(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		dieT(x)
	}
	return uint8(x)
}

func g115GenericInst(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		dieT[int](x)
	}
	return uint8(x)
}

func g115Method(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		checker{}.die()
	}
	return uint8(x)
}

func g115MethodPtr(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		(&checker{}).diePtr()
	}
	return uint8(x)
}

func g115MethodExpr(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		checker.die(checker{})
	}
	return uint8(x)
}

func g115MethodExprPtr(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		(*checker).diePtr(nil)
	}
	return uint8(x)
}

func g115Promoted(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		embeds{}.die()
	}
	return uint8(x)
}

func g115PromotedPtr(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		(&embeds{}).diePtr()
	}
	return uint8(x)
}

func g115Box(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		box[int]{}.die()
	}
	return uint8(x)
}

func g115BoxFail(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		boxFail()
	}
	return uint8(x)
}

func g115FuncLit(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		func() { panic("x") }()
	}
	return uint8(x)
}

func g115LitCallsFail(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		func() { fail() }()
	}
	return uint8(x)
}

func g115OtherFile(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		failElsewhere()
	}
	return uint8(x)
}

func g115Maybe(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		maybe(x)
	}
	return uint8(x)
}

func g115Recovers(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		recovers()
	}
	return uint8(x)
}

func g115GotoReturn(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		gotoReturn(x)
	}
	return uint8(x)
}

func g115ParenPanic(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		parenPanic()
	}
	return uint8(x)
}

func g115Exit(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		os.Exit(1)
	}
	return uint8(x)
}

func g115Fatal(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		log.Fatal("x")
	}
	return uint8(x)
}

func g115Goexit(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		runtime.Goexit()
	}
	return uint8(x)
}

func g115Exits(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		exits()
	}
	return uint8(x)
}

func g115Logs(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		logs()
	}
	return uint8(x)
}

func g115GoexitLocal(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		goexit()
	}
	return uint8(x)
}

func g115SelfLoop(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		selfLoop()
	}
	return uint8(x)
}

func g115MutualA(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		mutualA()
	}
	return uint8(x)
}

func g115MutualB(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		mutualB()
	}
	return uint8(x)
}

func g115Interface(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		d.die()
	}
	return uint8(x)
}

func g115FuncVar(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		failVar()
	}
	return uint8(x)
}

func g115LocalFuncVar(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		f := fail
		f()
	}
	return uint8(x)
}

func g115MethodValue(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		f := checker{}.die
		f()
	}
	return uint8(x)
}

func g115Shadow(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		shadow()
	}
	return uint8(x)
}

func g115Defer(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		defer fail()
	}
	return uint8(x)
}

func g115Go(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		go fail()
	}
	return uint8(x)
}

func g115ArgFail(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		println(failValue())
	}
	return uint8(x)
}

func g115Return(x int, d dier) uint8 {
	if x < 0 || x > 255 {
		fail()
		return 0
	}
	return uint8(x)
}

// Conversions nothing reaches.

func g115AfterFail(x int) uint8 {
	fail()
	return uint8(x)
}

func g115InArg(x int) uint8 {
	println(failValue(), uint8(x))
	return 0
}

func g115DeadLit(x int) {
	fail()
	func() { println(uint8(x)) }()
}

func g115InLit(x int) func() uint8 {
	return func() uint8 {
		if x < 0 || x > 255 {
			fail()
		}
		return uint8(x)
	}
}

func g115ElseFails(x int) uint8 {
	if x >= 0 && x <= 255 {
		println("fine")
	} else {
		fail()
	}
	return uint8(x)
}

func g115ElseReturns(x int) uint8 {
	if x >= 0 && x <= 255 {
		println("fine")
	} else {
		maybe(x)
	}
	return uint8(x)
}

func g115Param[T any](x int, b box[T]) uint8 {
	if x < 0 || x > 255 {
		b.die()
	}
	return uint8(x)
}

// Methods of generic types, and generic methods.

func g115BoxPtr(x int) uint8 {
	if x < 0 || x > 255 {
		(&box[int]{}).diePtr()
	}
	return uint8(x)
}

func g115BoxDieExpr(x int) uint8 {
	if x < 0 || x > 255 {
		box[int]{}.dieExpr()
	}
	return uint8(x)
}

func g115BoxMethodExpr(x int) uint8 {
	if x < 0 || x > 255 {
		box[int].die(box[int]{})
	}
	return uint8(x)
}

func g115BoxMethodExprPtr(x int) uint8 {
	if x < 0 || x > 255 {
		(*box[int]).diePtr(nil)
	}
	return uint8(x)
}

func g115BoxPromoted(x int) uint8 {
	if x < 0 || x > 255 {
		embedsBox{}.die()
	}
	return uint8(x)
}

func g115BoxAlias(x int) uint8 {
	if x < 0 || x > 255 {
		boxAlias{}.die()
	}
	return uint8(x)
}

func g115GenericMethod(x int) uint8 {
	if x < 0 || x > 255 {
		checker{}.dieM(1)
	}
	return uint8(x)
}

func g115GenericMethodInst(x int) uint8 {
	if x < 0 || x > 255 {
		checker{}.dieM[string]("x")
	}
	return uint8(x)
}

func g115GenericMethodPromoted(x int) uint8 {
	if x < 0 || x > 255 {
		embeds{}.dieM(1)
	}
	return uint8(x)
}

func g115BoxGenericMethod(x int) uint8 {
	if x < 0 || x > 255 {
		box[int]{}.dieM("x")
	}
	return uint8(x)
}

func g115GenericFail(x int) uint8 {
	if x < 0 || x > 255 {
		genericFail(1)
	}
	return uint8(x)
}

func g115LitMethodValue(x int) uint8 {
	if x < 0 || x > 255 {
		(checker{}.die)()
	}
	return uint8(x)
}

func g115Literal(x int) uint8 {
	if x < 0 || x > 255 {
		(func() { fail() })()
	}
	return uint8(x)
}

func (b box[T]) g115Self(x int) uint8 {
	if x < 0 || x > 255 {
		b.die()
	}
	return uint8(x)
}

func g115TypeParam[T any](x int, v T) uint8 {
	if x < 0 || x > 255 {
		dieT(v)
	}
	return uint8(x)
}

func g115Pairs(x int) uint8 {
	if x < 0 || x > 255 {
		a, err := failPair()
		println(a, err)
	}
	return uint8(x)
}

func g115Range(x int) uint8 {
	if x < 0 || x > 255 {
		for range failSeq {
		}
	}
	return uint8(x)
}

func g115RangeBody(x int) (r uint8) {
	for range seq {
		if x < 0 || x > 255 {
			fail()
		}
		r = uint8(x)
	}
	return r
}

func failSeq(yield func() bool) { panic("no elements") }

func seq(yield func() bool) { yield() }
