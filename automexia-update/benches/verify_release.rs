//! Cost of accepting one published release: signature, checksum list, manifest
//! and file digests. It runs once per update check, away from the terminal.

use std::hint::black_box;

use automexia_update::{verify_release, SignedRelease, RELEASE_KEYS};
use criterion::{criterion_group, criterion_main, Criterion};

fn published() -> SignedRelease<'static> {
    SignedRelease {
        checksums: include_bytes!("../tests/fixtures/v0.0.6-alpha/SHA256SUMS"),
        signature: include_bytes!("../tests/fixtures/v0.0.6-alpha/SHA256SUMS.minisig"),
        manifest: include_bytes!("../tests/fixtures/v0.0.6-alpha/release-manifest.json"),
    }
}

fn verification_benchmark(criterion: &mut Criterion) {
    criterion.bench_function("verify_published_release", |bencher| {
        bencher.iter(|| {
            verify_release(RELEASE_KEYS, black_box(published()))
                .expect("the published fixture verifies")
        });
    });
}

criterion_group!(benches, verification_benchmark);
criterion_main!(benches);
