# Frequently asked questions

## What is leanpdf?

Leanpdf is a Rust library and toolset for working with PDF files, with examples, benchmarks, fuzz targets, a server component, and Python packaging metadata in `pyproject.toml`.

## How do I try it?

Start with the README and the programs under `examples/`. Build from the repository root with Cargo so the workspace and lockfile are used as intended.

## Which Rust version do I need?

Use a current stable Rust toolchain unless the README or `Cargo.toml` states a minimum version. Check `rustc --version` and `cargo --version` before reporting a build failure.

## Can I use leanpdf from Python?

The repository includes `pyproject.toml` for Python packaging. Follow the README for the supported Python entry points and check the examples before assuming a Rust API is exposed to Python.

## Can I run it as a service?

There is a `server/` component and a `Dockerfile` at the root. Follow the server documentation for configuration, and do not expose an unsecured local service to a public network.

## Why does a PDF fail to open or parse?

The file may be encrypted, damaged, or use a feature leanpdf does not support yet. Test with a small known good PDF, note whether the file opens in another reader, and keep a minimal sample that reproduces the problem if you can share one.

## How do I report a bug?

Open an issue with your operating system, Rust version, leanpdf version or commit, the command or code you ran, expected behaviour, actual behaviour, and the full error text. Remove private content from any sample PDF.

## How do I contribute?

Read `CONTRIBUTING.md` and `ARCHITECTURE.md` first. Add tests for behaviour changes and run the relevant Cargo tests before opening a pull request.
