//! RegExp subset tests for Megi's native safe-Rust JS VM: code-unit
//! semantics, groups/backrefs/alternation, lookaround, named groups,
//! class escapes, quantified assertions and `lastIndex` (g/y flags).

use megi_js::vm::Vm;

#[test]
fn regexp_builtin_subset() {
    let mut vm = Vm::new();
    let result = vm
        .eval("var r = RegExp('a.c'); r.test('abc') + ':' + r.test('xbc') + ':' + RegExp('^ab$').test('ab') + ':' + RegExp('[0-9]+').test('x42y');")
        .expect("RegExp test");
    assert_eq!(result.format(&vm.heap), "true:false:true:true");
    let result = vm
        .eval("RegExp('b+').exec('abbc')[0];")
        .expect("RegExp exec");
    assert_eq!(result.format(&vm.heap), "bb");
}

#[test]
fn regexp_matches_code_units_without_u_flag() {
    // ECMA-262 §22.2: without the `u` flag a pattern matches UTF-16 code
    // units (`.` consumes one unit, a quantifier binds to the preceding
    // unit, indices count units); with `u` it matches code points.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /^.$/.test("𝄞"),
                /^.$/u.test("𝄞"),
                /^𝄞*$/.test(""),
                /^𝄞*$/u.test(""),
                /./.exec("𝄞")[0].length,
                RegExp("b").exec("a𝄞b").index,
                "𝄞".match(/./u)[0].length,
            ].join(",");
            "#,
        )
        .expect("regexp code units");
    assert_eq!(result.format(&vm.heap), "false,true,false,true,1,3,2");
}

#[test]
fn regexp_groups_backrefs_alternation_and_bounds() {
    // ECMA-262 §22.2: capturing groups, backreferences, alternation,
    // bounded quantifiers, lazy quantifiers and the `i`/`m` flags.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /^(a+)(b*)$/.exec("aabb")[1],
                /^(a+)(b*)$/.exec("aabb")[2],
                /(foo|bar)+/.exec("foobarbar")[0],
                /(a|b)*abb/.test("ababb"),
                /(ab)\1/.test("abab"),
                /(ab)\1/.test("abac"),
                /a{2,3}/.exec("aaaa")[0],
                /a{2,}/.exec("aaaa")[0],
                /a{2}/.exec("aaaa")[0],
                /a+?/.exec("aaa")[0],
                /a*?/.exec("aaa")[0],
                /HELLO/i.test("hello"),
                /^b/m.test("a\nb"),
                /^b/.test("a\nb"),
                /(?:xy)+z/.test("xyxyz"),
                "abc123def".match(/([a-z]+)(\d+)/)[2],
                /(a)|(b)/.exec("b")[1] === undefined,
                /\bword\b/.test("a word here"),
                RegExp("^b$", "m").test("a\nb"),
            ].join(",");
            "#,
        )
        .expect("regexp groups");
    assert_eq!(
        result.format(&vm.heap),
        "aa,bb,foobarbar,true,true,false,aaa,aaaa,aa,a,,true,true,false,true,123,true,true,true"
    );
}

#[test]
fn regexp_lookahead_and_lookbehind() {
    // ECMA-262 §22.2.2.6.3/§22.2.2.6.4: lookahead and lookbehind assertions
    // are zero-width; captures inside a positive assertion persist.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /a(?=b)/.test("ab"),
                /a(?=c)/.test("ab"),
                /a(?!b)/.test("ac"),
                /a(?!b)/.test("ab"),
                /(?<=a)b/.test("ab"),
                /(?<=a)b/.test("cb"),
                /(?<!a)b/.test("cb"),
                /(?<!a)b/.test("ab"),
                /(?=(a+))\1/.test("aaaa"),
                /(?=(a+))\1/.exec("aaaa")[1],
                /(?<=a+)b/.exec("aaab")[0],
                /x(?<=x)/.test("x"),
                /(?=a)a/.test("a"),
                /(?<=ab)c/.test("abc"),
                /(?<name>\d+)-(?<name2>\d+)/.test("12-34"),
            ].join(",");
            "#,
        )
        .expect("regexp lookaround");
    assert_eq!(
        result.format(&vm.heap),
        "true,false,true,false,true,false,true,false,true,aaaa,b,true,true,true,true"
    );
}

#[test]
fn regexp_named_groups_expose_groups_object() {
    // ECMA-262 §22.2.7.1: exec/String.match results carry a `groups`
    // object (null-prototyped) with named captures, or `undefined` when
    // the pattern has no named groups.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /(?<y>\d{4})-(?<m>\d{2})/.exec("2026-12").groups.y,
                /(?<y>\d{4})-(?<m>\d{2})/.exec("2026-12").groups.m,
                /(\d+)/.exec("42").groups === undefined,
                "2026-12".match(/(?<y>\d{4})-(?<m>\d{2})/).groups.m,
                /(?<x>a)|(?<x>b)/.exec("b").groups.x,
                /(?<word>\w+)/.exec("hello").groups.word,
                Object.getPrototypeOf(/(?<y>\d{4})/.exec("2026").groups) === null,
            ].join(",");
            "#,
        )
        .expect("regexp named groups");
    assert_eq!(result.format(&vm.heap), "2026,12,true,12,b,hello,true");
}

#[test]
fn regexp_class_escapes_expand() {
    // ECMA-262 §22.2.2.5.2.1 (ClassRanges): \d \w \s and negations expand
    // inside [...] as set unions; \n etc. are literal escapes there too.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /[\d]+/.exec("ab12cd")[0],
                /[\D]+/.exec("12ab34")[0],
                /[\w-]+/.exec("!!a-b_1!!")[0],
                /[\W]+/.exec("ab!!cd")[0],
                /[\s]+/.test("a b"),
                /[\S]+/.exec("  ab ")[0],
                /[^\d]+/.exec("12ab")[0],
                /[a\d]+/.exec("xa1b")[0],
                /[\n]/.test("\n"),
                /[\]]/.test("]"),
                /[\b]/.test("\b"),
            ].join(",");
            "#,
        )
        .expect("regexp class escapes");
    assert_eq!(
        result.format(&vm.heap),
        "12,ab,a-b_1,!!,true,ab,ab,a1,true,true,true"
    );
}

#[test]
fn regexp_last_index_global_and_sticky() {
    // ECMA-262 §22.2.7.2/§22.2.7.3: with `g` or `y`, exec/test start at
    // lastIndex (sticky anchors there), advance it to the match end on
    // success and reset it to 0 on failure; without either flag the
    // property is ignored and left untouched.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            var out = [];
            out.push(RegExp("a").lastIndex);
            var re = /a/g;
            out.push(re.exec("aaba")[0]);
            out.push(re.lastIndex);
            out.push(re.exec("aaba")[0]);
            out.push(re.lastIndex);
            out.push(re.exec("aaba")[0]);
            out.push(re.lastIndex);
            out.push(re.exec("aaba") === null);
            out.push(re.lastIndex);
            var ys = /a*/y;
            out.push(ys.exec("aaa")[0]);
            out.push(ys.lastIndex);
            out.push(ys.exec("aaa")[0]);
            out.push(ys.lastIndex);
            var st = /a/y;
            st.lastIndex = 1;
            out.push(st.exec("ba")[0]);
            out.push(st.lastIndex);
            var st2 = /b/y;
            st2.lastIndex = 2;
            out.push(st2.exec("caa") === null);
            out.push(st2.lastIndex);
            var ng = /a/;
            ng.lastIndex = 2;
            out.push(ng.exec("aaa")[0]);
            out.push(ng.lastIndex);
            var gt = /a/g;
            out.push(gt.test("ba"));
            out.push(gt.lastIndex);
            var rst = /z/g;
            rst.lastIndex = 5;
            out.push(rst.exec("abc") === null);
            out.push(rst.lastIndex);
            var ln = /a/g;
            ln.lastIndex = -3;
            out.push(ln.exec("ba")[0]);
            out.push(ln.lastIndex);
            out.join(",");
            "#,
        )
        .expect("regexp lastIndex");
    assert_eq!(
        result.format(&vm.heap),
        "0,a,1,a,2,a,4,true,0,aaa,3,,3,a,2,true,0,a,2,true,2,true,0,a,2"
    );
}

#[test]
fn regexp_quantified_assertions() {
    // ECMA-262 §22.2.2.5.2.2: quantifiers apply to assertions too —
    // `^*` is optional, `^+` still requires the assertion once, lazy
    // repetitions prefer zero iterations (and skip their captures).
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /^*a/.test("a"),
                /^a/.test("ba"),
                /^+a/.test("a"),
                /^+a/.test("ba"),
                /a$?/.test("ab"),
                /a$/.test("ab"),
                /\b?word\b/.test("a word"),
                /(?=a)*a/.test("a"),
                /(?=a)+a/.test("a"),
                /(?=a)+a/.test("b"),
                /(?=(a))*\1/.exec("a")[1],
                /(?=(a))*?\1/.exec("a")[1] === undefined,
                /(?=b){0}x/.test("x"),
                /(?<!a)b$+/.test("cb"),
            ].join(",");
            "#,
        )
        .expect("regexp quantified assertions");
    assert_eq!(
        result.format(&vm.heap),
        "true,false,true,false,true,false,true,true,true,false,a,true,true,true"
    );
}

#[test]
fn regexp_lookbehind_reversed_captures() {
    // ECMA-262 §22.2.2.6.2: lookbehind evaluates right-to-left, so a
    // quantified group's capture is its leftmost iteration and
    // alternation branches are tried in reverse order.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /(?<=(a|b)+)c/.exec("abc")[1],
                /(?<=(a|ab))c/.exec("abc")[1],
                /(?<=(a+))b/.exec("aaab")[1],
                /(?<=a+)b/.exec("aaab")[0],
                /(?<=(a)(b))c/.exec("abc")[1],
                /(?<=(a)(b))c/.exec("abc")[2],
                /(?<=(a|b)*)c/.exec("abc")[1],
                /(?<!a)b/.test("cb"),
                /(?<=a)b/.test("ab"),
                /(?<=(a|b)+)c/.test("abc"),
            ].join(",");
            "#,
        )
        .expect("regexp lookbehind reversed");
    assert_eq!(result.format(&vm.heap), "a,ab,aaa,b,a,b,a,true,true,true");
}

#[test]
fn regexp_lookbehind_reversed_backref() {
    // ECMA-262 §22.2.2.6.4 reversed AtomEscape: a backreference inside a
    // lookbehind matches the capture read backwards, so the segment
    // ending at the current position must equal reverse(capture).
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /(?<=\1(ab))x/.test("baabx"),
                /(?<=\1(ab))x/.test("ababx"),
                /(?<=(ab)\1)c/.exec("ababc")[1],
                /(?<=(ab)\1)c/.test("ababc"),
                /(?<=\1(ab))x/.exec("baabx")[1],
                /(?<=(\w)\1)x/.test("aax"),
                /(?<=\1(AB))x/i.test("baabx"),
            ].join(",");
            "#,
        )
        .expect("regexp lookbehind backref");
    assert_eq!(result.format(&vm.heap), "true,false,ab,true,ab,true,true");
}
