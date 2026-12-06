#[cfg(test)]
pub(crate) mod fused_op_tests {
    use crate::vm::ast::{AssignOp, AssignTarget, BinOp, Expr};
    use crate::vm::bytecode::Op;
    use crate::vm::compiler::{Compiler, compile_program};
    use crate::vm::heap::Heap;
    use crate::vm::parser::parse_program;

    #[test]
    fn integer_literals_emit_fused_arithmetic_ops() {
        let program = parse_program("var x = 3; x + 1; x - 2; x < 8; x++;", false).unwrap();
        let mut heap = Heap::new();
        let (chunk_id, _) = compile_program(&mut heap, 0, &program).unwrap();
        let code = &heap.chunk(chunk_id).unwrap().code;
        assert!(
            code.iter()
                .any(|op| matches!(op, Op::AddImm { val: 1, .. })),
            "expected a fused add-immediate: {code:?}"
        );
        assert!(
            code.iter()
                .any(|op| matches!(op, Op::SubImm { val: 2, .. })),
            "expected a fused sub-immediate: {code:?}"
        );
        assert!(
            code.iter().any(|op| matches!(op, Op::LtImm { val: 8, .. })),
            "expected a fused compare-immediate: {code:?}"
        );
        assert!(
            code.iter()
                .any(|op| matches!(op, Op::AddImm { val: 1, .. })),
            "expected `x++` to emit an add-immediate: {code:?}"
        );
    }

    #[test]
    fn local_to_local_assign_emits_one_fused_op() {
        let mut heap = Heap::new();
        let mut compiler = Compiler::new(&mut heap, 0, false, false);
        for (name, slot) in [("x", 0), ("y", 1)] {
            let sid = compiler.heap.intern(name);
            compiler.locals.insert(sid, slot);
        }
        compiler.local_count = 2;
        compiler.next_temp = 2;
        let value = Expr::Binary {
            op: BinOp::Add,
            lhs: Box::new(Expr::Ident("x".into())),
            rhs: Box::new(Expr::Ident("y".into())),
        };
        compiler
            .compile_assign(
                &AssignTarget::Ident("x".into()),
                AssignOp::Assign,
                &value,
                2,
            )
            .unwrap();
        assert!(
            matches!(
                compiler.chunk.code[0],
                Op::AddLocalLocal {
                    slot: 0,
                    dst: 2,
                    lhs: 0,
                    rhs: 1
                }
            ),
            "unexpected code: {:?}",
            compiler.chunk.code
        );
    }

    #[test]
    fn local_compound_assign_emits_one_fused_op() {
        let mut heap = Heap::new();
        let mut compiler = Compiler::new(&mut heap, 0, false, false);
        let slot = compiler.heap.intern("x");
        compiler.locals.insert(slot, 0);
        compiler.local_count = 1;
        compiler.next_temp = 1;
        compiler
            .compile_assign(
                &AssignTarget::Ident("x".into()),
                AssignOp::AddAssign,
                &Expr::Number(1.0),
                1,
            )
            .unwrap();
        assert!(
            matches!(
                compiler.chunk.code[0],
                Op::AddLocalImm {
                    slot: 0,
                    dst: 1,
                    val: 1
                }
            ),
            "unexpected code: {:?}",
            compiler.chunk.code
        );
    }
}
