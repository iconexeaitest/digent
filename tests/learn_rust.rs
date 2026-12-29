//! The code shown in docs/LEARN_RUST.md must be the code of the program.

#[test]
fn quoted_code_is_the_real_code() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}")).replace("\r\n", "\n");
    let guide = read("docs/LEARN_RUST.md");
    let mut n = 0;
    for block in guide.split("```rust\n").skip(1).map(|b| b.split("```").next().unwrap()) {
        let (first, code) = block.split_once('\n').unwrap();
        let file = first.strip_prefix("// ").unwrap_or_else(|| panic!("no file name above: {first}"));
        assert!(read(file).contains(code), "not in {file} any more:\n{code}");
        n += 1;
    }
    assert!(n >= 10, "only {n} blocks found");
}
