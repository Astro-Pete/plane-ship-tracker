# Patched libraries

Copies of two libraries from crates.io, each with one fix that is not yet in a release. Replace
them with the published versions (remove `[patch.crates-io]` from `Cargo.toml`) once it is.

- **nusb 0.2.10** (MIT or Apache-2.0), `src/platform/windows_winusb/hub.rs`: on some Windows PCs a
  USB hub answers a descriptor request immediately. This crashed the program; it is now accepted.
- **rtl-sdr-rs 0.4.5** (MPL-2.0), `src/device/device_handle.rs`: on Linux, take the dongle from the
  kernel's TV driver instead of failing with "interface is busy".
