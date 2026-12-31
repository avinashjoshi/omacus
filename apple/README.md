# Omacus for iPhone and iPad

Use an Apple silicon Mac, Xcode 27.3 (including iOS Simulator), Python 3
and stable Rust via rustup. The app targets iOS 17 or later. From the repo root:

```sh
bash apple/prepare.sh
open apple/Omacus.xcodeproj
```

Select **Omacus** and an iOS Simulator, then Run or Test. Repeat the prepare
step after changing Rust or the color tokens. It makes the generated palette
and links against the workspace’s debug static library, not a prebuilt download.
For the device ABI, use `bash apple/prepare.sh iphoneos` instead; no signing
team or distribution configuration is included.

On a clean disposable simulator, `RUNNER_TEMP=$(mktemp -d) bash apple/simulator.sh phone`
runs the same tests as the PR workflow (`phone`, `pad` or `duo`). It selects
an installed runtime, turns off the simulated hardware keyboard and exports
test attachments. Tests write synthetic pages and use the simulator clipboard.

The library is one protected, atomically replaced property list in Application
Support. The Rust book holds the pages; the envelope adds the active page ID
and UTF-16 selections. No account, sync or exchange-rate download.
The app copies the normal formatted Omacus answer, not a Swift calculation.

The embedded **Quick calculation** widget is a small, static WidgetKit shortcut.
Add it from the Home Screen widget gallery, or test its exact link on a running
simulator with `xcrun simctl openurl booted omacus://quick`. No URL parameters
are accepted. The extension has no notebook access or shared storage. Only the
app opens the reserved local page (`local-quick-calculation`), reusing a blank
last line or adding a newline. Keep that page out of future sync sets. Back
and a normal relaunch return to the previous page. The simulator tests render
the widget content in a host and open the URL, not the Home Screen gallery.
