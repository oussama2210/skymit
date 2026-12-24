/// Every file in `bypass/` tries to act without the gate. None may compile.
#[test]
fn skipping_the_gate_does_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/bypass/*.rs");
}
