# Notice

Glidewise is based on **Freefall** (https://github.com/walidboulanouar/freefall),
Copyright (c) 2026 Freefall contributors, released under the MIT license.
The original license text and copyright line are kept in [LICENSE](LICENSE).

What Glidewise changed:

- Added a native Windows app (`clients/windows-app/`), Windows input, capture and
  launch code (`clients/windows/`), and a Windows installer.
- Renamed the product to Glidewise with a new logo. `scripts/rebrand.py` makes the
  name change, and `scripts/brand_icons.py` draws the logo and icons.
- Removed Freefall's website (`docs/`) and its images, which carry the Freefall brand.

The Python package `freefall` and the Rust crates `freefall-*` keep their upstream
names on purpose: they are internal and keeping them eases merging upstream changes.

"Freefall" and its logo belong to their owners. Glidewise is not affiliated with or
endorsed by the Freefall authors.

The Windows installer also bundles third-party software under its own licenses,
including a standalone CPython build (python-build-standalone, PSF and others),
Microsoft WebView2 (installed separately by Windows), and the Rust and Python
dependencies listed in `clients/**/Cargo.lock` and `pyproject.toml`.
