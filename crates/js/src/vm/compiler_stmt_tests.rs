//! Jump-fusion compiler tests (split from `compiler_stmt` for the cap).

use super::*;
use crate::vm::compiler::compile_program;
use crate::vm::heap::Heap;
use crate::vm::parser::parse_program;

#[test]
fn while_condition_with_integer_literal_emits_fused_jump() {
    let program = parse_program("var x = 0; while (x < 8) { x = x + 1; }", false).unwrap();
    let mut heap = Heap::new();
    let (chunk_id, _) = compile_program(&mut heap, 0, &program).unwrap();
    let code = &heap.chunk(chunk_id).unwrap().code;
    assert!(
        code.iter()
            .any(|op| matches!(op, Op::JumpIfFalseImm { val: 8, .. })),
        "expected a fused compare-and-jump: {code:?}"
    );
}
