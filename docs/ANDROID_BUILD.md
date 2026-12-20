# WinStream — Android Build Guide (Phone, Tablet & Android TV)

WinStream ships a single universal Tauri v2 Android APK supporting **Android phones**, **tablets**, and **Android TV** (API 24+ / Android 7.0+).

## 1. Prerequisites

1. **JDK 17** — set `JAVA_HOME` to the JDK install directory.
2. **Android Studio** — install:
   - Android SDK Platform (latest stable, API 34+)
   - Android SDK Build-Tools
   - Android NDK (Side by side)
   - Set environment variables:
     - `ANDROID_HOME` → `%LOCALAPPDATA%\Android\Sdk`
     - `NDK_HOME` → `%LOCALAPPDATA%\Android\Sdk\ndk\<version>`
3. **Rust Android targets:**

```powershell
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
```

## 2. Initialize the Android Project

Run once in the repository root (`npm.cmd` on PowerShell):

```powershell
npm.cmd run android:init
```

This generates `src-tauri/gen/android/`.

## 3. Enable Phone + Tablet + Android TV in `AndroidManifest.xml`

Open `src-tauri/gen/android/app/src/main/AndroidManifest.xml` and ensure the following entries are present:

```xml
<!-- Allow install on devices without touchscreen (Android TV) -->
<uses-feature android:name="android.hardware.touchscreen" android:required="false" />
<!-- Declare Android TV Leanback support without blocking phones/tablets -->
<uses-feature android:name="android.software.leanback" android:required="false" />

<application
    android:banner="@mipmap/ic_banner"
    ...>

    <activity
        android:name=".MainActivity"
        android:exported="true"
        ...>
        <intent-filter>
            <action android:name="android.intent.action.MAIN" />
            <category android:name="android.intent.category.LAUNCHER" />
            <!-- Makes WinStream appear on the Android TV Leanback launcher -->
            <category android:name="android.intent.category.LEANBACK_LAUNCHER" />
        </intent-filter>
    </activity>
</application>
```

> Add a `320x180` TV banner image as `src-tauri/gen/android/app/src/main/res/mipmap-xhdpi/ic_banner.png` (or remove `android:banner` if not using a custom banner yet).

## 4. Run or Build the APK

- **Dev on connected device / emulator:**
  ```powershell
  npm.cmd run android:dev
  ```
- **Build universal APK:**
  ```powershell
  npm.cmd run android:build
  ```

The compiled APKs are placed under `src-tauri/gen/android/app/build/outputs/apk/`.

## 5. What Works Automatically on Android

- **UI & Controls:**
  - **Phone:** Touch-friendly bottom navigation bar, safe-area inset support, scrollable filter bar, and double-tap left/right (`-10s` / `+10s`) video seek.
  - **Tablet:** Collapsible left sidebar with full-width Details page and 2-column source/episode grids.
  - **Android TV:** 2D D-Pad spatial focus navigation (`ArrowUp`/`Down`/`Left`/`Right`), high-visibility focus rings, remote Back handling (`GoBack`/`BrowserBack`), TV overscan padding, and media keys (`MediaPlayPause`, `MediaFastForward`, `MediaRewind`).
- **Backend:**
  - Stremio addons (including `"other"` / `"anime"` types, IMDb `tt...` fallback, full labels & language badges), M3U playlists, WinStream JSON repos, SQLite FTS5 catalog, watch history + 85% completion tracking, Simkl Device/PIN sync, local HTTP/SRT proxy, and built-in `hls.js` playback.
  - Windows-only `mpv.exe` embedding and Credential Manager are cleanly gated behind `#[cfg(desktop)]` / `#[cfg(windows)]`. Simkl tokens use `AppPrivateFileSecretStore` (`app_data_dir/secrets.json`, `0600` permissions on Android/Unix).

## 6. Notes on Codec Support & CloudStream `.cs3`

- **HEVC / MKV / AC3 playback:** Standard H.264/AAC HLS and MP4 play directly via the in-app WebView player. For full native codec support on Android, add a Tauri v2 Kotlin plugin wrapping **Android Media3 / ExoPlayer** (or `libmpv-android`).
- **CloudStream `.cs3` repos:** `.cs3` files are compiled Android DEX bytecode targeting CloudStream's Kotlin SDK (`MainAPI`) and cannot run directly in WinStream's Rust/WebView backend. Use **Stremio addons**, **M3U playlists**, or **WinStream JSON repos** for cross-platform parity across Windows, phone, tablet, and TV.
