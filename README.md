# Kitcat Installer

A small Windows installer that downloads selected official Kitcat applications from [sagarsharma.in/apps](https://www.sagarsharma.in/apps) and runs their installers in sequence. The public source enables independent review. Official use is free for personal and business purposes.

## How it works

The website encodes the selected app identifiers in the bundle filename. The installer reads those identifiers, downloads the corresponding EXE files over HTTPS from `www.sagarsharma.in/downloads`, writes temporary files, and launches the installers in silent mode. The application requests administrator privileges. The interface shows progress, status and a stop control; stopping does not undo completed installations. Temporary files are removed on a best-effort basis.

The installer requires an internet connection; it is not an offline archiver. The download service and its hosting providers receive normal network request information. The reviewed source contains no dedicated analytics or advertising integration. See the [privacy policy](https://www.sagarsharma.in/privacy).

## Security limitations

The current implementation does not independently verify downloaded installer hashes, Authenticode signatures or signed release metadata before executing them. HTTPS alone is not a substitute for package verification. Temporary-file handling, download size limits, redirect handling, cancellation and elevation need a dedicated security review before wider distribution. Do not represent this version as a verified software supply-chain installer. Do not bypass Windows security warnings.

## Build and release (evaluation or authorized maintenance)

Requires Windows, Rust stable with the MSVC target, Visual Studio C++ Build Tools and Windows SDK. `cargo build --release --locked` builds the executable when the reviewed `Cargo.lock` is present. GitHub Actions currently builds on version tags; do not push a release tag until signing, package verification, version consistency and third-party notice requirements are reviewed. The last published tag is v0.3.2; the supplied Cargo manifest still reports 0.3.0. Resolve that discrepancy as part of the next release, not by changing the existing tag.

## License

Current original source is offered under the [Kitcat Source-Available License 1.0](LICENSE). Independent inspection and local evaluation are permitted; unauthorized production reuse, redistribution and commercialization of newly licensed material require permission. See [LEGACY-LICENSING.md](LEGACY-LICENSING.md) for earlier MIT declarations and [THIRD_PARTY.md](THIRD_PARTY.md) for dependency obligations. This is source-available, not OSI open source.

Report security issues privately to contact@sagarsharma.in.
