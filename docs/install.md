# Installing

Installers are built by the `release` workflow and attached to each GitHub Release (or, for a manual run, to the run's **Artifacts**). Each artifact is a zip; unzip it first. Verify the download against the `sha256` digest shown next to the artifact if you like (`sha256sum file.zip`, `shasum -a 256 file.zip`, or `Get-FileHash file.zip`).

The macOS disk image is signed with an Apple Developer ID and notarized by Apple, so it opens without warnings. The Windows and Linux installers are **not signed** yet, so Windows may warn on first start (see below).

## Windows (x64)

1. Unzip `filemanagerultra-windows-x64` and run the `*-setup.exe`.
2. SmartScreen may say "Windows protected your PC": choose **More info → Run anyway**.
3. Start it from the Start menu. Uninstall via **Settings → Apps**.

## macOS (Apple silicon: `macos-arm64`)

1. Unzip `filemanagerultra-macos-arm64`, open the `*.dmg` and drag the app to **Applications**.
2. Start it from Applications or Launchpad. The app is signed and notarized, so macOS opens it after the usual "downloaded from the Internet" confirmation.

Versions before 0.3.0 were unsigned and used a different app identifier. After upgrading, macOS asks once more for any folder permissions (such as Documents or Full Disk Access) you had granted; your settings are kept.

## Linux (x64)

Debian / Ubuntu — the `.deb`:

```sh
sudo apt install ./filemanagerultra_*.deb
```

Any distro — the `.AppImage`:

```sh
chmod +x filemanagerultra_*.AppImage
./filemanagerultra_*.AppImage
```

The AppImage needs FUSE 2 (`sudo apt install libfuse2`, or run it with `--appimage-extract-and-run`). The window needs `libxkbcommon`, `libwayland-client`, `libGL` and `libEGL`, which a normal desktop install already has.

## Building from source

With the Rust toolchain installed, build an optimized executable locally without
using GitHub Actions minutes:

```sh
cargo build --release --locked -p fm-app
./target/release/filemanagerultra
```

These commands target the current operating system and architecture. On Windows,
the executable is `target/release/filemanagerultra.exe`. This builds the app, not
an installer. See [development.md](development.md) for prerequisites and platform
notes.

## Updating

The app checks the official repository's published stable GitHub Releases in the
background at startup. This contacts GitHub (which receives the request's IP
address and app version), but does not delay opening your folders or interrupt
file transfers. Disable **Check for updates at startup** in Preferences to opt out.
**Help → Check for Updates…** always lets you check manually.

A newer version opens the **Activity** panel with a dismissible update entry.
**Download update…** opens the
GitHub release page in your browser; download the package for your OS and
architecture and follow the installation steps above. Installation is manual:
the app does not download, run installers, replace itself or restart automatically.
Wait for active transfers to finish and close the app before replacing it.
For `.deb` installations, use `apt install ./<new-package>.deb`.

Workflow artifacts and unpublished tags do not trigger update notifications:
there must be a published, non-prerelease GitHub Release with a newer version.
Checking and no-update results do not open the Activity panel. An offline or
rate-limited check reports an error in the status bar; retry through
**Help → Check for Updates…**. Manual no-update results also use the status bar.

Windows packages built with the icon-resource fix embed the application icon in
the executable. Reinstall the updated package to recreate shortcuts; an old
pinned taskbar shortcut may need to be unpinned and pinned again.

## Troubleshooting: a device is missing from the Network folder

The Network folder finds devices three ways: their own announcements (mDNS), WS-Discovery,
and by asking them directly every 30 seconds while the folder is open. Choose
**View › Probe Network** to see in the Console how each device was found and whether
announcements reach this computer.

- **Windows, network set to Public:** Windows Firewall blocks announcements there. If the
  app's firewall rules do not cover the network, the Activity panel suggests a fix (make the
  network private, or allow the app on private networks). It asks for administrator approval
  first and changes nothing without it.
- **Announcements missing although the firewall allows them:** the Console says so. The
  cause is then the network adapter, its driver or the router. Some Wi-Fi drivers (seen with
  the Killer 1535 / Qualcomm QCA6174) stop passing these announcements after a restart or a
  router change; disabling and enabling the Wi-Fi adapter in Windows brings them back until
  the next time, and a newer driver may fix it for good. On some routers a "multicast to
  unicast" option (TP-Link: Wireless Multicast Forwarding) without IGMP snooping also holds
  them back. Devices still show up, because the app asks them directly; only the names they
  announce may take up to 30 seconds to appear.
