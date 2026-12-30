# GenBrot

An interactive Rust desktop explorer inspired by [Divetoxx/Mandelbrot v6.1.0](https://github.com/Divetoxx/Mandelbrot/releases/tag/v6.1.0). It calculates the image as you navigate. Dark pixels have reached the iteration limit without escaping. Membership of the set can still be uncertain.

## GenBrot 0.6.0 Preview 12

[Download Preview 12 for Windows x64](https://github.com/cantwalkwontrun/GenBrot/releases/tag/v0.6.0-preview.12) or [get the latest stable version](https://github.com/cantwalkwontrun/GenBrot/releases/latest).

Preview 12 reduces work during idle redraws, improves cancellation during rendering and video recovery, and fixes conflicts between open windows, queued exports and update downloads.

### Windows notification area

Preview 10 positions the tray menu 8 physical pixels from the taskbar. Look for the Silk icon beside the clock while GenBrot is running. If you cannot see it, open the hidden icons arrow. You can drag the icon onto the visible part of the taskbar. Windows controls which icons stay visible.

- Click the icon to bring GenBrot forward or restore a minimised window.
- Right-click for **Show GenBrot**, **Minimise**, **About GenBrot** and **Exit**.
- Minimise keeps GenBrot running. The window close button and **Exit** both use the existing unsaved project and active export checks. Closing the app removes the icon.

### Preview 8 changes

- The toolbar pairs text with line icons. Project, Edit, Inspect, Themes, PNG and Math help use rounded menus with grouped commands and hover highlights.
- Menus open on the side with more room. They leave a 12-point gap inside the window and the active monitor’s Windows work area. When Windows reports the full monitor as usable, GenBrot reserves extra space for an auto-hidden taskbar.
- Scroll inside a long menu to reach the last command. Press Escape or click outside to dismiss it.

### Preview 7 changes

- In **Explore**, check the pan target below the sliders. Drag the canvas, click opposite sides of a rail and try a slow drag through the centre. During playback, use **Return to live to pan**. Undoing an unrelated edit keeps your chosen links and pan reference.
- In **Animate camera**, edit A and B on the canvas and use the zoom buttons. The original drag scale stays fixed even if a warning changes the layout. Press Escape to cancel.
- Play a clip in **Sharp** mode. The last completed full frame stays visible while work continues. Diagnostics show the requested, rendered and displayed source frames and display age.
- Drag a formula diamond or the **Move to frame** number for a camera or effects key. Formula commands pause playback at the selected frame. A preset saved with **Include camera move** stores timing, repeats and palette speed even for a single play.
- Open **Compare source and draft poses** under **Animate camera**. Hover for rotation, tilt, lens, zoom and blend. Gold ticks show key times missed by the sampling grid. The draft planner checks returning camera moves. Check the achievable duration before stretching a short clip.
- Loop replacement now uses frame 1 for travel estimates, comparisons, effects playback and export. Review the selected codec, estimated buffers and processor details before starting an export.
- **Save recovered MP4 as…** decodes the complete video track with the configured FFmpeg by default. Untick the check to make a structurally checked copy without decoding it. The original stays in place in either case.

### Checkpoint compatibility

Custom formulas handle scaled logarithmic sums and flag unsafe intermediate offsets. For custom formulas and multi-key tracks, finish older checkpointed exports with the version that created them or use a new output name. The new renderer revision keeps incompatible pixels separate.


### Preview 6 changes

- **Camera and effects keys** show the target timestamp. Pressing a key control pauses playback. After removing a key, use **Undo** in the notification to put it back. Pose insertion keeps values within their slider limits.
- **Count camera poses** reports the distinct sampled transforms in a forward pass. The count excludes a fully replaced endpoint. The loop blend summary shows the affected source frames. Shortening a camera move keeps enough frames for visible travel.
- Sharp mode holds the last image at its existing scale during a zoom. Adaptive playback learns from moving jobs. The pan, zoom and coordinate controls use the release position and cancel on focus loss.
- Custom formulas such as `log(1+abs(c)^2)` use stable double-precision evaluation when needed. Spatially uniform expressions use a single CPU result per strip. Check the precision warnings for the current scene and the sample frames in video review.
- In **Video export**, compare the source and draft durations. If the draft needs extra time, **Stretch timeline to fit draft** lengthens the full project at the selected frame rate. Use Undo to restore the original timing. **Draft MP4** alone keeps the project's timing unchanged.
- The review shows the final name, dimensions, codec and sampled precision alongside **Start export**. Recovery checks the MP4 for a video track and media data. Preview 7 also offers FFmpeg verification.

### Try the new camera controls

- **Explore → Live** shows what A and B follow. Click either label to capture or release that point. Unpinned A follows the live centre. Unpinned B uses A and the video zoom change.
- Capture both points and enable **Move camera path with preview**. Choose **Neither**, **A**, **B** or **Both**. Drag the image or adjust a pan slider. The selected captures move by the same amount and keep their zoom. Undo reverses a whole drag and restores the link selection. Linking is local to this session and starts off when you open a project.
- **Animate camera** shows the minimum duration in seconds and frames. With only B pinned, the start already follows the live centre. Pin A for **Reframe move here**. A forward blend replaces the last frame with the first. Choose ping-pong to see both endpoints.
- If a timing edit places several keys on one frame, choose the exact key by timestamp in **Camera · advanced** or **Effects**. The preview still samples the export frame.
- Under **Detail**, turn on **Live render diagnostics**. Hover over the requested and displayed sizes for exact coordinates. Compare frame age, camera lag, resolution, processor and precision. **Compare centre crop** in the frame inspector compares CPU and GPU at export scale using the central 384 × 256 pixels or the entire frame for smaller outputs. This renders only the intersecting rows.
- **Unlock all** changes local randomisation preferences. Use **Release holds** to remove levels stored with the project. A variation keeps the animation timing it had when generated. Applying a variation keeps compatible captures.

### Rendering and export

1. In **Detail**, select **8K**. Run **Benchmark CPU + GPU** with the image stationary. Compare three warm calculations per processor and choose the recommended processor for that view. **Benchmark at startup** repeats the comparison once per launch. It leaves your processor selection alone.
2. Select **Fast → Adaptive playback**. Try **30 fps** and a **640 px** minimum moving edge. The app adjusts the temporary image to measured work, up to 3840 pixels on the long side. Pausing restores full detail. **Sharp** keeps the selected resolution throughout. The status bar shows the rendered resolution, preview latency and live sample memory. Hover for details.
3. In **Animate camera**, try **Zoom out** at overview. Return to live, pan, then select **Reframe move here** to move the captured path. **Include camera move** is on by default in saved presets. It retains zoom, captures and looping alongside timing. Save a project to keep the full editor and export settings.
4. In **Video export**, choose **8K** and **HEVC · NVIDIA** to test the hardware encoder. The preflight check runs the chosen encoder at the output size. If it fails, GenBrot tests software H.264 and pauses for review, including queued jobs. NVIDIA automatic quality maps to software CRF 20. Use H.264 for wider player compatibility. Check the estimated buffer sizes before a long export. Encoding, other processes and drivers affect actual memory use.

Custom formula checkpoints and animations with multiple active camera or effects keys from earlier previews can require a fresh output name. This prevents mixing results from the old precision rules into the new output. The existing frames stay on disk.

### Camera paths and live detail

Open **Animate camera → Edit camera path on canvas**. Drag A or B to move a capture. Dots show equal time intervals. Rings mark offscreen centres and the visible line follows the actual path. The original path stays faintly visible while dragging. Press **Esc** to restore it. A red ring marks a blocked edit. Resolve pending precise coordinates before creating captures. Select **Play path** to preview the captures. **Done** exits path editing and restores canvas navigation. **Apply and play** creates a new quick move and replaces the captures.

**Follow zoom towards target** is enabled for new projects. It favours panning when the field is wide and preserves small offsets near a deep target. Older projects initially retain their saved trajectory. **Video export** lets you change the setting for either path. Centre travel reports pixels per frame at the output resolution, including the active lens. The live peak estimate samples the path in output order, including the return leg and repeat seam. Preflight checks every distinct transition and warns above one quarter of the image height. Rotation and zoom around a stationary centre can still produce substantial motion at the edges.

Enable **Detail → 1:1 canvas loupe** and hover over a finished frame to inspect source pixels. During Sharp live renders of at least one megapixel with static colours, full-width tiles prioritise high-contrast regions from the previous frame. The initial view starts near the centre. This preserves horizontal effects across tiles. Video exports and final images keep the full sample grid.

**Effects → Release holds** clears held levels independently of local randomisation locks. Individual channels also have **Release hold**. Posterise blends neighbouring palettes. RGB separation uses fractional pixels at small strengths.

Preflight checks for a busy checkpoint folder. Damaged resume metadata can be backed up and repaired on a worker with progress and cancellation. The queue rejects output names that would turn another output file into a folder. Recovery thumbnails follow the saved timeline camera, colours, formula and loop blend. Keep the build that began an unfinished export if the new renderer requires fresh checkpoints.

### Quick camera moves and 8K

Open **Animate camera** above Explore, pick a move and select **Apply and play**. Try Spin + zoom with one turn and 8× zoom. Set the forward duration there or in Video export. The timeline opens automatically. Scrub to inspect a frame, then use **Back to live** to reframe. The chosen move uses the existing video and camera settings, so it also works with FFmpeg.

- **Spin** and **Spin + zoom** support clockwise and anticlockwise turns. **Zoom in** and **Zoom out** change the main view magnification, with optional easing. The start moves inside the available range when necessary. For example, zooming out by 8× from the overview starts at 8× and ends at 1×.
- **Orbit** swings the rotation and tilt. **Push + return** pulses the lens. Set the number of cycles per forward pass. Very short clips gain enough frames to show the movement. Repeat, ping-pong and loop blend remain in force.
- Applying a move replaces camera captures and automation. Existing camera keys are paused and can be re-enabled under **Camera · advanced**. Formula and effect tracks stay in place. Undo restores the previous camera setup. The choices in the quick controls are a draft. Use **Apply and play** after changes. Duration edits apply directly.
- Select **8K** separately under **Detail**, **PNG → 8K UHD** and **Video export → Resolution**. Use Sharp for full preview detail. Watch the actual frame size in Preview diagnostics. Rendering at 8K can be slow.
- **Sharp** is the default motion quality. It renders the selected preview detail during navigation and playback, keeping the last image at its existing scale while new zoom detail arrives. **Fast** trades detail for responsiveness. Choose either in **Zoom settings** or **Detail**.


This local build reads project formats 1 and 2 and saves format 2. Use **Save As** to keep an older project compatible with 0.5.0. Older releases reject format 2 before editing. The title bar and **Project** menu identify the preview, and the recovery browser shows the project format.

Open **Twilight.mandelbrot** from the Windows preview folder or [the example project](examples/Twilight.mandelbrot) in this checkout. Press **Play** to preview a five-second camera move. Use the Camera and Effects lanes to seek. Open the matching sidebar to edit the selected key. The GPU option falls back to CPU when needed.

## Previous release 0.5.0

- **Detail → Preview diagnostics** shows the requested resolution, render target, actual frame, sampling and limiting factor. Hover over the pixel dimensions under the canvas for a quick summary. Ping-pong avoids allocating a second frame for an inactive blend. Very thin View PNGs may use a slightly shorter long side to preserve framing.
- **Inspect → Compare CPU / GPU → Highlight differences in pink** marks differing pixels on both previews. A single mismatch can light a whole overview pixel. Check the 1:1 loupe to see the original colours. GPU fallback leaves the overlay unavailable.
- **Timeline** shows evaluated slider values beside the track names. Hover for the full value and source frame. Highlighted keys on one track share a frame after retiming. Move them apart or increase the frame rate. Repeated and reverse passes share source frames.
- **Project \*** marks unsaved edits. **Recover autosave** lists the most recent files first with UTC timestamps and approximate, low-iteration scene thumbnails. A missing preview can mean an unfinished formula. **Recover copy** leaves the original alone. **Browse recovery files** still opens the native picker.

## Run

GenBrot checks GitHub for releases once at startup. Turn this off under **Project → Check on startup** or use **Project → Check for updates** at any time. Preview builds include newer previews and stable releases. Stable builds only offer stable releases. The check sends no project data.

**What’s new** shows both versions and the release notes. On Windows x64, choose **Download update** to check the ZIP against GitHub’s SHA-256 digest. GenBrot is unsigned. The checksum verifies the downloaded bytes against the release metadata. Choose **Install and restart** once you have saved changes and finished exports. **Later** keeps a verified download in memory until you quit. Reopen **Project → Check for updates** to finish.

The updater replaces only the running executable at its existing path, preserving shortcuts, projects and preferences. It keeps the previous executable in a neighbouring GenBrot-backup folder and attempts to restore it if the new process cannot start. For read-only folders, missing digests or the full package with updated documentation and examples, use **Save ZIP** or **Release notes**.

On x64 Windows, download the ZIP from the [latest release](https://github.com/cantwalkwontrun/GenBrot/releases/latest), extract it and open `GenBrot.exe`. Video export requires FFmpeg. You can explore fractals and save PNGs without it.

To build from source with a recent Rust toolchain, run

```powershell
cargo run --release --locked
```

Select **CPU** or **GPU** under **Fractal processor** in **Detail** or **Video Export**. The selection applies to the live canvas and video frames. The canvas reports the processor that rendered the image, including the reason when the GPU selection falls back to the CPU. Choose the FFmpeg encoder separately. PNG export is built in.

## Appearance

Open **Themes** for 14 colour schemes with mirrored backgrounds. Use **Background opacity** to set the strength of the pattern and **Tabbed sidebar** to group the controls. The arrow icons at the top of each sidebar collapse and reopen it. They stay in place while you scroll. Changing theme keeps your layout. Narrow windows show one side at a time. Confirmation dialogues, export checks and track mapping follow the theme. The operating system provides the file pickers.

GenBrot reads the existing Mandelbrot Studio preference, recovery and preset folders. Headings use the bundled [Chakra Petch SemiBold](https://fonts.google.com/specimen/Chakra+Petch) by Cadson Demak under the [SIL Open Font License](assets/fonts/OFL.txt). Windows uses installed Roboto and Roboto Mono for controls and text, with the bundled UI fonts as fallbacks. The [02A Silk icon](assets/GenBrot.svg) and [wordmark](assets/GenBrot-logo.svg) use nested Mandelbrot contours. Click the header logo or choose **Project → About GenBrot** to view the installed version. Windows uses the [multi-size icon](assets/genbrot.ico) with a [simplified contour](assets/GenBrot-small.svg) at small sizes.

## Camera and effects

Open **Camera · advanced** above Explore to rotate, tilt or magnify the fractal plane. Lens zoom multiplies the main zoom. The centre coordinates stay fixed, and you can still drag and zoom under the pointer. **Automate camera** adds a repeating sweep, tilt swing and push. Set **Cycles** for the number of sweeps and **Full turns** for a continuous spin over the clip. Negative turns reverse the spin. **Shortest rotation between keys** crosses the angle boundary using the shorter arc. Forward automated loops omit the repeated endpoint. Explicit keys keep both endpoints. The effective zoom readout includes lens zoom and automated push. Choose **Open timeline** and press **Play** to see the motion.

In the Colour sidebar, open **Effects**. Combine any of 12 looks and adjust their strength. **Mix** blends the entire stack with the original image. Under **Individual effects**, editing a slider overrides that channel across look changes. A label identifies each manual, randomised or held level. **Use look value** resets that level. **Use look values** resets the whole stack. **Clear all** disables the stack and clears the levels and looks while retaining keys. **Ctrl+E** toggles the effects without resetting them. Grain hold is measured in source frames. The same frame always uses the same grain pattern.

Each panel has a group roll. **Edit → Randomise camera and effects** rolls both groups in one undo step. Padlocks exclude settings from group rolls. **Lock all** followed by unlocking a few settings is useful for exploring variations. Clicking a die changes only that setting, even when locked. Locks are saved in local preferences. Undo, redo and manual edits leave the locks in place.

To animate a lens or effect stack, choose **Key live sliders**, scrub to another frame, set the sliders and add another key. On an active track, **Insert current pose** samples the interpolated values before camera automation. Adding a key can change the easing on either side of that frame. Camera keys store rotation, tilt and lens zoom. Effect keys store all 15 resulting levels and Mix together. The numbered buttons jump to saved keys. Select **Edit selected key** to change a single stored field. **Use live** copies just that field from its slider. **Load key** copies all stored values to the manual sliders. **Move to frame** retimes the selected key. If changing FPS puts two keys on one frame, select the exact timestamp in the sidebar and move it to an empty frame. Untick **Use keys in playback and export** to audition the manual sliders without losing keys. Camera automation runs on top of the recorded lens and existing start and end coordinates. Projects and presets retain these settings. Older projects open with the original lens and effects off.

## Palettes and colour-vision previews

In **Colours**, type a name or a family in **Find palette** and open the palette list. Select a star to pin a palette and use **Favourites** to filter the list. **Create palette from current** copies the gradient into editable stops. Enter a unique name and select **Save copy** to add the gradient to your local library. Projects retain the actual colours even on a computer without your library.

Choose **Protanopia**, **Deuteranopia**, **Tritanopia** or **Greyscale** for an approximate colour-vision preview of the swatches and canvas. **Original colours** resets the view. PNG, inspector and MP4 output always use your chosen colours.

## Controls

- Drag the image to pan. Both sliders track the live camera and stay in position after release. Adjust either slider independently and snap across the midpoint to zero that axis. **Centre pan** returns to the exact starting coordinates. **Set centre here** makes the current view the new midpoint without moving it. Zooming, applying precise coordinates and loading a location also establish a new midpoint. **Camera · advanced** shows the offset in view heights, accounting for lens rotation, tilt and magnification. Captured animation endpoints stay pinned unless you link them to pans, edit them or use **Reframe move here**. Scroll or pinch over the image to zoom towards the pointer. **Zoom settings** adjusts sensitivity and smoothing. Set smoothing to 0 ms for an immediate response. Sharp motion can skip frames on slower renders.
- Set the logarithmic zoom with the slider or the `10^` number. As the zoom increases, the slider's range expands. Magnification is relative to the initial image height.
- Choose a preset from **Jump to a location**. All nine original deep samples use coordinates published with v6.1.0; demanding locations may require increasing the iteration slider.
- Increase **Iterations** to reveal detail in difficult regions. Choose **Detail → Preview resolution → 8K** for 7680 × 4320 even on a smaller display. Fixed 1080p, 4K and 8K previews use a 16∶9 live frame. Timeline frames fit inside that resolution while preserving the video aspect. These choices last for this session and the image scales to fit the window. **Canvas** restores the adjustable 25% to 200% scale, initially 100%. Higher settings and antialiasing increase render time.
- Adjust the antialiasing slider to choose from 1×1 through 8×8 samples per pixel.
- Browse 48 palettes in six groups with gradient previews. Change the palette, shift, band density, brightness or interior colour without recalculating the fractal. **Create palette from current** lets you add, remove, and edit colour stops using RGB sliders. **Animate colours** rotates the cached palette; its speed slider sets cycles per second, with zero stopping the movement.
- Open **My saved presets** to name and save your current coordinates, palette and detail settings for reuse. Camera and effect animation presets retain duration and frame rate. Loading a preset replaces the previous export captures and zoom change with the saved move. Presets without a move clear both. On Windows the preview reads the previous presets until the first library edit, then uses `%APPDATA%\Mandelbrot Studio\presets-v2.json`. The earlier library stays intact.
- Open **Precise coordinates** to paste decimal real and imaginary coordinates and apply them. Drag the **↔** handle next to either value to adjust it at the current zoom; the sensitivity slider controls how far it moves per pixel. Unapplied text is preserved until applied or replaced with **Use current**.
- Pause playback and wait for the finished preview. **PNG → Save displayed image** saves that exact frame, including its colour phase. **PNG → 8K UHD** selects 7680 × 4320 with a centred crop. **PNG → High-resolution PNG** also offers 4K, 8K, 12K and 16K presets or a longest-side slider up to 16,384 pixels. Check the resulting width and height on **Render and save**. With **View** selected, live views use the preview aspect ratio and timeline frames use the video aspect ratio.
- For prints, choose **Square**, **5:4**, **4:3**, **3:2**, **A-series** or **16:9**. Use **Portrait** to swap the sides. Move the crop with the alignment slider. The highlighted rectangle shows what will be rendered. The size in centimetres assumes 300 dpi. This crop only affects the high-resolution PNG, leaving the camera and any animation keys intact.
- PNGs go to `Pictures\GenBrot`. High-resolution export calculates the deep-zoom reference orbit once per view, then renders the fractal in strips and honours the captured antialiasing, palette, timeline blend and CPU or GPU selection. The toolbar shows progress. Click the percentage button to cancel. The file appears at its destination only after a successful write.

The preview may use fewer iterations than the requested final render. Rapid changes cancel obsolete work. Rendering is paused when the window is minimized; it resumes when restored. The settled preview supports up to 7,680 pixels on the longest side and 33,177,600 pixels in total. The graphics adapter texture limit can reduce this size. A 384 MiB sample budget per live render limits antialiasing or loop blends. Fixed resolution prioritises pixel count and reduces preview sampling where necessary. Canvas scale prioritises sampling. High-resolution PNG and MP4 exports retain their selected sampling. Check the actual resolution under the canvas. In Fast mode with adaptive playback off, standard wheel navigation uses up to 960 pixels on the longest side. Deep zooms and custom formulas use smaller temporary images.

## Create a fractal formula

Expand **Formula editor** and enable **Use custom formula**. **Initial z** defines the starting value for each pixel. **Next z** defines the expression applied at every iteration. For example, choose **Julia** or enter `c` as **Initial z** and `z^2 + complex(a, b)` as **Next z**. The editor creates sliders for `a` and `b`. Open **Slider ranges** to set their minimum and maximum. If a parameter briefly disappears while you type, reusing its name restores its value and range. The editor remembers up to 64 recently removed names. Only active sliders are saved with a valid formula. Loading another formula or restoring a project clears this temporary history.

Use `c` for the pixel's complex coordinate, `z` for the current value, `prev` for the previous value and `n` for the iteration starting at zero. In the initial expression, `z` and `prev` are zero. The editor supports `+ - * / ^`, parentheses, scientific notation, constants `i`, `pi` and `e`, and the functions shown under **Formula syntax**. Up to eight other names become real-valued sliders. Write `a + b*i` or `complex(a, b)` to build a complex parameter from two sliders.

Both CPU and GPU define `arg(0)` as zero, including signed complex zeros. Complex `log` and `sqrt` use their principal values. [Complex function reference](https://docs.rs/num-complex/0.4.6/num_complex/struct.Complex.html)

The canvas refreshes as you type and drag. It keeps the last valid image when an expression is incomplete and highlights the error in the editor. The **Escape radius** slider sets the threshold for colouring escaped pixels. Julia, Multibrot, Burning Ship, Tricorn and Phoenix Julia are among the starting examples. **My saved presets** saves the expressions, parameter values and ranges along with the view and colours.

Open **Formula generator** to choose a Mandelbrot or Julia setup, a power, an orbit transformation and optional feedback from the previous step. For Julia you can also set the real and imaginary parts of the added constant. **Generate formula** puts the resulting expressions in the editor and renders them on the canvas. Hover over the controls and examples for short explanations, or open **Math help** for a walkthrough of how pixels get their colours.

Custom formulas support magnification up to `10^10`. Select a built-in location or turn off **Use custom formula** to return to the Mandelbrot renderer.

Open **Variation gallery** to render six thumbnails from the active custom formula. The built-in Mandelbrot view starts the gallery with a Julia formula. Set **Seed** and **Strength**, then click **Generate**. The same base, seed and strength reproduce the same slider values.

Click a thumbnail or its caption to apply it. Hover over the image to see its parameters. The square pin at the top left keeps a variation when you generate another set. Click it again to unpin. The save icon at the top right adds the variation to **My saved presets** without changing the canvas. The fixed-size window shows three rows. When pinned variations add more columns, use the arrows to browse them.

## Save and recover a project

Open **Project** to save or reopen a `.mandelbrot` file with the precise view and camera captures, formula draft, palette, timeline, playhead, render processor and video settings. Use **Project → Recover autosave** to choose a recent recovery file. Windows stores each editing session separately under `%APPDATA%\Mandelbrot Studio\Recovery`. Opening another project, loading a saved preset or closing a window with unsaved edits offers Save, Discard and Cancel. Autosave validates recovery data before replacing the last good copy. If another window changes the same project, use **Save As** with a different name to keep your own version. A small .lock file beside each saved project coordinates writes between windows. Projects use the FFmpeg executable configured on the current machine.

### Editing and recovery

**Edit → Undo** and **Redo** cover the last 48 project edits. Use Ctrl+Z and Ctrl+Y outside text fields. One slider drag counts as one edit. Scrubbing alone does not fill the history. Opening a different project starts a new history. Undo can restore the editor state before loading a preset, but it does not delete exported files or change the saved preset library.

Autosave stores unfinished coordinate text separately from the last valid view. Select **Apply** to use the draft or **Use current** to replace it with the current centre. Setting live colour speed to zero keeps the visible palette phase for saved projects, presets and the start of a video.

If an example, generated formula or gallery choice replaces a formula with keyframes, choose which tracks to transfer. **Keep matching names** connects tracks with identical names. Check the meaning of each variable before applying. **Detach all** starts the new formula without animation. **Edit → Remap keyframes** lets you change assignments after typing a rule. A diamond and frame value identify sliders overridden by keyframes.

## Animate formula parameters

Use **Timeline** in the top bar. Press Tab to focus a track, Left or Right to select adjacent keys, and Home or End to jump to the first or last key. A ring marks selected diamonds. Selecting another track by its label clears the previous selection.

1. Load or create a formula with named parameters and open **Timeline**. Each parameter has its own row.
2. Scrub to a frame and select a row. Drag its value slider to set a key there. **Add key** holds the interpolated value at that moment. **Key live value** copies that slider from the Formula editor, and **Key all live values** captures every live parameter together.
3. Click a diamond to jump to it or drag it to move it. Hold **Ctrl** or **Shift** while clicking to select several diamonds, then drag any selected diamond to move the group. Use **Undo** and **Redo** to step through edits. Set **Linear**, **Ease in/out** or **Hold** as the track default. Use **Segment** on the selected key to change how it moves towards the next key.
4. Scrub or press **Play** to see the animation on the canvas with the export's camera path, palette speed and aspect ratio. **Back to live** returns to the editable view. Playback may skip frames to keep up with the clock when a formula is slow to render.

Set duration and FPS under **Export video**. Keys keep their relative place in the clip when you change those settings. If a key falls between frames, selecting it previews the nearest output frame. The slider still edits the exact key, and **Frame value** shows the value used by the preview and export. Save a named preset to keep the formula, its keys and the timeline's timing together.

## Inspect a frame

Set the output resolution, detail and timing under **Export video**, then move the playhead. **Inspect → Full-resolution frame** renders the chosen frame with the exact camera, formula parameters, palette and sampling settings used for export. It works without FFmpeg. The inspector keeps a still of that frame until you render again.

Enable **1:1 loupe** in the frame inspector to sample the original RGBA pixels at one image pixel per physical display pixel. Hover over the preview to move the loupe and click to pin the centre. In comparisons, both views sample the same location.

**Inspect → Compare CPU / GPU** renders both versions in sequence. Click a feature to centre both images there, use **Detail** to magnify the same region and **Fit** to reset. The percentage measures pixels with any colour difference across the whole image. If GPU rendering needs CPU fallback, the inspector shows why. **Save full PNG** saves a full frame at output resolution even when magnified. In **Compare centre crop**, **Save crop PNG** reports the actual crop dimensions. Use **Full-resolution frame** for the entire output.

## Export a video

1. Select **Export video** on the top bar. Your current palette and interior colour are captured when you start the export.
2. For a colour animation or a zoom around the current centre, leave the camera captures clear and adjust **Zoom change** and **Colour speed**. Zoom change is in powers of ten; colour speed is in palette cycles per second and can be negative.
3. For a custom camera path, navigate to the desired start and select **Capture start**, then navigate to the desired end and select **Capture end**. The video interpolates the exact stored coordinates and zoom between them. **Clear start** or **Clear end** switches that endpoint back to its default.
4. Set **Forward duration**, FPS, **Repeat count**, **Ping-pong**, even output width and height, encoder, quality and encoder detail. Iterations and antialiasing match the live view by default; clear **Match live iterations and antialiasing** to set separate export values. **Copy live detail settings** also copies the current colour-animation speed.
5. Check the FFmpeg executable and output path, then select **Export video with FFmpeg**. FFmpeg is found on `PATH` by default; you can also enter the path to `ffmpeg.exe`. Output defaults to `Videos\GenBrot`.
6. Before encoding, the app tests a frame with the chosen FFmpeg encoder, checks free space and shows the destination, frame count and checkpoint compatibility. GenBrot checks every custom formula source frame for precision problems before encoding. GPU checks use a small sample at the requested scale on the first, middle and last frames. Detail and processor requirements can change between those samples. Review the settings and choose **Start export**.

**Repeat count** sets the total number of plays from 1 to 20. Forward repeats jump back to the start, so choose matching endpoints for a seamless loop. **Ping-pong** reverses the camera, colour and formula motion without repeating the turning frames. Four frames played twice become `A B C D C B A B C D C B`. The controls show the resulting duration and frame count. These repeats are encoded into the MP4 and work in any player.

Use **Target length** and **Fit to duration** to find the closest whole-frame timing for the selected FPS, repeat count and ping-pong setting. The complete video readout shows the actual duration. The minimum is one source frame and the maximum forward pass is 300 seconds.

Select **Inspect loop and effects** to compare the last two and first two output frames. GenBrot identifies adjacent duplicates and can highlight differences between the two middle images in pink. **Play effects at export speed** shows time-dependent effects on a fixed, reduced first frame. For moving geometry, use timeline playback or an MP4 draft. Drafts use the source effect clock. When a short move requires more time at the reduced frame rate, the camera, colour and effects clocks stretch together. **Loop blend** eases the last frames of a forward pass into the first image. At zero frames it leaves the ending unchanged. The blend is a crossfade and can show both images during the transition. Ping-pong bypasses it. Checkpoint files contain original frames so you can adjust the blend and reuse them.

Scrub the full sequence on the timeline. Editing a source key affects every repeat. Saving the project preserves your position including the repeat and direction. With checkpoints enabled, repeated plays reuse the same forward frames.

The storage figure is the uncompressed size of all checkpoint pixels. PNG compression, previously saved frames, filesystem overhead and the final MP4 affect actual space requirements. Both draft and final exports need a valid MP4 path.

With a custom formula active, export uses the formula and keyframes at the moment you start the job. Any parameter with no keyframes uses its live value. The video uses the same interpolation as the timeline and renders every frame at the chosen quality and dimensions.

- **Draft MP4** targets 854 × 480, up to 15 FPS and one sample per pixel. For very wide or tall clips, **Fit draft with black bars** keeps the full view within that size by padding the shorter edge to at least 64 pixels. Clear this option for a larger draft without bars. The check before export shows the output and image dimensions. The first draft uses a separate filename ending in `-draft.mp4`. Name collisions use numbered suffixes. The full-resolution export keeps its own settings.
- **Estimate time** measures up to three frames at the selected settings. Adding FFmpeg encoding and writing checkpoints increases the total time.
- Enable **Save frame checkpoints** before starting a resumable export. **Pause export** keeps the completed lossless frames in a `.mp4.frames` folder beside the output. New checkpointed exports include `resume.mandelbrot` with the original camera, formula, animation and export settings. Choose **Resume original export** and open that file to continue while keeping your current edits open. GenBrot checks the renderer revision and a CRC32 covering the render settings, source frame number and decoded pixels. Missing, damaged or swapped frames are recalculated. Preview 7 updates the renderer revision for custom formulas and multi-key camera or effect tracks. Finish older checkpoints using the build that created them or choose a fresh name. Preflight checks the saved resume project separately from the frame checksums. If the frames match but the resume project is unreadable, choose **Back up and rebuild resume project** to keep a .bak and regenerate the metadata from the matching project. Select **Fresh render under new name** to keep the previous files and start again using the captured settings. Save edited projects outside the frames folder. **Save As** protects the resume file and export metadata. Checkpoints stay on disk after export and can take considerable space.

The app supports H.264 via FFmpeg's `libx264` software encoder or `h264_nvenc` NVIDIA encoder. NVIDIA HEVC uses `hevc_nvenc` with the hvc1 MP4 tag. If the selected hardware encoder fails preflight, the app tests software H.264 before proceeding. The encoder must be available in the selected FFmpeg build; NVIDIA encoding also requires a working supported driver and GPU. Lower quality numbers mean higher quality, except NVIDIA's value `0` selects its automatic setting. Output uses the widely compatible `yuv420p` format and has no audio.

Exports continue when the window is minimised and stop when the application closes. Choose **Generate a new output name** to make a second video with the same settings. New videos default to 1920 × 1080. Select 720p, 1080p, 4K or 8K, or choose even dimensions up to 7680 × 4320. The maximum is 120 FPS and 300 seconds per forward pass. You can use up to 8×8 sampling at 8K. This computes over two billion samples per frame, so try **Estimate time** before a long export. FFmpeg checks the selected encoder at output resolution before starting.

Preview, video, PNG and inspector jobs share a 1536 MiB sample budget. Large frames use strips of up to 64 MiB of samples. Colour-only animations can reuse a fixed sample field up to 128 MiB. Larger fields are recalculated in strips. Final RGBA pixels, display textures, checkpoint images and FFmpeg need additional memory.

### Checkpoints and recovery

Enable **Save frame checkpoints** and use **Inspect current checkpoints** or **Scan queued checkpoints** while exports are idle. Scans decode the original saved PNGs and check each frame against the manifest and its checksum. Results show verified, missing and damaged frames and how many source frames still need rendering. The scan can be cancelled. Incompatible settings are reported separately. Encoding still runs for every output frame.

If another file takes the output name while a movie is rendering, GenBrot preserves the finished MP4 in the output folder. **Save recovered MP4 as** copies it to a fresh path without another encode. Keep the displayed recovery path if you plan to close the app. The original recovery clip stays on disk.

### Export queue

Give each output a separate filename. Select **Add to queue** to capture the current scene, camera, animation, encoder and rendering settings. Continue editing, add further snapshots, move a job up or remove it. **Run queue** starts the waiting jobs in order as soon as the current worker becomes idle. Each job checks its destination, space, checkpoints and encoder immediately before starting. A conflict or uncertain disk space prompts for review. Open **Queue results** for the session summary, timings and outcomes. **Retry in queue** requeues a failed, stopped or skipped snapshot using the current FFmpeg executable. Choose **Run queue** to start a paused queue. Results stay available until cleared or the app closes.

**Pause after current** holds waiting jobs without interrupting the active one. The queue holds up to 64 waiting jobs in memory for this session. Closing the app clears waiting jobs. Use frame checkpoints to resume interrupted exports and save projects to keep settings between sessions.

## Precision and performance

With GPU selected, the zoom controls show the estimated single-precision limit for the canvas. Export controls show limits at the start and end of the camera path. Larger output sizes and higher sampling can make the switch to CPU occur earlier. Formula and hardware limitations can also trigger fallback before the indicated zoom.

The CPU uses double-precision iteration at lower magnifications. For the built-in Mandelbrot at `10^9` it switches to a reference orbit computed in 832-bit fixed-point arithmetic, with double-precision perturbations and rebasing for each pixel. Coordinates retain their fixed-point precision while panning and zooming. The built-in zoom control reaches `10^200`.

The GPU runs the fractal iterations in a WebGPU compute shader at single precision, which can change fine boundary details. GenBrot simplifies direct cancelling offsets such as `(c + a) - a` before evaluation. It compares intermediate offsets against sample spacing, falls back to double precision or warns when the CPU would also lose detail. This check cannot certify every possible custom expression. The CPU evaluates expressions made solely of parameters and constants in double precision before sending their results to the GPU. The app falls back to the CPU when a result needs extra precision, the pixel spacing requires more precision, the iteration limit exceeds 8192, or hardware compute is unavailable. Resolution, antialiasing and zoom all affect when that fallback occurs.

At large coordinates the CPU can evaluate a translated pixel term such as (c - 999999) relative to the centre before converting to double precision. If the expression cannot distinguish adjacent pixels, lower the zoom or rewrite the term relative to the centre.

This is an experimental deep-zoom implementation. Finite precision, floating-point perturbations, a single reference, and a finite iteration limit can still produce errors or missing detail. Rebasing reduces a class of problems but does not prove every pixel is correct; there is no automatic multi-reference glitch repair. Some deep locations will need much more time and a higher iteration limit than the interactive preview. The original v6.1.0 uses a 1000-bit MPFR reference, a 500,000-iteration limit, an approximate iteration-skipping scheme and 8×8 supersampling; this app supports the same maximum iteration setting but does not claim equivalent speed or image quality at its deepest presets. See [RESEARCH.md](RESEARCH.md) for the mathematical and implementation comparison.

## Verification

The standard suite runs headlessly. Running all tests, including ignored tests, requires FFmpeg with libx264 on PATH and a hardware compute adapter. The full suite includes escape-threshold comparisons, checkpoint compatibility, UI interaction, settings persistence, export preflight and cancellation checks.

```powershell
cargo test --release --locked
cargo test --release --locked -- --include-ignored
cargo run --release -- --render-sample overview.png
cargo run --release -- --render-sample deep.png deep
cargo run --release -- --export-test sample.mp4 zoom
cargo run --release -- --render-sample julia.png julia
cargo run --release -- --compare-renderers
cargo run --release -- --export-test formula.mp4 formula gpu
cargo run --release -- --export-test draft-example.mp4 formula gpu draft
cargo run --release -- --export-test loop.mp4 zoom gpu repeat blend checkpoints
```

Use a new .png filename for each sample. Invalid numeric arguments are rejected. The sample commands run without opening a window. The tests compare selected perturbation results at `1e-100` and `1e-180` offsets against independent high-precision per-pixel iteration, check precise coordinate handling and cursor-centred zooming, and verify cancellation. These are useful checks, not exhaustive proof for every deep location.

## Licence

GenBrot is available under the [MIT License](LICENSE). Copyright © 2026 GenBrot contributors. Bundled fonts and third-party components retain their own licences. The Windows package includes Third-party notices.txt and [Chakra Petch’s SIL Open Font License](assets/fonts/OFL.txt). FFmpeg is installed separately.
