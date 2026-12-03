use megi_js_native::{Budget, Interpreter};

fn console(source: &str) -> Vec<String> {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter
        .eval(source, "promises")
        .expect("promise test must evaluate");
    interpreter.console_output()
}

#[test]
fn promise_then_runs_in_microtask_order() {
    assert_eq!(
        console(
            "Promise.resolve(1).then(function(v){console.log('a'+v); return v+1;}).then(function(v){console.log('b'+v);}); console.log('sync');"
        ),
        vec!["sync", "a1", "b2"]
    );
}

#[test]
fn promise_catch_handles_rejection() {
    assert_eq!(
        console(
            "Promise.reject('bad').then(function(){console.log('no');}).catch(function(e){console.log('caught '+e);});"
        ),
        vec!["caught bad"]
    );
}

#[test]
fn promise_constructor_resolves_asynchronously() {
    assert_eq!(
        console(
            "new Promise(function(resolve){resolve(7);}).then(function(v){console.log(v);}); console.log('start');"
        ),
        vec!["start", "7"]
    );
}
