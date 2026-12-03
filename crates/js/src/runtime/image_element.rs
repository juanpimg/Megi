//! `HTMLImageElement`'s read-only natural size (WHATWG HTML §4.8.4).
//!
//! The rasterizer is the only thing that knows how many pixels a decoded image
//! holds, so the render installs the table on the host after the resource stage
//! and these accessors read it. Until then the dimensions are `0`, which is what
//! a browser reports for an image that has not loaded (the spec says the
//! intrinsic dimensions are unavailable, and every layout library treats `0` as
//! "not yet").

use boa_engine::{Context, JsResult, JsValue, js_string};
use megi_core::NodeId;

use super::node_wrappers::this_node;

/// `naturalWidth` and `naturalHeight`, in intrinsic pixels.
pub(crate) fn install_natural_size(
    context: &mut Context,
    wrapper: &boa_engine::JsObject,
) -> JsResult<()> {
    for (name, get) in [
        ("naturalWidth", natural_width_get as AccessorFn),
        ("naturalHeight", natural_height_get as AccessorFn),
    ] {
        let accessor = crate::runtime::globals::accessor_fn(context, get);
        wrapper.define_property_or_throw(
            js_string!(name),
            boa_engine::property::PropertyDescriptor::builder()
                .get(accessor)
                .enumerable(false)
                .configurable(true)
                .build(),
            context,
        )?;
    }
    Ok(())
}

type AccessorFn = fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>;

fn natural_size(this: &JsValue, context: &mut Context) -> Option<(u32, u32)> {
    let node_id: NodeId = this_node(this, context).ok()?;
    super::with_context_host(context, |host| host.image_sizes.get(&node_id).copied()).flatten()
}

pub(crate) fn natural_width_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(
        natural_size(this, context).map_or(0.0, |(width, _)| f64::from(width)),
    ))
}

pub(crate) fn natural_height_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(
        natural_size(this, context).map_or(0.0, |(_, height)| f64::from(height)),
    ))
}

impl crate::JsRuntime {
    /// Publishes the intrinsic pixel size of each decoded image.
    ///
    /// The rasterizer is the only layer that knows it, so the render calls this once the
    /// resource stage finished; `naturalWidth`/`naturalHeight` read it afterwards.
    pub fn set_image_sizes(
        &mut self,
        sizes: impl IntoIterator<Item = (megi_core::NodeId, (u32, u32))>,
    ) {
        let sizes: std::collections::HashMap<megi_core::NodeId, (u32, u32)> =
            sizes.into_iter().collect();
        crate::runtime::with_context_host(&mut self.context, |host| host.image_sizes = sizes);
    }
}
