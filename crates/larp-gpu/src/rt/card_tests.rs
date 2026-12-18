//! Builds, traces and compactions on a real card, with no title: `cargo test -p larp-gpu --lib --
//! --ignored --test-threads=1 rt::card_tests`. `LARP_D3D12_DEBUG=1` fails them on the debug
//! layer's errors too, where Windows has it. The trace's shader is compiled by the Windows SDK's
//! `dxc.exe`.

use super::*;

/// Triangles on a side of a bottom level's square, and bottom levels.
const SIDE: u32 = 48;
const LEVELS: u64 = 12;
const RAYS: u32 = 256;

const TRACE: &str = r#"
RaytracingAccelerationStructure scene : register(t0);
RWByteAddressBuffer outb : register(u0);
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    RayDesc r;
    r.Origin = float3((id.xy + 0.37) / 256.0 * float2(4.0, 3.0), 10.0);
    r.Direction = float3(0, 0, -1);
    r.TMin = 0;
    r.TMax = 100;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(scene, 0, 0xFF, r);
    q.Proceed();
    uint4 hit = uint4(0xFFFFFFFF, 0, 0, 0);
    if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT)
        hit = uint4(q.CommittedInstanceIndex(), q.CommittedPrimitiveIndex(), asuint(q.CommittedRayT()), asuint(q.CommittedTriangleBarycentrics().x));
    outb.Store4(16 * (id.y * 256 + id.x), hit);
}
"#;

/// [`TRACE`]'s pass; `None` where there is no `dxc.exe`.
fn trace_pass(device: &ID3D12Device) -> Option<Pass> {
    let kits = std::path::Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let dxc = std::fs::read_dir(kits)
        .ok()?
        .filter_map(|d| Some(d.ok()?.path().join(r"x64\dxc.exe")))
        .filter(|p| p.exists())
        .max()?;
    let dir = std::env::temp_dir().join(format!("larp-rt-card-tests-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let (source, object) = (dir.join("trace.hlsl"), dir.join("trace.dxil"));
    std::fs::write(&source, TRACE).ok()?;
    let ran = std::process::Command::new(dxc).args(["-T", "cs_6_5", "-E", "main", "-Fo"]).arg(&object).arg(&source).output();
    let code = std::fs::read(&object);
    let _ = std::fs::remove_dir_all(&dir);
    let code = code.unwrap_or_else(|e| panic!("dxc made nothing ({e}): {ran:?}"));
    let params = [
        crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
        crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
    ];
    let root = crate::host::root_signature_from_params(device, &params).ok()?;
    // SAFETY: the code's own bytes; the root signature outlives the call.
    let pso = unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        })
    };
    Some(Pass { root, pso: pso.expect("the trace's pipeline") })
}

/// The debug layer's errors so far (none without it).
fn errors(device: &ID3D12Device) -> Vec<String> {
    let Ok(queue) = device.cast::<ID3D12InfoQueue>() else {
        eprintln!("(no debug layer)");
        return Vec::new();
    };
    let mut found = Vec::new();
    // SAFETY: the queue's messages, each read into a buffer of the length it gives.
    unsafe {
        for i in 0..queue.GetNumStoredMessages() {
            let mut len = 0;
            let _ = queue.GetMessage(i, None, &mut len);
            let mut bytes = vec![0u64; len.div_ceil(8)];
            let message = bytes.as_mut_ptr().cast::<D3D12_MESSAGE>();
            if queue.GetMessage(i, Some(message), &mut len).is_ok()
                && matches!((*message).Severity, D3D12_MESSAGE_SEVERITY_ERROR | D3D12_MESSAGE_SEVERITY_CORRUPTION)
            {
                found.push(std::ffi::CStr::from_ptr((*message).pDescription.cast()).to_string_lossy().into_owned());
            }
        }
    }
    found
}

fn job_of(dest: u64, top: bool, count: u32, flags: u32) -> Job {
    Job {
        dest,
        top,
        flags,
        count,
        geometries: Vec::new(),
        omm_geoms: Vec::new(),
        decodes: Vec::new(),
        positions: Vec::new(),
        transforms: Vec::new(),
        instances: None,
        array: None,
        info: Default::default(),
        block: None,
        span: None,
        scratch: None,
        posts: Vec::new(),
        #[cfg(feature = "diagnostics")]
        described: Vec::new(),
        #[cfg(feature = "diagnostics")]
        sources: vec![Default::default()],
    }
}

/// Names of streamed memory, 3 MiB apart (so in several buckets of the table).
fn name_of(i: u64) -> u64 {
    0x2_0000_0000 + i * (3 << 20)
}
const TOP: u64 = 0x3_0000_0000;

/// What lies at `name`: (card address, size, compactable).
fn at(name: u64) -> (u64, u64, bool) {
    map_read().as_ref().and_then(|m| m.get(&name)).map(|s| (s.gpu, s.size, s.compactable)).expect("mapped")
}

#[test]
#[ignore = "requires a D3D12 device with ray-tracing tier 1.1"]
fn static_structures_trace_the_same_once_compacted() {
    let host = host().expect("a device");
    let Some(ready) = make_ready() else {
        eprintln!("skipped: no host ray tracing here");
        return;
    };
    let Some(trace) = trace_pass(&host.device) else {
        eprintln!("skipped: no dxc.exe");
        return;
    };
    let pool = crate::hostmem::Pool::RayTracing;
    // A bumpy square a level, each its own.
    let (vertices, indices) = ((SIDE + 1) * (SIDE + 1), SIDE * SIDE * 6);
    let (vb_len, ib_len) = (u64::from(vertices) * 12, u64::from(indices) * 4);
    let (inputs, data) = host.upload_buffer(pool, (vb_len + ib_len) * LEVELS).unwrap();
    // SAFETY: a live buffer, mapped whole; the writes stay in it.
    let inputs_gpu = unsafe { inputs.GetGPUVirtualAddress() };
    let mut jobs = Vec::new();
    for level in 0..LEVELS {
        let start = level * (vb_len + ib_len);
        let positions = (0..vertices).flat_map(|v| {
            let (x, y) = (v % (SIDE + 1), v / (SIDE + 1));
            let z = ((x * 7 + y * 13 + level as u32 * 5) % 11) as f32 * 0.03;
            [x as f32 / SIDE as f32, y as f32 / SIDE as f32, z]
        });
        let corners = (0..SIDE * SIDE).flat_map(|q| {
            let a = q / SIDE * (SIDE + 1) + q % SIDE;
            [a, a + 1, a + SIDE + 1, a + 1, a + SIDE + 2, a + SIDE + 1]
        });
        // SAFETY: as above.
        unsafe {
            let at = data.add(start as usize);
            positions.enumerate().for_each(|(i, p)| at.cast::<f32>().add(i).write(p));
            corners.enumerate().for_each(|(i, c)| at.add(vb_len as usize).cast::<u32>().add(i).write(c));
        }
        let mut job = job_of(name_of(level), false, 1, ALLOW_COMPACTION | 0x4);
        job.geometries.push(D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: 0,
                    IndexFormat: DXGI_FORMAT_R32_UINT,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: indices,
                    VertexCount: vertices,
                    IndexBuffer: inputs_gpu + start + vb_len,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                        StartAddress: inputs_gpu + start,
                        StrideInBytes: 12,
                    },
                },
            },
        });
        size_job(&ready, &mut job);
        jobs.push(job);
    }
    let (instances, data) = host.upload_buffer(pool, LEVELS * 64).unwrap();
    for i in 0..LEVELS {
        let d = D3D12_RAYTRACING_INSTANCE_DESC {
            Transform: [1.0, 0.0, 0.0, (i % 4) as f32, 0.0, 1.0, 0.0, (i / 4) as f32, 0.0, 0.0, 1.0, 0.0],
            _bitfield1: 0xFF00_0000 | i as u32,
            _bitfield2: 0,
            AccelerationStructure: name_of(i),
        };
        // SAFETY: as above.
        unsafe { data.cast::<D3D12_RAYTRACING_INSTANCE_DESC>().add(i as usize).write_unaligned(d) };
    }
    // SAFETY: a live buffer.
    let instances_gpu = unsafe { instances.GetGPUVirtualAddress() };
    let mut state = Box::<crate::draw::State>::default();
    // One list that builds the top level and traces it: the hits.
    let traced = |state: &mut crate::draw::State| -> Vec<u32> {
        let len = u64::from(RAYS * RAYS) * 16;
        let (out, data) = host.shared_buffer(pool, len).unwrap();
        let list = host.new_list().unwrap();
        let mut job = job_of(TOP, true, LEVELS as u32, 0x4);
        job.instances = Some((instances_gpu, (instances_gpu & 15) as u32));
        size_job(&ready, &mut job);
        assert!(record_jobs(&ready, &list, state, vec![job], false));
        trace.bind(&list);
        // SAFETY: an open list, live buffers it holds.
        unsafe {
            list.list.SetComputeRootShaderResourceView(0, at(TOP).0);
            list.list.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
            list.list.Dispatch(RAYS / 8, RAYS / 8, 1);
        }
        list.keep(&out);
        list.close();
        host.execute(&[&list]);
        list.release();
        // SAFETY: the mapping of that many bytes, written by a list that has run.
        unsafe { std::slice::from_raw_parts(data.cast::<u32>(), len as usize / 4) }.to_vec()
    };

    // The bottom levels, in two calls with nothing between them.
    let list = host.new_list().unwrap();
    let apart = BUILDS_APART.load(Ordering::Relaxed);
    let second = jobs.split_off(LEVELS as usize / 2);
    for call in [jobs.clone(), second.clone()] {
        assert!(record_jobs(&ready, &list, &mut state, call, true));
    }
    let waits_dropped = BUILDS_APART.load(Ordering::Relaxed) - apart;
    // (the sizes' own barriers come between without the lean ones, and nothing is held back
    // where barriers are not folded)
    let held = std::env::var_os("LARP_DEDUP_BARRIERS").is_none_or(|v| v != "0");
    assert_eq!(waits_dropped, u64::from(crate::perf_flags::rt_parallel_blas() && lean_barriers() && held));
    list.close();
    host.execute(&[&list]);
    list.release();
    let built: Vec<(u64, u64, bool)> = (0..LEVELS).map(|i| at(name_of(i))).collect();
    assert!(built.iter().all(|b| b.2));
    let ready_for_tests = compact::waiting_for_tests();
    assert_eq!(ready_for_tests, (if compact::enabled() { LEVELS as usize } else { 0 }, 0));

    // Traced as they were built; the same list records the copies.
    let before = traced(&mut state);
    let hits = before.chunks(4).filter(|h| h[0] != u32::MAX).count();
    assert!(hits > (RAYS * RAYS) as usize * 9 / 10, "{hits} hits");
    let levels: std::collections::BTreeSet<u32> = before.chunks(4).map(|h| h[0]).filter(|&i| i != u32::MAX).collect();
    assert_eq!(levels.len(), LEVELS as usize, "every bottom level is hit");
    assert_eq!((0..LEVELS).map(|i| at(name_of(i))).collect::<Vec<_>>(), built, "nothing names a copy not yet placed");

    // The copies placed, then traced.
    compact::waiting_for_tests();
    let after = traced(&mut state);
    assert!(before == after, "the compacted structures trace the same");
    let now: Vec<(u64, u64, bool)> = (0..LEVELS).map(|i| at(name_of(i))).collect();
    if compact::enabled() {
        for (b, n) in built.iter().zip(&now) {
            assert!(n.0 != b.0 && n.1 < b.1 && !n.2, "{b:x?} to {n:x?}");
        }
        eprintln!(
            "compacted {} KiB to {} KiB",
            built.iter().map(|b| b.1).sum::<u64>() >> 10,
            now.iter().map(|n| n.1).sum::<u64>() >> 10
        );
    } else {
        assert_eq!(now, built);
    }

    // Built again at the same names (a compacted one is too small to build into: a new range the
    // first time, in place from then on, and not compacted again).
    let mut places = Vec::new();
    for round in 0..6 {
        let list = host.new_list().unwrap();
        let mut again = if round % 2 == 0 { second.clone() } else { second[..3].to_vec() };
        again.iter_mut().for_each(|j| j.info = Default::default());
        again.iter_mut().for_each(|j| size_job(&ready, j));
        assert!(record_jobs(&ready, &list, &mut state, again, true));
        list.close();
        host.execute(&[&list]);
        list.release();
        compact::waiting_for_tests();
        assert!(traced(&mut state) == before, "round {round}");
        let i = LEVELS / 2;
        places.push(at(name_of(i)));
        assert_eq!(places[0], places[round], "in place from the first rebuild on");
        assert!(places[0].1 >= built[i as usize].1 && places[0].2);
    }
    // Ended and built anew: compacted again.
    let i = LEVELS / 2;
    end_at(name_of(i));
    let list = host.new_list().unwrap();
    assert!(record_jobs(&ready, &list, &mut state, vec![second[0].clone()], true));
    list.close();
    host.execute(&[&list]);
    list.release();
    for _ in 0..2 {
        compact::waiting_for_tests();
        assert!(traced(&mut state) == before);
    }
    assert_eq!(at(name_of(i)).2, !compact::enabled());
    let found = errors(&host.device);
    assert!(found.is_empty(), "the debug layer: {found:#?}");
    // SAFETY: a plain query.
    unsafe { host.device.GetDeviceRemovedReason() }.expect("the device stands");
    for i in 0..LEVELS {
        end_at(name_of(i));
    }
    end_at(TOP);
    drop((inputs, instances));
}
