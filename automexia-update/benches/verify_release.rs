//! Cost of accepting one published release: signature, checksum list, manifest
//! and file digests. It runs once per update check, away from the terminal.

use std::hint::black_box;

use automexia_update::{
    newest_update, verify_release, Channel, SignedRelease, Version, RELEASE_KEYS,
};
use criterion::{criterion_group, criterion_main, Criterion};

const SIGNED: [&str; 3] = automexia_update::discovery::SIGNED_FILES;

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

fn listing_benchmark(criterion: &mut Criterion) {
    let assets: Vec<_> = (0..16)
        .map(|index| format!(r#"{{"name":"asset-{index}","state":"uploaded"}}"#))
        .chain(SIGNED.map(|name| format!(r#"{{"name":"{name}","state":"uploaded"}}"#)))
        .collect();
    let releases: Vec<_> = (1..=10)
        .map(|patch| {
            format!(
                r#"{{"tag_name":"v0.0.{patch}-alpha","draft":false,"assets":[{}]}}"#,
                assets.join(",")
            )
        })
        .collect();
    let listing = format!("[{}]", releases.join(","));
    let installed = Version::parse("0.0.1-alpha").expect("a fixed version");
    criterion.bench_function("newest_update_of_ten_releases", |bencher| {
        bencher.iter(|| {
            newest_update(black_box(listing.as_bytes()), installed, Channel::Alpha)
        });
    });
}

criterion_group!(benches, verification_benchmark, listing_benchmark);
criterion_main!(benches);
