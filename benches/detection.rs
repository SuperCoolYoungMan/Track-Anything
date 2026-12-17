use criterion::{Criterion, criterion_group, criterion_main};
use track_anything::TrackingService;

fn bench_detection(c: &mut Criterion) {
    let service = TrackingService::new(Default::default()).unwrap();
    let numbers = [
        "1234567890",
        "1234567890123",
        "1Z12345E0205271688",
        "EE123456789KR",
        "LP123456789CN",
    ];
    c.bench_function("detect_carriers", |b| {
        b.iter(|| {
            for number in numbers {
                std::hint::black_box(service.detect(number));
            }
        })
    });
}

criterion_group!(benches, bench_detection);
criterion_main!(benches);
