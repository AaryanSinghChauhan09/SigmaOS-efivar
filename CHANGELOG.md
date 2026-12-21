# Changelog

## Unreleased

### Added

- Implement real efivarfs read/write with list/get/set CLI (2026-12-06, `89272af`)

### Fixed

- recover poisoned vars mutex instead of panicking (2026-12-08, `8e075a2`)
- mutex poison recovery via into_inner (2026-12-08, `7bb60b3`)

### Changed

- Update wiki: Standardize format with AAA pattern, principles, architecture (2026-11-22, `ed64c25`)
