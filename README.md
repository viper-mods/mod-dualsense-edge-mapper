# DualSense Edge & Touchpad Mapper

Map **DualSense Edge** extra hardware buttons (`Fn Left`, `Fn Right`, `Left Back Paddle L4`, `Right Back Paddle R4`) and full **DualSense Touchpad** zones & gestures (4-quadrant clicks, 4-quadrant taps, 4-way 1-finger swipes, 4-way 2-finger swipes, plus an optional **Fn Shift Layer**) to any keyboard key/combo or VIper mod menu — while keeping **100% native DualSense haptics, adaptive triggers, and PS5 rumble** (no DS4Windows or DSX needed!).

## Features

- **Native Haptics & Onboard Firmware Safety:** Opens Sony DualSense Edge (`054C:0DF2`) and standard DualSense (`054C:0CE6`) strictly **read-only (`GENERIC_READ`, `FILE_SHARE_READ | FILE_SHARE_WRITE`)** over both **USB** (`0x01`, 64 B) and **Bluetooth** (`0x31`, 78 B) — **never writes to DualSense Edge onboard firmware or NVRAM hardware profiles** and works cleanly alongside Vodka, LARP, Darner, VIctory, and DualSense Options.
- **Mod-Only Virtual Xbox (XInput) Bridge (Zero-Driver, Zero Double-Input):** Dynamically hooks `XInputGetState`, `XInputGetStateEx` (ordinal `100`), `XInputSetState`, and `XInputGetCapabilities` across loaded `xinput1_4`/`xinput1_3`/`xinput9_1_0` DLLs. In **Mod-Only** mode, calls from `GTA6.exe` and Windows/GameInput/Vodka runtimes pass straight through unmodified (100% native DualSense haptics & PS prompts!), while XInput-only mod DLLs receive live 250 Hz virtual Xbox state from your DualSense. Includes **Auto / Slot 0 / First Free** slot policy, optional **Full Swap** mode, and bindable **`xinput:toggle`** hot-swap!
- **46 Base Inputs + Optional Fn Shift Layer (90 Mappable Slots):**
  - **Edge & System Buttons:** `Fn Left`, `Fn Right`, `Left Back Paddle (L4)`, `Right Back Paddle (R4)`, `PS Button`, `Mute Button`, `Create (Share)`, `Options`
  - **Regular DualSense Buttons:** `Cross (X)`, `Circle (O)`, `Square`, `Triangle`, `D-Pad Up/Down/Left/Right`, `L1`, `R1`, `L2 (Digital)`, `R2 (Digital)`, `L3`, `R3`
  - **Analog Sticks (Remappable):** Left Stick & Right Stick can stay `Native (Off)`, map smoothly to **`Mouse Look/Move`** (with deadzone & sensitivity), or act as **`4-Way Digital`** (`LS Up/Down/Left/Right`, `RS Up/Down/Left/Right`)
  - **Touchpad Clicks & Taps:** 4-quadrant `Top-Left`, `Top-Right`, `Bottom-Left`, `Bottom-Right` with **synchronous per-frame native Change View override** (zero frame slippage)
  - **1-Finger & 2-Finger Swipes:** `Up`, `Down`, `Left`, `Right`
  - **250 Hz Zero-Drop Capture:** Gesture decoding and output dispatch run directly at 250 Hz on the HID worker thread with configurable **Minimum Key Hold** (`55 ms` default) and rapid-repress queuing so fast sequential shifts never drop
  - **Saveable Presets & Fn Button Mode:** Save up to **6 named presets** and configure `Fn Left` / `Fn Right` to either act as a **Shift Layer** or **Cycle Presets** (choose **Hold to Cycle** with configurable hold duration so quick Fn taps remain fully mappable, or **Tap to Cycle** for instant switching) with an in-game HUD toast
- **Flexible Bindings & Full Mod Action Picker:**
  - **Any Keyboard Key or Combo** (e.g. `PageUp`, `F9`, `Ctrl+Shift+T`, `Numpad1`, `G`, `H`) — injected via both VIper's keyboard bus and Windows `SendInput` with hardware scan codes.
  - **Mouse Directions** (`mouse:up`, `mouse:down`, `mouse:left`, `mouse:right`) for smooth continuous mouse look/aim from any button, paddle, or touchpad zone.
  - **All Detected VIper Mod Actions** — searchable categorized dropdown in the Launcher UI auto-detecting actions from every installed VIper mod (`menu:<mod>:<action>`, `export:<mod>:<name>`).
- **Interactive Launcher UI & In-Game Menu:**
  - Click any paddle, Fn button, touchpad quadrant, or swipe arrow right on the visual DualSense Edge diagram in the VIper Launcher to capture a key/combo or pick a preset.
  - Open the in-game **DualSense Edge** menu (via Key Bindings or `L3 + R3`) to see live `(X, Y)` touchpad coordinates, live button states, adjust swipe threshold / tap timing, or log a raw HID report snapshot.

## Credits

Built by the **VIper Community** from a community request and real-hardware testing by **bobinson**.

## License

GPL-3.0-or-later.
