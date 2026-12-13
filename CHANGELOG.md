# Changelog

## v0.1.1

- **Full Regular DualSense Button Remapping (74 Total Mappable Slots):**
  - Added remappable slots for **ALL 18 regular DualSense buttons** in both **USB (`0x01`)** and **Bluetooth (`0x31` / Simple `0x01`)** HID reports:
    - **System:** `PS Button`, `Mute Button`, `Create (Share)`, `Options`
    - **Face Buttons:** `Cross (X)`, `Circle (O)`, `Square`, `Triangle`
    - **D-Pad:** `D-Pad Up`, `D-Pad Down`, `D-Pad Left`, `D-Pad Right` (full 8-way hat decoding including diagonals)
    - **Shoulders, Triggers & Sticks:** `L1`, `R1`, `L2 (Digital)`, `R2 (Digital)`, `L3 (Left Stick)`, `R3 (Right Stick)`
  - Every regular button works cleanly on **BOTH the Base Layer (38 slots) AND the Fn Shift Layer (36 slots)** — e.g. bind `PS` or `Mute` directly without interfering with gameplay, or hold `Fn Left`/`Fn Right` + any regular face/D-pad/shoulder button for instant secondary combos.
  - 100% backwards-compatible with all `v0.1.0` bindings and settings.
- **Upgraded Interactive Visual Launcher UI (`viper_dualsense_edge.ui.html`):**
  - Expanded the clickable DualSense Edge diagram with top shoulder triggers (`L2`/`L1`/`R1`/`R2`), left D-Pad cross + `Create`, right Face button diamond + `Options`, center `L3`/`Fn Left`/`PS`/`Mute`/`Fn Right`/`R3` strip, back paddles (`L4`/`R4`), and Touchpad quadrants + 1-Finger/2-Finger swipes.
- **Upgraded In-Game VIper Menu:**
  - Added **Edge & System Buttons**, **Face, D-Pad & Shoulders**, and organized **Fn Shift Layer** subpages (`Fn + Edge & Sys`, `Fn + Face/Shldr`, `Fn + Touchpad`), plus live readout for every regular button.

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
