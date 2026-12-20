# SigmaOS-ab-boot

SigmaOS component: **ab-boot** — A/B boot slot management for safe
system updates. Two boot slots (`a`, `b`) hold staged boot images;
updates write to the inactive slot and the `active` pointer only
flips after the new slot survives its try-boot budget, giving
automatic rollback to the last-known-good slot on boot failure.

Model (Android `boot_control`-inspired state machine):

```text
unbooted -> try_boot -> good | bad
```

- `stage(slot, hash)` — stage a boot image, mark `unbooted`, decrement tries
- `mark_good(slot)` — running system confirms health; peer slot resets
- `mark_bad(slot)` — try-boot budget exhausted; next boot picks the good slot
- `boot_slot()` — slot the bootloader should load now

Persistence is a single JSON document with atomic tmp+rename writes.
See `docs/` for architecture, principles, testing, and security notes.

## Status

Library + CLI implementation; **not yet wired into the shipped ISO
boot path** — the ISO currently boots a single GRUB/systemd-boot
entry. Treat as the slot-state foundation for a future transactional
update/rollback design, not an active installer component.

## Structure

- `src/lib.rs` — library implementation
- `src/main.rs` — CLI entry point
- `docs/` — architecture, principles, testing, security docs

## License

GPL-3.0-or-later
## Documentation

Wiki documentation is available in the SigmaOS Wiki Staging repository:

- [SigmaOS Wiki Staging](https://github.com/AaryanSinghChauhan09/sigmaos-wiki-staging#SigmaOS-ab-boot) - Full Wiki documentation for all SigmaOS components

## See Also

Related SigmaOS **System Update & Recovery** repositories:

- [SigmaOS-update-system](https://github.com/AaryanSinghChauhan09/SigmaOS-update-system) — SigmaOS rolling-release update manager
- [SigmaOS-generations](https://github.com/AaryanSinghChauhan09/SigmaOS-generations) — SigmaOS system generations
- [SigmaOS-btrfs-subvols](https://github.com/AaryanSinghChauhan09/SigmaOS-btrfs-subvols) — SigmaOS btrfs subvolume management
- [SigmaOS-zfs-snapshots](https://github.com/AaryanSinghChauhan09/SigmaOS-zfs-snapshots) — SigmaOS ZFS snapshots
- [SigmaOS-sigma-bootloader](https://github.com/AaryanSinghChauhan09/SigmaOS-sigma-bootloader) — SigmaOS bootloader
- [SigmaOS-ISO](https://github.com/AaryanSinghChauhan09/SigmaOS-ISO) — SigmaOS live & installable ISO builder
