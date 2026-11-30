# relocade-adlib

AdLib OPL2 synthesis, independent of CPAL and the application's playback lifetime.
`Opl2` accepts byte register writes and produces mono `f32` samples at the selected
output rate (8–192 kHz). It uses the existing core's resampler, keeps the second
OPL3 register bank inaccessible, and implements the YM3812 waveform-enable bit.

`Adlib::initialize` connects byte-only address/status port `0x388` and data port
`0x389` to a runner. Timer 1 ticks every 80 microseconds, timer 2 every 320. Both
reload on overflow, latch their status flags until cleared, and retain their
counting phase while masked. Reads return the OPL2 identification bits (`0x06`).
The data port is write-only; neighboring OPL3 ports remain unmapped.

Timers follow the shared emulation clock and update on register accesses, even
without an audio source. There is no timer task, host sleep, PIC connection or
BIOS service. Yamaha's application manual sections 3-1-2 and 3-5 describe the
timer controls and status flags.

## Clocked output

Create `Adlib::audio_source(timing)` before guest execution. It returns an
`EventRecorder` and `SampleGenerator`. On the device owner, call `take_events()`
and pass the owned batch to `generator.generate_samples(events, frames, output)`.
The generator retains future writes and applies each write before the next
OPL core step. The core already runs at the output sample rate, so it produces
one held value per frame without another elapsed-time resampler. Frame ranges
progress forward without overlap; skipped frames still advance envelopes.

PC audio must continue generating when muted or when its output channel is full,
as it does for the PC speaker. This consumes pending writes without tying chip
progress to platform playback. Dropping the recorder releases its recording queue;
the device keeps its registers and timer status without retaining further writes.
A new source replaces the previous recording subscription and starts any current
voices with fresh envelopes. Timer reads never advance the synthesis core.

The synthesis dependency is a local copy of the pure Rust port of Nuked-OPL3
1.8. During reset silence it skips operator calculations and channel mixing.
The chip still clocks modulation, percussion noise and the resampler. The first
nonzero F-number, key-on or rhythm-mode enable resumes normal synthesis. A
game can therefore probe and initialize the card at low cost while playing
audio on the PC speaker. [Vendored nuked-opl3 0.1.0](../../vendor/nuked-opl3)

Default features are disabled. Both native and browser CI exercise the Rust
library, which requires no C compiler, platform audio backend or additional thread.

The core supports nine two-operator voices, rhythm instruments, envelopes,
waveforms, tremolo and vibrato in OPL2 compatibility mode. It emulates the YMF262;
it is not an exact model of the YM3812's analog output. YM3812 CSM speech synthesis
is not implemented.

The [Yamaha YM3812 application manual](https://archive.org/details/YamahaYM3812ApplicationManual)
documents the waveform control in sections 3-1-1 and 3-1-11.

## Dependency license

Relocade's integration code is MIT licensed. `nuked-opl3` is **LGPL-2.1-or-later**,
copyright Nuke.YKT (original core) and Tony Gies (Rust port). The modified
library and its license ship together. [Vendored source](../../vendor/nuked-opl3) ·
[Original crate archive](https://crates.io/crates/nuked-opl3/0.1.0)

Distributing native or Wasm binaries that include this dependency must preserve
its notices, provide the corresponding library source and satisfy the LGPL's
replacement/relinking requirements. An MIT license on the surrounding project
does not remove those requirements.
