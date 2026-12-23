# SigmaOS-ab-boot Component Wiki

A/B bootloader slot management with try-boot and auto-rollback.

## Overview

SigmaOS-ab-boot is a SigmaOS component. **Kind:** boot · **Category:** sigmaos

**Provides:** `ab-boot`

**Depends on:** (none)

**License:** GPL-3.0-or-later · **Maturity:** Stable

**Test evidence:** Unit tests passing

## Engineering principles

SigmaOS components follow fleet-wide rules: single responsibility,
fail-fast errors, secure defaults, SOLID/GRASP, DRY/KISS/YAGNI,
AAA + FIRST testing, SigmaOS identity only, GPL-3.0-or-later, and
`#![forbid(unsafe_code)]` outside kernel/driver modules.

## Development & verification

Run the build/test/lint gates before committing:

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

See `AGENTS.md` and `COMPONENT.toml` for the full contract and agent rules.

## Roadmap

**Next milestone:** Integration with system profile

## Debian-Track Readiness (Debian/Mint-style stability)

`sigmaos-ab-boot` manages A/B boot slots used by Debian-track installed systems:

- [ ] Signed `.deb` publish into `trixie-sigmaos` via `SigmaOS-pkgs-deb/scripts/publish-deb.sh` (maintainer GPG key `SIGMAOS_DEB_SIGN_KEY` from CI secrets).
- [ ] Repo served over HTTPS at `SIGMAOS_DEB_REPO_URL`; referenced when building the Debian live image.
- [ ] Installed-system verification on clean trixie: `apt install sigmaos-ab-boot`; `piuparts` install/upgrade and `autopkgtest` smoke green in CI.
- [ ] ab-boot works with Debian's signed shim/grub/kernel Secure Boot chain (no custom kernel re-signing).

## Maintenance & R&D (Debian-like stability)

- Track Debian `grub`/`shim`/`systemd-boot` stable releases and backport safe A/B slot semantics compatible with SigmaOS identity.
- Maintain a compatibility matrix: every ab-boot command vs. Debian boot-loader reference behavior, with exit-code fidelity notes.
- Regression watch: run ab-boot tests on every Debian point release in CI; record results in `wiki/Regression-matrix.md`.
- Research: reproducible boot-slot metadata for deterministic A/B deployments.

## See Also

- [Home](Home.md)
- [SigmaOS connector](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet registry and hub

---

*This page summarizes registry metadata; implementation details are established from the component repository's source, CI, and release evidence.*
