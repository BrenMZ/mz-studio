# Contributing

Use synthetic fixtures and small, reproducible changes. Document exact expected behavior, boundaries and known limitations.

Before opening a pull request, run `cargo fmt --check`, `cargo test --locked`, and `cargo clippy --all-targets -- -D warnings`. Avoid introducing external dependencies or services without a clear rationale.

Do not include personal data, proprietary media, credentials or client projects. For changes to timing, add a numerical regression test. For changes to cache behavior, test stale revisions, limits and invalid inputs.

Contributions submitted to this repository are intended to be licensed under MIT. Only submit material you have permission to license.
