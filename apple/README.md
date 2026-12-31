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
and UTF-16 selections. No account, sync, exchange-rate download or widget.
The app copies the normal formatted Omacus answer, not a Swift calculation.
