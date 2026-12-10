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

const WEB_GPU_WRITE_HTML: &str = "data:text/html,<!doctype html><html><body><p id='out'>init</p><script>\
(function(){\
  var el = document.getElementById('out');\
  navigator.gpu.requestAdapter().then(function(adapter){\
    if (!adapter) { el.textContent = 'no-adapter'; return; }\
    return adapter.requestDevice().then(function(dev){\
      var buf = dev.createBuffer({ size: 16, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC | GPUBufferUsage.MAP_WRITE });\
      var data = new Uint32Array([1, 2, 3, 4]);\
      dev.queue.writeBuffer(buf, 4, data, 4, 4);\
      return buf.mapAsync(GPUMapMode.WRITE).then(function(){\
        var arr = new Uint32Array(buf.getMappedRange(4, 4));\
        var before = arr[0];\
        arr[0] = 99;\
        buf.unmap();\
        return buf.mapAsync(GPUMapMode.READ).then(function(){\
          var arr2 = new Uint32Array(buf.getMappedRange(4, 4));\
          el.textContent = before + ',' + arr2[0];\
          buf.unmap();\
        });\
      });\
    });\
  });\
})();\
</script></body></html>";

#[test]
fn webgpu_write_buffer_data_range_and_mapped_copy_back() {
    // GPUQueue.writeBuffer(buffer, offset, data, dataOffset, size) writes
    // only data[dataOffset..dataOffset+size]; writes through a mapped
    // range land in the buffer on unmap().
    let perf = RenderOptions {
        execution_profile: ExecutionProfile::Performance,
        ..RenderOptions::default()
    };
    let out = render_url(WEB_GPU_WRITE_HTML, &perf).expect("performance render");
    let p = out.document.get_element_by_id("out").unwrap();
    assert_eq!(out.document.text_content(p), "2,99");
}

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
