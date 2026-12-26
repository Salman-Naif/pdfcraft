# PdfCraft for Android and iOS

Both apps are a thin native shell around the web build (`apps/pdfcraft-web`), which they carry
inside and run in the system's web view. Nothing is downloaded or uploaded: documents stay on the
device, and the Android app doesn't even ask for network access.

| | Android | iOS and iPadOS |
|---|---|---|
| Project | `mobile/android` (Gradle, Java) | `mobile/ios/PdfCraft.xcodeproj` (Xcode, Swift) |
| Needs | Android 8.0 or later, an up-to-date System WebView | iOS 16.4 or later |
| Open | the app's Open button, "Open with" and Share from other apps | the Open button, Files, "Open in PdfCraft" |
| Save, export | Android's file picker (device, Drive, …) | the Files picker (device, iCloud Drive, …) |
| Print | Android printing | AirPrint |

The shells and the page talk through the messages described in
[`crates/ui-egui/src/native_host.rs`](../crates/ui-egui/src/native_host.rs). A document counts as
saved only once the shell reports that the file was written.

On a phone the interface switches to one column (`crates/ui-egui/src/compact.rs`): the panels open
as a sheet, one finger scrolls, two fingers zoom, a double tap selects a word. Tablets get the
desktop layout.

## Build

1. The web app, once and after every change to the Rust code. It needs
   [trunk](https://trunkrs.dev) and `rustup target add wasm32-unknown-unknown`:

   ```sh
   git clone https://github.com/storytold/craft-fonts ../craft-fonts   # Arabic, Japanese, Chinese, …
   CRAFT_FONTS_DIR="$PWD/../craft-fonts" mobile/build-web.sh
   ```

2. **Android** (JDK 17 or later and the Android SDK, or Android Studio):

   ```sh
   cd mobile/android && ./gradlew assembleDebug
   adb install app/build/outputs/apk/debug/app-debug.apk
   ```

3. **iOS** (a Mac with Xcode 16 or later): open `mobile/ios/PdfCraft.xcodeproj`, choose your team
   under Signing & Capabilities, and run.

Without a computer set up for this, the **Mobile** workflow on GitHub Actions builds both: its run
page has the Android APK and an unsigned `.ipa` under Artifacts. The APK installs directly. Apple
only lets an iPhone run signed apps, so the `.ipa` first has to be signed with an Apple ID or a
developer account.

## Publish

- Change the application id (`ai.storyteller.pdfcraft`) in `android/app/build.gradle` and in the
  Xcode target to one you own: a store accepts each id from a single publisher.
- **Google Play:** set `PDFCRAFT_ANDROID_KEYSTORE`, `PDFCRAFT_ANDROID_KEYSTORE_PASSWORD`,
  `PDFCRAFT_ANDROID_KEY_ALIAS` and `PDFCRAFT_ANDROID_KEY_PASSWORD`, then run
  `./gradlew bundleRelease`.
- **App Store:** Product ▸ Archive in Xcode, with a paid Apple Developer account.

The version comes from the root `Cargo.toml`.

## Limits

These come from the web build (`docs/hardware-parity.md`): no text recognition (OCR), no signing
with a PKCS #12 certificate and no crash recovery. The system may end an app in the background
when memory runs short, so save before switching away for long.
