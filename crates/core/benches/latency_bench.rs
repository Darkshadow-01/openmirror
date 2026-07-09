use criterion::{criterion_group, criterion_main, Criterion};
use openmirror_core::perf::latency::LatencyProfiler;

fn bench_latency_profiler(c: &mut Criterion) {
    c.bench_function("mark_stages", |b| {
        let mut profiler = LatencyProfiler::new();
        b.iter(|| {
            profiler.mark_capture();
            profiler.mark_encode();
            profiler.mark_transport();
            profiler.mark_decrypt();
            profiler.mark_decode();
            profiler.mark_render();
        });
    });
}

fn bench_latency_measurement(c: &mut Criterion) {
    c.bench_function("full_measurement", |b| {
        let mut profiler = LatencyProfiler::new();
        b.iter(|| {
            profiler.mark_capture();
            std::thread::sleep(std::time::Duration::from_micros(10));
            profiler.mark_encode();
            std::thread::sleep(std::time::Duration::from_micros(10));
            profiler.mark_transport();
            std::thread::sleep(std::time::Duration::from_micros(10));
            profiler.mark_decrypt();
            std::thread::sleep(std::time::Duration::from_micros(10));
            profiler.mark_decode();
            std::thread::sleep(std::time::Duration::from_micros(10));
            profiler.mark_render();
        });
    });
}

criterion_group!(benches, bench_latency_profiler, bench_latency_measurement);
criterion_main!(benches);
