use super::*;

fn group(pattern: &str, input: &str, index: usize) -> Option<String> {
    let found = exec(pattern, "", input, 0)?;
    let (start, end) = found.groups[index]?;
    Some(input.chars().skip(start).take(end - start).collect())
}

#[test]
fn scheme_capture_from_the_url_prelude() {
    assert_eq!(
        group(r"^([A-Za-z][A-Za-z0-9+.-]*:)", "https://example.test", 1).as_deref(),
        Some("https:")
    );
}

#[test]
fn alternation_and_quantifiers() {
    assert!(test("^(cat|dog)+$", "", "catdogcat"));
    assert!(!test("^(cat|dog)+$", "", "catfish"));
    assert!(test("^a{2,3}$", "", "aaa"));
    assert!(!test("^a{2,3}$", "", "a"));
    assert!(test("^\\d{3}-\\d{2}$", "", "123-45"));
}

#[test]
fn lookahead_and_boundaries() {
    assert!(test(r"^(?=.*\d).+$", "", "abc1"));
    assert!(!test(r"^(?=.*\d).+$", "", "abc"));
    assert!(test(r"\bword\b", "", "a word here"));
    assert!(!test(r"\bword\b", "", "swordfish"));
}

#[test]
fn classes_escapes_and_case_insensitive() {
    assert!(test(r"^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$", "", "token-1"));
    assert!(test(r"^\s+$", "", " \t\n"));
    assert!(exec("abc", "i", "xAbCx", 0).is_some());
    assert!(test(r"^[\u0009\u000A]+$", "", "\t\n"));
}

#[test]
fn exec_finds_the_leftmost_match_and_index() {
    let found = exec("[0-9A-Za-z_]", "", "a b", 0).expect("match");
    assert_eq!(found.groups[0], Some((0, 1)));
    let found = exec(r"(\d{3})", "", "x 123 y", 0).expect("match");
    assert_eq!(found.groups[0], Some((2, 5)));
    assert_eq!(found.groups[1], Some((2, 5)));
}
