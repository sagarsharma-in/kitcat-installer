# Third-party components

The current original source is offered under the Kitcat Source-Available License 1.0. Third-party components retain their own licenses. This is an initial inventory, not a completed redistribution compliance audit.

| Component | Purpose | Upstream |
|---|---|---|
| ureq 2 | HTTPS downloads | https://crates.io/crates/ureq |
| windows-sys 0.59 | Win32 bindings | https://crates.io/crates/windows-sys |
| embed-resource 3 | Windows build-time resources | https://crates.io/crates/embed-resource |
| Windows system libraries | Native UI and OS integration | https://learn.microsoft.com/windows/win32/ |

The supplied Windows Cargo metadata summary reports MIT, Apache-2.0, Unicode-3.0, CDLA-Permissive-2.0, ISC, BSD-3-Clause, 0BSD and Zlib expressions, including alternatives and conjunctions. It does not identify the two CDLA packages by name. The local Cargo.lock was not included in the source archive; review and commit it before a new release.

Before distributing a new binary:

1. Run `cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc` and identify the exact reachable dependency versions, including native libraries and the two CDLA-Permissive-2.0 packages.
2. Obtain and retain applicable original license, copyright and NOTICE files from those exact packages. Check any data sets, native libraries and redistributed components separately.
3. Distribute required notices with the release, including with standalone downloads as applicable. Review the actual packaged binary and distribution mechanism; this README alone is not a substitute for required notices.
4. Preserve third-party terms and earlier MIT grants. Do not publish a new release until the review and signature verification work is complete.
