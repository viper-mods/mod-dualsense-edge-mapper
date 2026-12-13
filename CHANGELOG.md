# Changelog

## v0.1.0

- **Initial release of DualSense Edge & Touchpad Mapper (`viper_dualsense_edge_mapper.dll`).**
- **100% Native Haptics Preserved (Shared-Read USB & Bluetooth HID):**
  - Opens Sony DualSense Edge (`054C:0DF2`) and standard DualSense (`054C:0CE6`) with `GENERIC_READ` + `FILE_SHARE_READ | FILE_SHARE_WRITE` (never takes exclusive control, never interferes with native adaptive triggers, PS5 haptics, or DualSense Options).
  - Automatically decodes both USB (`0x01`, 64-byte) and Bluetooth (`0x31`, 78-byte) reports on a dedicated background thread (zero main-thread USB stalls, zero static Windows imports).
- **20 Base Inputs + Optional Fn Shift Layer (38 Total Mappable Slots):**
  - **DualSense Edge Physical Buttons:** `Fn Left`, `Fn Right`, `Left Back Paddle (L4)`, `Right Back Paddle (R4)`.
  - **Full `1920 × 1080` Touchpad Gestures:** 4-quadrant Physical Clicks (`TL/TR/BL/BR`), 4-quadrant Taps / Touch-on-Enter (`TL/TR/BL/BR`), 4-direction 1-Finger Swipes (`Up/Down/Left/Right`), and 4-direction 2-Finger Swipes (`Up/Down/Left/Right`), with clean click-vs-swipe-vs-tap arbitration so swipes and clicks never trigger stray taps.
  - **Optional Fn Shift Layer (`Off`, `Fn Left`, `Fn Right`, `Both`):** Hold Fn to access a second full bank of bindings, while a quick solo Fn press still fires its own binding.
- **Dual-Path Output Dispatcher:**
  - Maps any input to any **Keyboard Key or Key Combo** (dispatched via both VIper's keyboard bus and Windows `SendInput` with hardware scan codes — hold-while-held for physical paddles/buttons, crisp configurable pulse for taps/swipes), or directly to any **VIper Mod Menu (`menu:<mod>:<action>`)** or **VIper Bus Export (`export:<mod>:<name>`)**.
- **In-Game VIper Menu & Interactive Visual Launcher UI (`viper_dualsense_edge.ui.html`):**
  - Live controller status, real-time touchpad `(X, Y)` + quadrant & button readout, gesture tuning, per-input binding editor, and **Log Raw HID Report Snapshot** for instant hardware verification.
  - Interactive visual DualSense Edge controller diagram in the VIper Launcher with click-to-capture keyboard combos, VIper mod menu bindings, and one-click presets.
