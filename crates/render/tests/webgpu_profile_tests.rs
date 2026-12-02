//! End-to-end render test verifying WebGPU availability follows `ExecutionProfile`.

#![cfg(feature = "js")]

use megi_render::{ExecutionProfile, RenderOptions, render_url};

const WEB_GPU_HTML: &str = "data:text/html,<!doctype html><html><body><p id='out'>init</p><script>\
(function(){\
  var el = document.getElementById('out');\
  navigator.gpu.requestAdapter().then(function(adapter){\
    if (!adapter) { el.textContent = 'no-adapter'; return; }\
    return adapter.requestDevice().then(function(dev){\
      var inData = new Uint32Array([10, 20]);\
      var inBuf = dev.createBuffer({ size: 8, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST });\
      var outBuf = dev.createBuffer({ size: 8, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC });\
      var readBuf = dev.createBuffer({ size: 8, usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST });\
      dev.queue.writeBuffer(inBuf, 0, inData);\
      var mod = dev.createShaderModule({\
        code: '@group(0) @binding(0) var<storage, read> src: array<u32>; @group(0) @binding(1) var<storage, read_write> dst: array<u32>; @compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3<u32>) { dst[id.x] = src[id.x] + 5u; }'\
      });\
      var pipe = dev.createComputePipeline({ layout: 'auto', compute: { module: mod, entryPoint: 'main' } });\
      var bg = dev.createBindGroup({ layout: pipe.getBindGroupLayout(0), entries: [{ binding: 0, resource: { buffer: inBuf } }, { binding: 1, resource: { buffer: outBuf } }] });\
      var enc = dev.createCommandEncoder();\
      var pass = enc.beginComputePass();\
      pass.setPipeline(pipe); pass.setBindGroup(0, bg); pass.dispatchWorkgroups(2); pass.end();\
      enc.copyBufferToBuffer(outBuf, 0, readBuf, 0, 8);\
      dev.queue.submit([enc.finish()]);\
      return readBuf.mapAsync(GPUMapMode.READ).then(function(){\
        var arr = new Uint32Array(readBuf.getMappedRange());\
        el.textContent = arr[0] + ',' + arr[1];\
        readBuf.unmap();\
      });\
    });\
  });\
})();\
</script></body></html>";

#[test]
fn render_routes_webgpu_by_execution_profile() {
    let det = RenderOptions {
        execution_profile: ExecutionProfile::Deterministic,
        ..RenderOptions::default()
    };
    let out_det = render_url(WEB_GPU_HTML, &det).expect("deterministic render");
    let p_det = out_det.document.get_element_by_id("out").unwrap();
    assert_eq!(out_det.document.text_content(p_det), "no-adapter");

    let perf = RenderOptions {
        execution_profile: ExecutionProfile::Performance,
        ..RenderOptions::default()
    };
    let out_perf = render_url(WEB_GPU_HTML, &perf).expect("performance render");
    let p_perf = out_perf.document.get_element_by_id("out").unwrap();
    assert_eq!(out_perf.document.text_content(p_perf), "15,25");
}
