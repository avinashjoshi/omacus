# Android notebook

Debug app for Android 11 (API 30) and newer. Native Android views, the
SDK command-line tools and a small JNI adapter to the existing
[mobile library](../mobile/README.md). The editor works offline. Pages → Sync
can join an existing notebook through the [foreground Sync client](SYNC.md).
Network work runs during setup and on request, not on launch or a timer.
No WebView, live rates or release target.

## Build on Linux x86-64

Use JDK 21, stable Rust with rustup, Python 3, zip and the Android SDK.
Set `ANDROID_HOME` to the SDK directory. From the repo root:

```sh
export PATH="$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$PATH"
sdkmanager 'platforms;android-35' 'build-tools;35.0.0' 'ndk;27.2.12479018'
rustup target add x86_64-linux-android
bash android/build.sh
```

The script builds the locked Rust workspace package at optimization level 1,
links the archive with NDK Clang, generates day/night resources from the web
tokens and packages the Java classes with aapt2 and D8. It uses the standard
local Android debug key (creating it if absent). The APK is
`target/android/x86_64/omacus-debug.apk`. For the arm64 build, install the
`aarch64-linux-android` Rust target and run `bash android/build.sh arm64-v8a`.

## Test

Use **one disposable emulator**, API 35 x86_64, with no prior app install.
The [PR workflow](../.github/workflows/android.yml) creates one on Linux with
KVM. Once booted and unlocked, run `python3 android/smoke.py`. It installs the
debug APK, changes emulator settings (size, density, rotation, dark mode),
types synthetic notes, copies and pastes a result, force-stops and reopens the
app, blocks a write, and tests retry and an unreadable file. Destroy that
emulator afterwards. Screens go to `target/android/screens/`.

For a calculation that exceeds the line limit, the answer column says
**Timed out** instead of offering Copy. Edit that expression to recalculate
it, for example change `100000!` to `5!` for `120`. Moving the cursor or
hiding the keyboard does not retry. Once per evaluation, a short calculation
with two integers and one basic operator can get a second attempt before
the lines below run. Both attempts use the normal 150 ms limit.

## Quick calculation

Long press an empty part of the Home screen, choose Widgets, then add
Omacus → Quick calculation. The widget has one fixed action. Its preview
and tap contain no notebook data. The app opens a fresh line on the local
`local-quick-calculation` page, reusing an empty last line. Back returns
to the previous page and selection. A normal restart also opens that
previous page. Choosing a different page makes it the new destination.

The workflow runs `python3 android/quick.py` before the notebook smoke test
on the disposable emulator. It checks the installed action independently
of the Home screen, then adds and taps the actual widget in the launcher.
It uninstalls its test copy afterwards.

## Local data

One process-wide notebook serializes Rust and file work off the UI thread.
Text and selection changes coalesce; leaving the activity submits pending
work. Results apply only to their page and revision. Each save replaces
`no_backup/notebook` with one synced temporary file in the same private
directory: format version and metadata length (big-endian 32-bit), JSON with
page order, active ID and UTF-16 selections, then the opaque Rust save.
Only a missing file starts a new notebook. A failed write leaves edits in
memory for retry. Killing the process before a write commits can lose those
uncommitted edits. This is sandboxed local data, not a separately encrypted
vault. A debug build permits `adb run-as`; use synthetic notes only.
