## Why

iPhones are the other half of the phones people plug in. Over USB they do not speak MTP, so the
Android phone backend (`add-phone-backend`) cannot see them: Windows shows only a read-only
camera view of the photos, Linux needs extra tools, and nothing in the app reaches them.

**Status: parked.** Written down so the design is ready; not scheduled. It builds on
`add-phone-backend` (Devices entries, phone messages, job lane, benchmark harness) and should
start after that lands.

## What Changes

- A new **iPhone backend** (`fm-fs-ios`, L0) implements the `Vfs` contract over Apple's file
  service (AFC) for `ios://<device>/<area>/<path>`: the media area (`DCIM`, `Downloads`, books,
  and other folders AFC exposes) and, through "house arrest", the shared Documents folder of
  each app that allows file sharing (the apps under Files › On My iPhone).
- Connected iPhones show in **Devices** by name, with "Media" and "Apps" as places. The first
  connection shows "Tap Trust on your iPhone", and a locked phone "Unlock your iPhone".
- The connection goes through Apple's USB multiplexer service (`usbmuxd`): built into macOS,
  the `usbmuxd` package on Linux, Apple's "Apple Devices" app (or iTunes) on Windows. When it is
  missing, Devices says what to install instead of showing nothing.
- **Speed**: AFC allows several connections at once, so copies of many files run in parallel
  (unlike MTP); large files stream with large reads and writes and disk I/O overlapped. The same
  benchmark harness as for Android measures it against Explorer's camera import (Windows) and
  `ifuse` (Linux).
- **Photos**: iPhone photos are HEIC. Previews and thumbnails of HEIC need a decoder
  (decision D2).

## Capabilities

### New Capabilities

- `iphone-backend`: AFC access to iPhones and iPads over USB.

### Modified Capabilities

- `security`: device data from iPhones is untrusted; the pairing record is a secret.

## Impact

- New crate `fm-fs-ios` (L0); `engine` discovery through usbmuxd, Devices entries, an `ios` lane.
- Dependencies (decisions): the `idevice` crate or our own implementation (D1), a HEIC decoder
  (D2), keychain access for pairing records (D3).
- `docs/architecture.md`, `deny.toml` if licences require, CHANGELOG.
