# GenBrot 0.2.0 · Three-agent review

Three reviews covered the desktop interface, rendering and video export. All items in the tables were addressed in this build. The five recommendations below were subsequently implemented in GenBrot 0.3.0.

## 1. Interface and project editing

| Finding | Change and verification |
| --- | --- |
| The Windows confirmation box ignored the selected theme and used ambiguous Yes and No buttons. | The in-app prompt uses Save, Discard and Cancel. Headless tests exercised Escape, clicking Discard, a failed save and close interception at 850 × 600. File pickers still use the operating system. |
| Changing theme reset panel visibility. The tabbed layout could show the same colour controls twice. | Panel visibility, opacity and the tabbed layout are independent of the theme. Old preferences migrate. All 14 themes were checked for distinct accents and settings round trips. |
| The palette preview omitted the last transition back to the first colour. | Preview and renderer use the same cyclic sampler. Tests checked 48 unique, editable gradients, including the wrap point. |
| Save As could apply a draft coordinate before a destination was chosen. | Saving now validates a separate snapshot and updates the camera only after a successful write. A conflicting disk write left both the camera and draft intact in testing. |
| Deleting a preset had no undo or confirmation. Opening another project retained the previous gallery. | Preset deletion requires confirmation. Cancel preserves the preset. Successful project loads reset the variation gallery. |
| Debug UI tests could abort when simulated frames left texture updates unconsumed. | The shared headless test runner clears unused texture updates. Both build configurations passed the full suite. |

## 2. Rendering and navigation

| Finding | Change and verification |
| --- | --- |
| Wheel events continually replaced expensive renders. A stationary drag could keep requesting work. | The last available image follows the camera during eased motion. Smaller previews run while moving and full detail returns at rest. Tests exercised stationary drags, minimum zoom and a single undo step per gesture. |
| Deep zoom needed to preserve the point under the cursor even when the pointer moved away. | The camera uses fixed-point centre differences and holds its zoom anchor. Tests covered pinch input and a view around 10¹¹³ magnification. |
| With initial value `z + 0.6 - 0.2`, recurrence `z^2 + c` and radius 0.4, the GPU classified every pixel as escaped. | The compiler resolves initial z, previous z and iteration number to their known starting values before shader rounding. At 128 × 96 and 64 iterations the GPU count went from 0 to 334 interior pixels, matching the CPU. Single-precision rendering can still differ on other boundary pixels. |

## 3. Timeline and FFmpeg

| Finding | Change and verification |
| --- | --- |
| Playback and export only supported one pass. | Set 1–20 total plays and optional ping-pong. Frame-order tests decoded two cycles. An eight-frame GPU sequence exported 16 forward frames or 28 ping-pong frames. The latter reused 20 frames from eight checkpoints. |
| A saved playhead position alone could refer to multiple passes. | Projects also store the output frame on later passes. A regression test reopened a reverse pass in the second cycle at the exact frame. |
| Changing encoding settings could leave an old resume project. | Compatible frame caches retain reusable pixels and update the confirmed resume settings. |
| An encoder could exit successfully without writing a video. Long paths could push the preflight buttons off screen. | Preflight writes a temporary MP4 on the target drive, checks its header and keeps the controls visible. The final file must also pass the header check before publication. |
| A valid saved colour speed above 0.5 could change on redraw. | Video controls accept the full range from −1 to 1. A regression test preserved 0.85. |
| An interrupted export occasionally left a temporary file behind. | The encoder gets time to release the file before forced cancellation. Cleanup retries Windows sharing errors. Twenty consecutive interruption and resume runs passed. |

## Recommendations implemented in 0.3.0

1. **Seamless forward loops.** Preview the first and last frame together, then optionally blend over a chosen number of frames. Ping-pong already avoids an abrupt return trip.
2. **Fit to duration.** Enter the final clip length and let GenBrot calculate the closest whole-frame timing for the requested number of plays.
3. **Palette favourites and search.** Pin frequently used palettes, name custom gradients and preview colour-vision accessibility.
4. **GPU precision indicator.** Show the expected CPU fallback point before a deep zoom begins.
5. **Export queue.** Save a snapshot per job so another scene can be edited while earlier exports render.

## Verification scope for 0.2.0

The debug and release suites each passed all 94 tests, including GPU and FFmpeg tests. Formatting and strict Clippy checks passed. The desktop shortcut target, working directory, icon and release hash were verified. UI checks used headless egui input. The visible desktop application and native file pickers were left for manual testing.
