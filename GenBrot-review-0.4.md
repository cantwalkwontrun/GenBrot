# GenBrot review, 14 December 2026

Three independent reviews covered rendering, export, and the interface and project state. The baseline was Windows release 0.3.2, commit `b496b4e`. The local 0.4.0 build includes the changes below. The reviews used source inspection, arithmetic checks and headless tests. They did not test every native Windows interaction or graphics driver.

## Follow-up in 0.4.2

| Issue | Change | Regression checks |
| --- | --- | --- |
| A copied PNG and its matching CRC could impersonate a different source frame. | The checksum covers the render manifest, source index and decoded RGBA bytes. Both the checkpoint format and renderer revision are now 3. | Moved pairs fail verification across slots and scenes. Unchanged source frames remain reusable after encoder changes. Earlier manifests are rejected and preserved. |
| Signed fixed-point shifts made positive and negative centres round differently. | Round the magnitude to nearest with ties to even, then restore the sign. | Opposite centres at ±0.3 have identical escape classifications at radius 0.3. Tests also cover exact half steps, a mantissa carry and deep decimal inputs. |
| CPU and GPU disagreed on the argument of signed complex zero. | Both processors return zero when both components are zero. | Four sign combinations match on the CPU and hardware GPU, including the original negative-zero recurrence. |
| A temporary edit could reset parameter values and ranges. | The editor retains the last 64 removed sliders by name during editing. A formula load or project restore clears that history. | Julia sliders survive temporary removal, invalid input, reordering and subsequent edits. A new formula starts with its own settings. |
| Extreme draft dimensions could stay at full resolution. | Drafts use optional black bars to fit within 854 × 480. Final export dimensions are unchanged. | Wide and tall 60:1 tests encoded and decoded 840 × 64 and 64 × 480 H.264 drafts. Raw pixel tests check both the padding and active image. |

For projects with existing checkpoints, use a fresh output name in 0.4.2. To finish a previous render from its existing frames, use the original renderer version.

## Changes in the local build

| Area | Baseline and change |
| --- | --- |
| Preview | The settled cap was 1600 × 1200 at a default 80% scale. The new default is 100%, adjustable up to 200%. The preview respects the adapter texture limit, 33.18 million pixels and an approximately 384 MiB sample budget per live job. Standard Mandelbrot navigation now targets up to 960 pixels on the longest side, previously 420. |
| PNG | A separate renderer evaluates strips in full-image coordinates. It supports up to 16,384 pixels on the longest side with a 64 MiB sample target per strip. The UI preserves the displayed colour phase and offers progress and cancellation. A simulated write failure now leaves the original file untouched. |
| Video and inspection | Presets up to 7680 × 4320 replace the 4K ceiling. A 3840 × 64 frame previously caused an egui debug panic on a simulated 2048 texture limit. The inspector now scales only the display texture. The original remains available for comparison and saving. The GPU estimator also releases the cold render before measuring again. |
| Export validation | A 12-byte file containing an MP4 signature previously passed the check. The new check walks box lengths, including 64-bit sizes, and requires movie metadata and media data. It does not decode the entire clip. Queue checks now include outputs awaiting confirmation. |
| Camera and timeline | A draft Real value of 0.3 could overwrite Seahorse Valley's centre on save. After a scene change, choose Apply or Use current in Precise coordinates. Editing a key at ping-pong output frame 11 keeps that frame selected. Opening the timeline alone no longer marks a project dirty. |
| Renderer feedback | A Julia gallery at centre 999999 and zoom 10 could complete with zero tiles. Precision checks now surface the error. Blend status includes both processors when they differ. The headless sample command validates dimensions and iteration limits before allocation. |

## Improvements implemented in 0.4.1

1. The PNG menu offers six print ratios, portrait orientation where applicable, an alignment slider and a live crop preview.
2. Preview, inspector, PNG and video jobs share a 1536 MiB sample budget. The local RTX 3080 rendered a single 7680 × 4320 frame with 8×8 sampling and FFmpeg encoded it in H.264. This verifies one frame, not a sustained frame rate.
3. The frame inspector uploads a scaled overview and a 1:1 loupe from the original pixels. Hover positions are mapped to the drawn image bounds.
4. The renderer reuses the reference orbit within each deep view. A synthetic CPU test used eight strips, an 8 × 64 frame, 10,000 iterations and zoom 10^80. Over three runs, median time dropped from 57.8 to 18.2 ms with identical samples. Larger scenes will have different speedups.

## Verification

- The project suite includes CPU and GPU strip comparisons against full-frame renders with antialiasing, a blend and an uneven final strip. Each processor is compared to itself because GPU and CPU precision differ.
- An extra local release-mode test exercised a 15,360 × 8,640 PNG and a one-second 7,680 × 4,320 H.264 export at two frames per second. This checks dimensions and encoding. It does not establish sustained 8K frame rates, long export stability or NVENC support.
- The configuration guide is in [README.md](README.md).
