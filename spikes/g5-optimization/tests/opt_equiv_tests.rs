use omnix_g5_optimization_spike::interp::run;
use omnix_g5_optimization_spike::ir::{AllocKind, Block, Instr, Op, OptFn, OptProgram, Term};
use omnix_g5_optimization_spike::passes::run_all;

#[test]
fn opt_preserves_output_and_eliminates_allocs_copies_and_bounds() {
    let helper = OptFn {
        name: "ten".into(),
        params: vec![],
        blocks: vec![Block {
            instrs: vec![Instr {
                dest: Some(0),
                op: Op::ConstInt(10),
                span_id: 1,
            }],
            term: Term::Return(Some(0)),
        }],
    };
    let main = OptFn {
        name: "main".into(),
        params: vec![],
        blocks: vec![Block {
            instrs: vec![
                Instr { dest: Some(0), op: Op::Call { callee: "ten".into(), args: vec![] }, span_id: 2 },
                Instr { dest: Some(1), op: Op::ConstInt(5), span_id: 3 },
                Instr { dest: Some(2), op: Op::CheckedAdd(0, 1), span_id: 4 },
                Instr { dest: Some(3), op: Op::Copy(2), span_id: 5 },
                Instr { dest: Some(4), op: Op::AllocPair { kind: AllocKind::Heap, f0: 3, f1: 1 }, span_id: 6 },
                Instr { dest: Some(5), op: Op::LoadField { base: 4, field: 0 }, span_id: 7 },
                Instr { dest: None, op: Op::BoundsCheck { index: 1, len: 10 }, span_id: 8 },
                Instr { dest: None, op: Op::Print(5), span_id: 9 },
                Instr { dest: None, op: Op::Drop(4), span_id: 10 },
            ],
            term: Term::Return(None),
        }],
    };

    let unopt = OptProgram {
        fns: vec![helper.clone(), main.clone()],
    };
    let t_unopt = run(&unopt);

    let mut opt = unopt.clone();
    let stats = run_all(&mut opt);
    let t_opt = run(&opt);

    // Semantics equivalence: exact stdout, trap, and drop order!
    assert_eq!(t_unopt.stdout, t_opt.stdout);
    assert_eq!(t_unopt.trap, t_opt.trap);
    assert_eq!(t_unopt.drops, t_opt.drops);

    // Measured optimization wins:
    assert_eq!(stats.inlined_calls, 1);
    assert!(stats.constants_folded >= 1);
    assert_eq!(stats.stack_promoted, 1);
    assert_eq!(stats.sroa_eliminated, 1);
    assert_eq!(stats.bounds_checks_elided, 1);
    assert_eq!(t_unopt.heap_allocs, 1);
    assert_eq!(t_opt.heap_allocs, 0);
    assert_eq!(t_unopt.bounds_checks, 1);
    assert_eq!(t_opt.bounds_checks, 0);
}

#[test]
fn overflow_trap_never_folded_away() {
    let mut prog = OptProgram {
        fns: vec![OptFn {
            name: "main".into(),
            params: vec![],
            blocks: vec![Block {
                instrs: vec![
                    Instr { dest: Some(0), op: Op::ConstInt(i64::MAX), span_id: 1 },
                    Instr { dest: Some(1), op: Op::ConstInt(1), span_id: 2 },
                    Instr { dest: Some(2), op: Op::CheckedAdd(0, 1), span_id: 3 },
                    Instr { dest: None, op: Op::Print(2), span_id: 4 },
                ],
                term: Term::Return(None),
            }],
        }],
    };
    let before = run(&prog);
    let _ = run_all(&mut prog);
    let after = run(&prog);
    assert_eq!(before.trap, after.trap);
    assert_eq!(before.stdout, after.stdout);
}

#[test]
fn div_zero_bounds_and_effect_order_preserved() {
    let mut divz = OptProgram {
        fns: vec![OptFn {
            name: "main".into(),
            params: vec![],
            blocks: vec![Block {
                instrs: vec![
                    Instr { dest: Some(0), op: Op::ConstInt(10), span_id: 1 },
                    Instr { dest: Some(1), op: Op::ConstInt(0), span_id: 2 },
                    Instr { dest: None, op: Op::Print(0), span_id: 3 },
                    Instr { dest: Some(2), op: Op::CheckedDiv(0, 1), span_id: 4 },
                    Instr { dest: None, op: Op::Print(2), span_id: 5 },
                ],
                term: Term::Return(None),
            }],
        }],
    };
    let b = run(&divz);
    let _ = run_all(&mut divz);
    let a = run(&divz);
    assert_eq!(b.stdout, vec!["10"]);
    assert_eq!(b.stdout, a.stdout);
    assert_eq!(b.trap, a.trap);

    let mut oob = OptProgram {
        fns: vec![OptFn {
            name: "main".into(),
            params: vec![],
            blocks: vec![Block {
                instrs: vec![
                    Instr { dest: Some(0), op: Op::ConstInt(5), span_id: 1 },
                    Instr { dest: None, op: Op::BoundsCheck { index: 0, len: 3 }, span_id: 2 },
                    Instr { dest: None, op: Op::Print(0), span_id: 3 },
                ],
                term: Term::Return(None),
            }],
        }],
    };
    let bo = run(&oob);
    let _ = run_all(&mut oob);
    let ao = run(&oob);
    assert_eq!(bo.trap, ao.trap);
    assert_eq!(bo.bounds_checks, 1);
    assert_eq!(ao.bounds_checks, 1); // Out-of-bounds check NOT eliminated!
}

#[test]
fn branch_and_drop_order_preserved() {
    let mut prog = OptProgram {
        fns: vec![OptFn {
            name: "main".into(),
            params: vec![],
            blocks: vec![
                Block {
                    instrs: vec![
                        Instr { dest: Some(0), op: Op::ConstBool(true), span_id: 1 },
                        Instr { dest: Some(1), op: Op::ConstInt(1), span_id: 2 },
                        Instr { dest: Some(2), op: Op::ConstInt(2), span_id: 3 },
                    ],
                    term: Term::Branch { cond: 0, yes: 1, no: 2 },
                },
                Block {
                    instrs: vec![
                        Instr { dest: None, op: Op::Print(1), span_id: 4 },
                        Instr { dest: None, op: Op::Drop(2), span_id: 5 },
                        Instr { dest: None, op: Op::Drop(1), span_id: 6 },
                    ],
                    term: Term::Return(None),
                },
                Block {
                    instrs: vec![Instr { dest: None, op: Op::Print(2), span_id: 7 }],
                    term: Term::Return(None),
                },
            ],
        }],
    };
    let before = run(&prog);
    let _ = run_all(&mut prog);
    let after = run(&prog);
    assert_eq!(before.stdout, vec!["1"]);
    assert_eq!(before.stdout, after.stdout);
    assert_eq!(before.drops, vec![2, 1]);
    assert_eq!(before.drops, after.drops);
}
