//! Integration tests for the number-only bytecode prototype.
//!
//! TDD: each test observes compilation output or VM behaviour through the
//! public API only. ECMA-262 §13.15 (assignment) and the Pratt parser's
//! precedence table define the expected results.

use megi_js_native::bytecode::{Op, compile_number_program, run_number_program};

/// Computed f64 values are compared with a tolerance (`num-float-compare`).
fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn compiles_and_runs_a_number_constant() {
    // Arrange
    let source = "42;";

    // Act
    let program = compile_number_program(source).expect("constant must compile");
    let result = run_number_program(&program);

    // Assert
    assert_eq!(program.ops, vec![Op::LoadConst(42.0), Op::Halt]);
    assert_eq!(program.slots, 0);
    assert_close(result, 42.0);
}

#[test]
fn respects_multiplication_precedence_over_addition() {
    // Arrange
    let source = "1 + 2 * 3;";

    // Act
    let program = compile_number_program(source).expect("arithmetic must compile");
    let result = run_number_program(&program);

    // Assert
    assert_eq!(
        program.ops,
        vec![
            Op::LoadConst(1.0),
            Op::LoadConst(2.0),
            Op::LoadConst(3.0),
            Op::Mul,
            Op::Add,
            Op::Halt,
        ]
    );
    assert_close(result, 7.0);
}

#[test]
fn stores_and_reloads_variables_on_assignment() {
    // Arrange
    let source = "var x = 4; x = x * 2 + 1;";

    // Act
    let program = compile_number_program(source).expect("assignment must compile");
    let result = run_number_program(&program);

    // Assert
    assert_eq!(program.slots, 1);
    assert!(program.ops.contains(&Op::StoreSlot(0)), "{:?}", program.ops);
    assert!(program.ops.contains(&Op::LoadSlot(0)), "{:?}", program.ops);
    assert_close(result, 9.0);
}

#[test]
fn rejects_unsupported_constructs_with_a_clear_error() {
    let error = compile_number_program("if (true) { 1; }").expect_err("if must be rejected");
    assert!(
        error.contains("unsupported statement"),
        "unexpected error: {error}"
    );
}

#[test]
fn for_loop_computes_sum() {
    // Arrange
    let source = "var acc=0; for(var i=0;i<20000;i++){acc = acc + i;} acc";

    // Act
    let program = compile_number_program(source).expect("for loop must compile");
    let result = run_number_program(&program);

    // Assert: sum(0..20000) = 199990000 (ECMA-262 §13.7.4).
    assert!(
        program.ops.iter().any(|op| matches!(op, Op::Jump(_))),
        "missing backward jump: {:?}",
        program.ops
    );
    assert!(
        program
            .ops
            .iter()
            .any(|op| matches!(op, Op::JumpIfFalse(_))),
        "missing conditional exit: {:?}",
        program.ops
    );
    assert_close(result, 199_990_000.0);
}

#[test]
fn step_limit_stops_unbounded_loops() {
    let program = compile_number_program("for(;;){}").expect("empty for loop must compile");
    assert_close(run_number_program(&program), 0.0);
}
