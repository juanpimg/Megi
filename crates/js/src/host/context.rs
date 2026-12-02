use super::*;

use boa_engine::{Context, JsError as BoaError, JsNativeError, JsResult};

pub(crate) type ContextHost = Rc<RefCell<Host>>;

pub(crate) fn missing_host() -> BoaError {
    JsNativeError::error()
        .with_message("no JavaScript host installed in this context")
        .into()
}

pub(crate) fn install_host(context: &mut Context, host: ContextHost) {
    context.insert_data(host);
}

pub(crate) fn host_cell(context: &mut Context) -> JsResult<RefMut<'_, Host>> {
    let cell = context
        .host_defined_mut()
        .get_mut::<ContextHost>()
        .ok_or_else(missing_host)?;
    cell.try_borrow_mut().map_err(|error| {
        JsNativeError::error()
            .with_message(format!("JavaScript host is already borrowed: {error}"))
            .into()
    })
}

pub(crate) fn host_ref(context: &Context) -> JsResult<Ref<'_, Host>> {
    let cell = context.get_data::<ContextHost>().ok_or_else(missing_host)?;
    cell.try_borrow().map_err(|error| {
        JsNativeError::error()
            .with_message(format!(
                "JavaScript host is already mutably borrowed: {error}"
            ))
            .into()
    })
}
