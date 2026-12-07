//! The ES module API also exists (as `FeatureDisabled`) in the no-default-features stub.

// `native-vm` provides the real JsRuntime, so the stub only exists when neither
// JavaScript backend is compiled in.
#[cfg(not(any(feature = "js", feature = "native-vm")))]
#[test]
fn module_api_is_disabled_without_the_js_feature() {
    use megi_js::JsError;
    use megi_js::runtime::Budget;
    let mut runtime = megi_js::JsRuntime;
    let error = runtime
        .eval_module("export const x = 1;", "main", "mem://main", &Budget)
        .expect_err("feature disabled");
    assert!(matches!(error, JsError::FeatureDisabled), "{error:?}");
}

#[cfg(feature = "js")]
#[test]
fn module_api_feature_enabled_placeholder() {
    assert!(megi_js::JsRuntime::new().is_ok());
}
