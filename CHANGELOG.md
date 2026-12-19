# Changelog

## v0.1.5

Stable release of 0.1.5-beta.1 and beta.2 (the code is beta.2's). Thanks to bobinson for testing.

- **New: Virtual Xbox (XInput) Bridge** for mods that only read Xbox controllers. In the default Mod-Only mode, only mod DLLs get the synthesized Xbox state; the game and system DLLs keep the native DualSense (haptics, adaptive triggers, PlayStation prompts). Full Swap and Off modes, a slot policy that leaves a real Xbox pad on slot 0 alone, and `xinput:toggle` to switch it live from any button, paddle or touchpad zone.
- **New: Toggle Xbox Bridge in the Fn Button Mode menu** (Either Fn / Fn Left / Fn Right), using the Fn hold/tap trigger so quick Fn taps stay mappable.
- **New: Back Paddles (L4/R4) menu**: normal mappable buttons, shift layer, preset cycling or Xbox Bridge toggle, with its own hold/tap trigger and hold time.
- The mod only reads the controller: it never writes HID reports or changes the DualSense Edge's onboard profiles.

## v0.1.5-beta.2

- **Toggle Virtual Xbox Bridge Directly in Fn Button Mode Menu:**
  - Added `Toggle Xbox Bridge (Either Fn)`, `Toggle Xbox Bridge (Fn Left)`, and `Toggle Xbox Bridge (Fn Right)` directly to the **Fn Button Mode** selector (both Launcher UI and in-game **Presets & Fn Mode** menu).
  - Honors **Fn Action Trigger** (`Hold` default / `Tap`) and **Fn Hold Duration** (`200–1200 ms`, default `450 ms`) so holding Fn toggles the Virtual Xbox Bridge (with HUD toast) while quick Fn taps remain fully mappable!
- **First-Class Back Paddles Mode Menu (`paddle_mode`, `paddle_trigger`, `paddle_hold_ms`):**
  - Added an equivalent **Back Paddles (L4/R4)** behavior menu in both the Launcher UI and a dedicated in-game **Back Paddles** menu supporting `Normal Mappable Buttons (Default)`, `Shift Layer (Left / Right / Either)`, `Cycle Presets (Both / Left / Right)`, and `Toggle Xbox Bridge (Both / Left / Right)` with independent **Hold (Tap stays mappable)** / **Tap (Instant)** and hold duration settings!
- **Read-Only Firmware Safety Guarantee:**
  - Explicitly documented in both code and Launcher UI: strictly software-only read-only HID — **NEVER** writes HID output/feature reports or modifies DualSense Edge onboard firmware / NVRAM hardware profiles.

## v0.1.5-beta.1

- **Mod-Only Virtual Xbox (XInput) Bridge (Beta, Zero-Driver, Zero Double-Input):**
  - Dynamically hooks `XInputGetState`, `XInputGetStateEx` (ordinal `100`, with PS->Guide bit `0x0400`), `XInputSetState`, and `XInputGetCapabilities` across any loaded `xinput1_4.dll`, `xinput1_3.dll`, or `xinput9_1_0.dll` with zero static PE imports and clean byte-for-byte restore on unload.
  - **Caller-Module Gate (`Mod-Only` default):** Inspects each caller's return address against a lock-free PEB module-range table (explicitly separating `GTA6.exe`'s `.viper` mod section from original game code!): calls from `GTA6.exe` and Windows/GameInput/Vodka/LARP system DLLs **pass straight through unmodified** so you keep 100% native DualSense haptics, adaptive triggers, and PlayStation button prompts with zero double-input, while loaded mod DLLs receive a live 250 Hz synthesized `XINPUT_STATE` (inverted Y sticks, 8-bit analog L2/R2 triggers, all buttons, respecting suppressed/remapped controls!).
  - **Full Swap Mode (Optional):** Switch between `Mod-Only (Safe)`, `Full Swap`, and `Off` in the Launcher UI or in-game **Virtual Xbox Bridge** menu, with live `mod_calls` / `game_bypassed` / `slot` counters.
  - **Smart Slot Policy:** `Auto (Slot 0 if free, else first free)` protects real Xbox pads on Slot 0 while serving Slot 0 automatically for single-controller setups, alongside `Always Override Slot 0` and `First Free Slot`.
  - **On-the-Fly Hot-Swap (`xinput:toggle`):** Bind `xinput:toggle` to any Fn button, paddle, touchpad zone, or preset to toggle the Virtual Xbox Bridge live with an in-game HUD toast.

## v0.1.4

- **Hold-to-Cycle Presets on Fn Buttons (Keeps Fn Taps Mappable!):**
  - Added **Fn Cycle Trigger** (`fn_cycle_trigger`: `Hold (Tap stays mappable)` default, or `Tap (Instant)` for classic press-to-cycle) plus **Fn Cycle Hold Duration** (`fn_cycle_hold_ms`: `200–1200 ms`, default `450 ms`) in both the Launcher UI and in-game **Presets & Fn Mode** menu.
  - When `Fn Button Mode` is set to Preset Cycling and Trigger is `Hold`:
    - **Holding** `Fn Left` / `Fn Right` for `>= 450 ms` immediately cycles to the next/previous preset (with HUD toast) and suppresses its tap binding on release.
    - **Quickly tapping** `Fn Left` / `Fn Right` (`< 450 ms`) fires that Fn button's own normal mappable tap input (honoring `min_hold_ms` / `pulse_ms`) without switching presets!
  - Time-based hold cycling ticks continuously at 250 Hz even when no new HID reports arrive while holding the button.

## v0.1.3

- **Zero-Leak Synchronous Per-Frame Touchpad Click Override:**
  - Replaced async 125 Hz control suppression with a synchronous per-frame game-thread hook on `CControlMgr::Update()` (`0x0053_89E0` via both call sites `0x0053_89D4` and `0x0223_47E9`), re-applying native camera control suppression (`INPUT_NEXT_CAMERA`, `PREV_CAMERA`, `SWITCH_CAMERA`, `CINEMATIC_CAM`, `SCRIPT_SELECT`) immediately after every single frame's control update with a 200 ms release grace tail — zero Change View frames slip through.
- **250 Hz Zero-Drop Button & Shift Capture:**
  - Moved gesture detection and key/mouse dispatch directly onto the 250 Hz (4 ms) HID worker thread, processing every queued HID report in chronological order (no dropped intermediate packets).
  - Added a configurable **Minimum Key Hold** floor (`min_hold_ms`, default `55 ms`) plus an `18 ms` rapid-repress release gap queue so quick sequential paddle taps (e.g. Manual Transmission upshifts/downshifts) are never shorter than a game frame and never get swallowed.
- **Analog Stick Remapping & Mouse-Direction Buttons:**
  - Added independent **Left Stick** and **Right Stick** remapping modes: `Native (Off)`, `Mouse Look/Move` (radial deadzone, smooth curve, sub-pixel accumulation, native stick suppression while active), and `4-Way Digital` (adds 8 new mappable slots: `LS Up/Down/Left/Right` & `RS Up/Down/Left/Right`, 90 total slots including Fn layer).
  - Any button, paddle, touchpad quadrant, or stick direction can now bind to continuous **Mouse Move** (`mouse:up`, `mouse:down`, `mouse:left`, `mouse:right`) with configurable speed (`mouse_btn_speed`).
- **Saveable Named Presets (up to 6) + Fn Preset Cycling:**
  - Save, rename, load, and switch up to **6 named presets** right in the Launcher UI and in-game **Presets & Fn Mode** menu.
  - Added **Fn Button Mode** options to cycle active presets (`Cycle Presets (Both Fn)`, `Cycle Presets (Fn Left)`, `Cycle Presets (Fn Right)`) with an instant in-game HUD toast showing the newly selected preset (`DualSense Edge: Preset 2/3 - Driving`), alongside the existing Fn Shift Layer modes.
- **All Detected Mod Actions Dropdown in Launcher UI:**
  - The Launcher UI now automatically scans all installed VIper mods (`mods/*.dll`, `mods/*.toml`, and live VIper bus registrations persisted in `store.txt`) to populate a searchable, categorized dropdown of every mappable action across installed mods plus Mouse Directions.

## v0.1.2

- **Native Touchpad Click Override (`Override Native Touchpad Click`, ON by default when bound):**
  - Suppresses GTA VI's built-in Touchpad Click / Change View controls (`INPUT_NEXT_CAMERA` `0x7F8D09B8`, `INPUT_PREV_CAMERA` `0x098C0832`, `INPUT_SWITCH_CAMERA` `0x9EFB5650`, `INPUT_CINEMATIC_CAM` `0x620A6C5E`, `INPUT_SCRIPT_SELECT` `0xC8722109`) at 125 Hz via GTA VI's lock-protected `DISABLE_CONTROL_ACTION` (`disable_related = false`, zero hook conflicts with Aircraft Tools / Universal Wheel / Manual Transmission).
  - Clicking any mapped touchpad quadrant now fires ONLY your mapped action without switching the camera!
  - Configurable in both the VIper Launcher UI and in-game **Edge Settings** (`When Bound` default / `Smart Touch` for bound-quadrant-only + 450 ms release grace / `Always` / `Off`).
- **Optional Native Action Suppression for Regular DualSense Buttons (`Suppress Native Action (Regular Buttons)`):**
  - Opt-in toggle (default `Off`) that suppresses the built-in GTA VI control actions underneath any mapped regular DualSense button (`Cross`, `Circle`, `Square`, `Triangle`, `D-Pad`, `L1/R1/L2/R2`, `L3/R3`, `Create`, `Options`), automatically pausing while any VIper menu is open so menu navigation stays untouched.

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
