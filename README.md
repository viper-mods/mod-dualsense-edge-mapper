# DualSense Edge & Touchpad Mapper

Map **DualSense Edge** extra hardware buttons (`Fn Left`, `Fn Right`, `Left Back Paddle L4`, `Right Back Paddle R4`) and full **DualSense Touchpad** zones & gestures (4-quadrant clicks, 4-quadrant taps, 4-way 1-finger swipes, 4-way 2-finger swipes, plus an optional **Fn Shift Layer**) to any keyboard key/combo or VIper mod menu — while keeping **100% native DualSense haptics, adaptive triggers, and PS5 rumble** (no DS4Windows or DSX needed!).

## Features

- **Native Haptics Preserved:** Opens Sony DualSense Edge (`054C:0DF2`) and standard DualSense (`054C:0CE6`) strictly **read-only (`GENERIC_READ`, `FILE_SHARE_READ | FILE_SHARE_WRITE`)** over both **USB** (`0x01`, 64 B) and **Bluetooth** (`0x31`, 78 B). Works cleanly alongside Vodka, LARP, Darner, VIctory, and DualSense Options.
- **38 Base Inputs + Optional Fn Shift Layer (74 Mappable Slots):**
  - **Edge & System Buttons:** `Fn Left`, `Fn Right`, `Left Back Paddle (L4)`, `Right Back Paddle (R4)`, `PS Button`, `Mute Button`, `Create (Share)`, `Options`
  - **Regular DualSense Buttons:** `Cross (X)`, `Circle (O)`, `Square`, `Triangle`, `D-Pad Up/Down/Left/Right`, `L1`, `R1`, `L2 (Digital)`, `R2 (Digital)`, `L3`, `R3`
  - **Touchpad Clicks & Taps:** 4-quadrant `Top-Left`, `Top-Right`, `Bottom-Left`, `Bottom-Right`
  - **1-Finger & 2-Finger Swipes:** `Up`, `Down`, `Left`, `Right`
  - **Fn Shift Layer:** Optionally hold `Fn Left`, `Fn Right`, or either Fn button to access a full second bank of 36 bindings across paddles, touchpad, and all regular buttons (quick solo Fn tap still triggers its base binding if no combo was pressed!).
- **Flexible Bindings:**
  - **Any Keyboard Key or Combo** (e.g. `PageUp`, `F9`, `Ctrl+Shift+T`, `Numpad1`, `G`, `H`) — injected via both VIper's keyboard bus and Windows `SendInput` with hardware scan codes.
  - **Direct VIper Mod Menu** (e.g. `menu:viper-remove-flight-ceiling:menu`) or **VIper Bus Export** (`export:<mod>:<name>`).
- **Interactive Launcher UI & In-Game Menu:**
  - Click any paddle, Fn button, touchpad quadrant, or swipe arrow right on the visual DualSense Edge diagram in the VIper Launcher to capture a key/combo or pick a preset.
  - Open the in-game **DualSense Edge** menu (via Key Bindings or `L3 + R3`) to see live `(X, Y)` touchpad coordinates, live button states, adjust swipe threshold / tap timing, or log a raw HID report snapshot.

## Credits

Built by the **VIper Community** from a community request and real-hardware testing by **bobinson**.

## License

GPL-3.0-or-later.
