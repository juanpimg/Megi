//! M10#1 TDD tests for WebGPU gated behind `ExecutionProfile::Performance`.

#![cfg(feature = "js")]

use megi_js::runtime::JsRuntime;

#[test]
fn deterministic_profile_degrades_webgpu_adapter_to_null() {
    let mut rt = JsRuntime::new().expect("runtime");
    let _ = rt
        .eval(
            "
            var adapterState = 'pending';
            navigator.gpu.requestAdapter().then(function(a) {
                adapterState = (a === null) ? 'null' : 'adapter';
            });
            ",
            "webgpu_det.js",
        )
        .expect("eval webgpu deterministic");
    let _ = rt.run_microtasks();
    assert_eq!(rt.eval("adapterState", "read.js").unwrap(), "null");
    assert_eq!(
        rt.eval("GPUBufferUsage.STORAGE === 128", "usage.js")
            .unwrap(),
        "true"
    );
}

#[test]
fn performance_profile_executes_wgsl_compute_shader_end_to_end() {
    let mut rt = JsRuntime::new().expect("runtime");
    rt.set_performance_profile(true);

    let _ = rt
        .eval(
            "
            var gpuResult = '';
            navigator.gpu.requestAdapter().then(function(adapter) {
                if (!adapter) { gpuResult = 'no-adapter'; return; }
                return adapter.requestDevice();
            }).then(function(device) {
                if (!device) return;
                var input = new Uint32Array([1, 2, 3, 4]);
                var inBuf = device.createBuffer({
                    size: input.byteLength,
                    usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST
                });
                var outBuf = device.createBuffer({
                    size: input.byteLength,
                    usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC
                });
                var readBuf = device.createBuffer({
                    size: input.byteLength,
                    usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST
                });
                device.queue.writeBuffer(inBuf, 0, input);

                var module = device.createShaderModule({
                    code: '@group(0) @binding(0) var<storage, read> in_buf: array<u32>;\\n' +
                          '@group(0) @binding(1) var<storage, read_write> out_buf: array<u32>;\\n' +
                          '@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3<u32>) {\\n' +
                          '  out_buf[id.x] = in_buf[id.x] * 2u + 1u;\\n' +
                          '}'
                });
                var pipeline = device.createComputePipeline({
                    layout: 'auto',
                    compute: { module: module, entryPoint: 'main' }
                });
                var bindGroup = device.createBindGroup({
                    layout: pipeline.getBindGroupLayout(0),
                    entries: [
                        { binding: 0, resource: { buffer: inBuf } },
                        { binding: 1, resource: { buffer: outBuf } }
                    ]
                });
                var encoder = device.createCommandEncoder();
                var pass = encoder.beginComputePass();
                pass.setPipeline(pipeline);
                pass.setBindGroup(0, bindGroup);
                pass.dispatchWorkgroups(4);
                pass.end();
                encoder.copyBufferToBuffer(outBuf, 0, readBuf, 0, input.byteLength);
                device.queue.submit([encoder.finish()]);

                return readBuf.mapAsync(GPUMapMode.READ).then(function() {
                    var view = new Uint32Array(readBuf.getMappedRange());
                    gpuResult = [view[0], view[1], view[2], view[3]].join(',');
                    readBuf.unmap();
                });
            });
            ",
            "webgpu_compute.js",
        )
        .expect("eval webgpu compute");

    for _ in 0..8 {
        let _ = rt.run_microtasks();
    }
    assert_eq!(rt.eval("gpuResult", "read.js").unwrap(), "3,5,7,9");
}
