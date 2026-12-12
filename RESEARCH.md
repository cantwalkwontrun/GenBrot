# Notes on Mandelbrot v6.1.0

Sources inspected: the [v6.1.0 release](https://github.com/Divetoxx/Mandelbrot/releases/tag/v6.1.0), its [tagged `main.cpp`](https://github.com/Divetoxx/Mandelbrot/blob/v6.1.0/main.cpp), its [tagged README](https://github.com/Divetoxx/Mandelbrot/blob/v6.1.0/README.md), and Claude Heiland-Allen's [deep zoom notes](https://mathr.co.uk/web/deep-zoom.html).

## What the original actually does

The project is a C++ command-line batch renderer. It chooses a centre and size, renders a square 2160 × 2160 output with 8 × 8 sub-samples, and writes 255 BMP colour variations. Its source sets a 500,000-iteration cap and builds a 1000-bit MPFR reference orbit once. Its large, parallel raw calculation stores the remaining iteration count modulo 255 in a byte per sample; later frames shift the palette and average the resulting RGB samples. Those 255 frames reuse the same computed data; they are not 255 fresh fractal calculations.

**Important operational detail:** the tagged program removes files named `Mandelbrot000.bmp` through `Mandelbrot254.bmp` in its current working directory before asking for a location. Existing files with those names can therefore be lost. This Rust app does not run that executable.

## The mathematics

The Mandelbrot recurrence is `z[n+1] = z[n]^2 + c`, starting at zero. If an orbit escapes beyond radius 2, the point is outside the set. Failure to escape within a finite iteration limit does not prove membership.

With an accurately computed reference `Z` at centre `C`, write a nearby parameter as `C + dc` and its orbit as `Z + dz`. Substitution gives:

```text
Z[n+1]  = Z[n]^2 + C
dz[n+1] = 2 * Z[n] * dz[n] + dz[n]^2 + dc
```

This lets one expensive high-precision orbit serve many pixels whose offsets are handled in hardware floating point. Rebasing restarts the reference index at zero and carries the pixel's current orbit into the perturbation when the combined orbit becomes smaller than its perturbation. It reduces cancellation-related problems, but it is not a general proof that all glitches are repaired.

The original also precomputes linear coefficients for skips of 100 iterations. A candidate skip approximates the perturbation as `A * dz + B * dc` and is accepted using a small threshold derived from the reference. The omitted nonlinear terms make this an approximation: the source and release descriptions alone do not establish a universal error bound or a guaranteed speedup. Its code rolls back a skip if the calculated endpoint has escaped. The Rust app uses the full perturbation recurrence instead of this skip; this is simpler to inspect but can be much slower at high iteration counts.

The reference source stops building its reference orbit after it has escaped. In the sample loop, the next reference element is read immediately after incrementing the reference index; the loop's out-of-range check occurs only on the following iteration. If a nearby sample has not escaped and the rebase condition did not trigger at the last reference element, that sequence can read beyond the vector. This is a source-code risk, not a claim that every preset triggers it. The Rust implementation checks for the end before advancing and rebases there.

## Quality and practical limits

The original maps each sub-sample through the colour palette before averaging RGB channels. That is preferable to averaging iteration numbers before applying a nonlinear palette. More sub-samples usually improve edge quality but cannot guarantee the elimination of all aliasing, and averaging gamma-encoded RGB values is not the same as averaging linear-light colours.

MPFR's 1000 bits are a finite precision, not infinite precision. A double's exponent range and its significant digits are different limits: perturbations can represent tiny offsets that cannot be added directly to an ordinary double-precision centre, but that does not guarantee accuracy at every depth. Squaring tiny offsets can underflow well before the offsets themselves underflow. The Rust rebase comparison uses `hypot` rather than comparing squared tiny magnitudes, and the UI intentionally caps zoom at `10^200`.

The Rust application makes a different trade-off: progressive, cancellable CPU renders, cached palette changes, configurable 1×1 to 8×8 sampling, and bounded output dimensions and sample memory. It retains 832 fractional bits for reference arithmetic and coordinate navigation. It supports up to 500,000 iterations and 8×8 sampling, but does not reproduce the source's skip optimization, palette indexing, or claimed throughput.

## Performance checks

Use the headless verification commands in the [README](README.md) to compare CPU and GPU performance on the same machine. Fractal calculation, colouring, window drawing and encoding have separate costs. Measure the complete export when planning a long animation.

## Attribution

The two extreme-zoom preset coordinates are from Divetoxx/Mandelbrot v6.1.0. The original credits Kevin Martin, Zhuoran Yu, James Ward Martin, and Claude Heiland-Allen for prior work in the fractal community. The current upstream main branch has an MIT licence; the tagged release did not expose a `LICENSE` file when checked, so this project implements the mathematical ideas separately rather than copying the tagged C++ implementation.
