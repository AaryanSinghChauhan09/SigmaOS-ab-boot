# Changelog

## Unreleased

### Added

- Add CONTRIBUTING.md (2026-12-02, `f42b76e`)
- Add SECURITY.md (2026-12-02, `d456f18`)
- Add docs directory (2026-12-02, `c7f6964`)
- Add CHANGELOG.md (2026-12-02, `6f120ab`)
- sigma-ab confirm <slot> CLI for fallback confirmation (2026-11-28, `92a1e49`)
- AbBoot::confirm marks any slot good (2026-11-28, `22a7182`)

### Fixed

- add shebang and exec bit to tools-sigmaos.sh (2026-11-29, `a19003b`)
- RolledBack reports new active slot; test sets try budget before staging (2026-11-28, `0c951cf`)

### Changed

- COMPONENT.toml: fill empty description from crate docs (2026-12-08, `ec793b9`)
- Update COMPONENT.toml with detailed metadata (2026-11-29, `68dd83b`)
- Initial implementation: A/B boot slots with try-boot rollback (2026-11-28, `e564ed3`)
