Parked: not scheduled. Start after `add-phone-backend`.

## 0. Decisions (user)

- [ ] 0.1 D1 protocol stack: `idevice` behind our layer (recommended) or own
- [ ] 0.2 D2 HEIC previews: C decoder exception, OS decoder, or none
- [ ] 0.3 D3 pairing record: platform store / keychain

## 1. Connection

- [ ] 1.1 usbmuxd client (socket per platform), device list and hot-plug
- [ ] 1.2 Lockdown session with the pairing record; trust and lock states
- [ ] 1.3 Fake AFC/lockdown service for tests, with fault injection

## 2. Vfs

- [ ] 2.1 `ios://` URIs; media area and house_arrest app folders
- [ ] 2.2 Listing, stat, ranged reads, writes, folders, delete, rename; no partial files on cancel
- [ ] 2.3 Parallel AFC connection pool and buffer pipeline

## 3. Engine and UI

- [ ] 3.1 Devices entries and states (trust, locked, missing usbmuxd); AccessKit names
- [ ] 3.2 `ios` lane; HEIC handling per D2

## 4. Speed and wrap-up

- [ ] 4.1 `cargo xtask bench ios` on a real iPhone; tune connection count and packet size
- [ ] 4.2 Security tests, fuzzing, docs, CHANGELOG, devlog
