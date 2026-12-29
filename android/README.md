# Android version

The same program as on the desktop, started by `src/android.rs`. `MainActivity.java` passes on
what the on-screen keyboard types. Built for tablets in landscape, Android 8 or newer.

Not possible yet: connecting an adapter, sharing saved files and importing explanation files.
Coding can only be read, because Android may stop an app while it writes.
Saved files are in `Android/data/io.github.benkne.openaudiscan/files`, which a computer can open
over USB. They are deleted when the app is uninstalled.

## Building

Requires JDK 17, the Android SDK (platform 35), NDK 28.2.13676358 and Rust with the target:

```sh
rustup target add aarch64-linux-android
cd android
./gradlew installDebug
```

`-Pabi=x86` or `-Pabi=x86_64` builds for an emulator instead (targets `i686-linux-android`,
`x86_64-linux-android`).
