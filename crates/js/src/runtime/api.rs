use super::*;
use crate::runtime::service_worker::SwNavigationResponse;

impl JsRuntime {
    pub fn service_worker_navigation(&mut self, url: &str) -> Option<SwNavigationResponse> {
        crate::runtime::service_worker::try_navigation(&mut self.context, url)
    }
}

mod core;
mod runtime_impl;

#[cfg(test)]
mod context_bridge_migration_tests {
    use super::*;

    #[test]
    pub(crate) fn binding_reads_host_from_context() {
        let mut runtime = JsRuntime::new().unwrap();
        runtime.set_title("from-context");
        let value = document_title_get(&JsValue::undefined(), &[], &mut runtime.context).unwrap();
        let text = value
            .to_string(&mut runtime.context)
            .unwrap()
            .to_std_string_escaped();
        assert_eq!(text, "from-context");
    }

    #[test]
    pub(crate) fn context_host_borrow_is_released_when_closure_returns() {
        let mut runtime = JsRuntime::new().unwrap();
        let before = with_context_host(&mut runtime.context, |host| host.title.clone()).unwrap();
        let after = with_context_host(&mut runtime.context, |host| {
            host.title = "second-borrow".into();
            host.title.clone()
        })
        .unwrap();
        assert_eq!(before, "");
        assert_eq!(after, "second-borrow");
    }
}
