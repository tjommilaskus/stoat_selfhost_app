# Packaging — Stoat 0.0.1 (alpha)

## Why there is no cross-compiling

`webrtc-sys` (via the `livekit` SDK) downloads a prebuilt libwebrtc **per target** and then
compiles C++ glue against it. A Windows build therefore needs MSVC and a Linux build needs
a glibc sysroot plus a C++ toolchain — neither is reachable from macOS without building a
cross toolchain first. Each OS builds on its own machine, or on its own CI runner.

`.github/workflows/build.yml` does exactly that: three native jobs, artifacts per platform.
It triggers on a `v*` tag or manually via *Run workflow*.

## macOS

```sh
./packaging/macos/bundle.sh       # -> target/release/Stoat.app
```

The `.app` is **not cosmetic**. Two things only work inside a bundle:

- `NSMinimumSystemVersion` / `NSMicrophoneUsageDescription` — without the microphone key,
  macOS terminates the process when libwebrtc opens the mic instead of prompting. Voice
  cannot work from a bare binary that someone else runs.
- A real `CFBundleIdentifier` — notifications otherwise fall back to
  `mac-notification-sys`' `use_default` placeholder, which makes Launch Services open a
  "Where is use_default?" application picker.

The bundle is **ad-hoc signed**, which is enough to run on the machine that built it. On
another Mac, Gatekeeper will block it: right-click → Open, or
`xattr -dr com.apple.quarantine Stoat.app`. Distributing without that friction needs an
Apple Developer ID and notarisation.

## Linux

Build deps (Debian/Ubuntu names):

```sh
sudo apt-get install -y libxkbcommon-x11-dev libx11-xcb-dev libwayland-dev \
  libvulkan-dev libfontconfig-dev libasound2-dev libpulse-dev cmake ninja-build
./packaging/linux/install.sh      # -> ~/.local/bin + .desktop entry
```

`libasound2` / `libpulse` are what libwebrtc's audio device module uses; without them the
app builds but voice has no device. GPUI draws through wgpu, which tries Vulkan
first and falls back to OpenGL, so a machine without a Vulkan driver should still run it
(not yet tried on one). The attach dialog uses the XDG desktop portal, so
a portal implementation must be running (it is, on any normal desktop).

The compiler version is pinned in `rust-toolchain.toml`; rustup picks it up on its own.

## Windows

Build in a *Developer Command Prompt* (MSVC toolchain) and install
[NASM](https://www.nasm.us/) — `aws-lc-sys`, pulled in by reqwest's rustls backend, will
not configure without it.

`.cargo/config.toml` forces `crt-static` for the MSVC target. libwebrtc's prebuilt objects
use the static CRT, and without this the link fails with hundreds of `LNK2038 RuntimeLibrary`
mismatches. Do not remove it.

```
cargo build --release
```

Output is a single `stoatapp.exe`. It has no installer yet; `windows_subsystem = "windows"`
is already set for release builds so it does not open a console window.

## Known alpha gaps

- The icon is a generated placeholder (`packaging/macos/make-icon.py`). Drop real artwork
  in and regenerate.
- No code signing on any platform, so all three will warn on first launch.
- All three platforms build green in CI and have been run by hand against a live instance.
- macOS CI needs Xcode 16+: the libc++ in Xcode 15.4 hard-errors on a `static_assert` in
  the cxx crate's generated header.
