use megi_js::JsRuntime;

#[test]
fn in_operator_checks_inherited_and_own_properties() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"var proto = { inherited: 1 };
               var object = Object.create(proto);
               object.kind = 'file';
               [
                   'kind' in object,
                   'inherited' in object,
                   'missing' in object,
                   'kind' in object ? 'yes' : 'no'
               ].join('|')"#,
            "in_operator.js",
        )
        .expect("in operator");
    assert_eq!(value, "true|true|false|yes");
}

#[test]
fn in_operator_works_without_spaces_around_the_keyword() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"var i = { kind: 'file' };
               "kind"in i ? 'yes' : 'no'"#,
            "in_operator_compact.js",
        )
        .expect("compact in operator");
    assert_eq!(value, "yes");
}

#[test]
fn dependency_assignment_with_conditional_expression_keeps_array() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"var a = { messageType: [] };
               var t = undefined;
               var n;
               a.dependency = null != (n = null == t ? void 0 : t.map(function (e) { return e.proto.name; })) ? n : [];
               Array.isArray(a.dependency) + ':' + a.dependency.length"#,
            "dependency_assign.js",
        )
        .expect("dependency assignment");
    assert_eq!(value, "true:0");
}

#[test]
fn object_assign_preserves_dependency_from_descriptor_literal() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"var r = { name: 'x', messageType: [] };
               var a = Object.assign(
                   Object.create({ syntax: '', edition: 0 }),
                   Object.assign(
                       Object.assign(
                           { $typeName: 'google.protobuf.FileDescriptorProto', dependency: [], service: [] },
                           r
                       ),
                       { messageType: r.messageType.map(function (x) { return x; }) }
                   )
               );
               Array.isArray(a.dependency) + ':' + a.dependency.length"#,
            "object_assign_dependency.js",
        )
        .expect("object assign dependency");
    assert_eq!(value, "true:0");
}
