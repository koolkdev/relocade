# Main-thread application launcher

`relocade_app::run` constructs a winit `ApplicationHandler` on main and starts its
event loop. The crate reexports winit so consumers use its existing event and
window APIs directly.

```rust,ignore
relocade_app::run(|events| MyApp::new(events))?;
```

The factory receives an `EventLoopProxy` for application-defined notifications.
The application can own thread-local state such as `Rc` values. It creates windows
in `resumed`, handles input and redraws in `window_event`, and cleans up in
`exiting`. The application decides when to call `ActiveEventLoop::exit`.

On native platforms, `run` returns after the event loop exits. In a browser it
registers the callbacks and returns immediately; the application remains owned
by winit until exit. An `Ok` return on the browser does not indicate completion.

The launcher itself creates no workers. CPU/device execution and application
policy stay with its consumer; the optional graphics host owns its worker.

With the `audio` feature, `audio::Audio` opens default CPAL output on main and
returns an audio `Config` and an ordinary `async_channel::Sender<Vec<f32>>`.
The config contains sample rate, channel count and preferred block frames;
CPAL's device configuration stays in the application.
The producer runs on its existing owner, such as a machine device activity.
The format and source-generation contracts live in `relocade-frontend::audio`.

```rust,ignore
let (audio, config, samples) = relocade_app::audio::Audio::open(report_audio_error)?;
// Pass config and samples to the device on its execution owner.
audio.play()?; // In a browser, call from the application's user activation.
// Keep audio alive while playing. Dropping it closes sample submission.
```

`Audio::play()` ignores repeated calls after a successful request on every platform.

Applications using `run_app` call `host.open_audio()` to get the configuration and
sender while the host owns playback. Native output starts immediately. Browser
platform code waits for document user activation before calling `play()`.
CPAL retains that request through worklet setup. The app can start before any
input. A successful `play()` return does not confirm browser
completion. The host drops output when the window starts closing, before awaiting
lifecycle cleanup.

The device owns synthesis and submits interleaved `f32` buffers directly with
`samples.send(buffer).await`. The bounded channel wakes submission as output
consumes buffers. Whole-buffer messages cannot publish partial frames when a
send is cancelled. The execution owner manages the device task and its shutdown;
`Audio` owns only platform playback and the sample queue.

The channel holds 16 buffers, and the callback can retain one partly consumed
buffer. Devices must bound their buffer sizes. With 128-frame buffers at 48 kHz,
the channel holds about 43 ms of audio, plus callback, device and platform
buffering. Source changes follow already produced audio. There is no resampling,
hardware playback clock or guest-clock synchronization.

The callback consumes complete frames, clamps samples to [-1, 1], maps NaN to
silence and converts to the host sample format. It discards an incomplete trailing
frame from each buffer. An empty or shorter-than-one-frame buffer produces one
silent output frame. Missing samples produce silence. Dropping `Audio` immediately
closes submission and discards queued samples; pending sends return an error.
The producer's completion does not mean the queued audio has played.

CPAL 0.18.2's AudioWorklet backend runs the same Rust callback against shared Wasm
memory, without serializing PCM batches through messages. CPAL owns the worklet's
Wasm instance and deinterleaves its Rust scratch buffer into browser output.
Opening output does not await processor readiness; `play()` requests resume
without awaiting the browser promise; closing requests asynchronous context
teardown. The error callback forwards errors reported by CPAL, including worklet
module loading, but does not detect every rejected browser promise or processor
trap. Use the repository's threaded Wasm build and COOP/COEP headers; opening
browser output requires atomics, shared memory and CPAL's TLS exports.

Linux builds require ALSA development headers and pkg-config (`libasound2-dev`
on Debian/Ubuntu). CI uses `tests/alsa-null.conf` for native output tests;
that sink does not establish physical playback or latency. The browser fixture
checks tones, underrun silence, shared-memory growth and CPAL error forwarding in
Chromium. Physical output and other browsers still need playback testing.

With the `graphics` feature, `run_app` hosts one window and drives an application
lifecycle future on main. `AppHost` stays on main and accepts one display factory
and keyboard and mouse input for its window. Execution returns ordinary endpoints
over a channel; the application attaches them. Display factories run on graphics;
keyboard interpretation and mouse sensitivity belong to the execution-side adapters.
`host.attach_mouse(input)` enables click-to-capture relative mouse input. The first
left click captures the pointer; Escape, focus loss, occlusion, suspension and
shutdown release it. The capture click is consumed. Native capture hides the host
cursor and prefers a locked pointer, falling back to confinement (needed by X11).
Browser input starts only after the document grants pointer lock; denial leaves
ordinary host interaction available, and a later click may retry.

Motion and buttons reach execution independently of display updates. Fractional
host units are preserved; resizing and pixel aspect ratio do not rescale motion. Focus loss,
occlusion, suspension and closing release transient input state; hidden and
suspended windows do not forward mouse input.

```rust,ignore
relocade_app::run_app("My application", |mut app| async move {
    app.attach_display(create_display)?;
    app.attach_keyboard(keyboard_input)?;
    app.attach_mouse(mouse_input)?;
    let closing = app.closing().await;
    // Await application-owned worker cleanup, even when closing reports an error.
    closing
})?;
```

`closing().await` reports a window close or startup/graphics error. The future
owns its wait, allowing attachment to continue while it is pending. Keep host
services responsive through worker cleanup, then return from the lifecycle.
The host waits for lifecycle and graphics completion before releasing the window.
Native execution returns that result. Browser startup returns immediately and
reports later errors in the browser console. Main futures wake through coalesced
winit events; there is no additional application worker or polling timer.

Winit redraw opportunities forward the current physical size to graphics. Hidden
or suspended output suppresses pending drawing without stopping emulation. Keyboard
press/release, text, modifier and focus events cross the ordinary frontend input
channel. They are independent of display updates and redraw demand.

Native/web startup defaults and error reporting live in the
app's platform modules. The shared browser shell and threaded Wasm tooling can host
any application exporting `run` through wasm-bindgen:

```sh
npm --prefix tools ci
node tools/web.mjs package-name          # build and serve
node tools/web.mjs package-name --build  # write target/web/package-name/dist
```

Production builds gzip every emitted `.wasm` asset, keeping its URL. The generated
`_headers` file declares `Content-Encoding: gzip`, `Content-Type: application/wasm`
and the required `Cross-Origin-Opener-Policy: same-origin` and
`Cross-Origin-Embedder-Policy: require-corp` headers. Use a host that honors this
file, or configure the same headers explicitly. Development serves ordinary Wasm;
Vite preview serves the compressed production output. The shell owns no executable
loading, program selection or guest-specific status protocol.

`Window` owns one native window or attached browser canvas on main. Create it in
`resumed` using winit's `WindowAttributes`. Feed `window_event` arguments to
`handle_event`; it ignores other window IDs and updates physical size, scale,
occlusion and close requests. `state().drawable()` excludes occluded, zero-size
and closing output. Occlusion follows the information available to winit on each
platform; it is not a guarantee that a desktop window is unobscured.

```rust,ignore
let window = relocade_app::Window::new(event_loop, attributes)?;
window.winit().request_redraw();
```

The existing winit window remains available through `winit()`. Input, redraws,
application suspension and the decision to exit stay in `ApplicationHandler`.
Keep the owner alive until its graphics users have shut down, then drop it on
main. This releases the native window and removes its browser canvas, including
a canvas supplied through winit's `with_canvas`. CSS controls browser layout
unless the caller explicitly specifies dimensions in the window attributes.

With the `graphics` feature, `window.surface_setup(event_loop)` prepares transfer
to an explicitly created `worker::Thread`. Native surface creation occurs on main
to satisfy platform requirements, including Metal. Web setup transfers the
offscreen canvas; GPU objects are initialized on the receiving worker.

```rust,ignore
use relocade_app::{graphics::{Surface, SurfaceSetup}, worker::{Receiver, Thread}};

async fn draw(mut input: Receiver<SurfaceSetup>) -> Result<(), String> {
    let setup = input.recv().await.unwrap().map_err(|error| error.to_string())?;
    let mut surface = Surface::new(setup).await?;
    // Acquire an attachment, record draws, submit, then surface.present(frame).
    // Use surface.device, surface.queue and surface.format() with Renderer.
    Ok(())
}

let setup = window.surface_setup(event_loop)?;
let graphics = Thread::new();
let (mut input, task) = graphics.listen(draw)?;
input.send(setup)?;
```

`Surface` remains on the thread that initializes it. It owns configuration,
acquisition and presentation; the caller owns image resources, command recording,
submission and redraw demand. Await the worker task before releasing its thread
and window. A browser canvas transfers once. Acquire only for nonzero output;
wgpu's acquisition status distinguishes retrying a timeout from waiting for an
occluded window. Outdated configurations are refreshed on the next request.
`recreate_device().await` replaces the device, queue and configuration while
retaining the platform surface target. Drop old attachments and GPU resources
first, then rebuild them with the new device and format. This never transfers a
browser canvas again. Acquisition preserves `Lost` and `Validation` statuses;
replacing the GPU device does not repair a lost platform surface.

`graphics::Graphics` supplies the complete graphics owner when the application
wants to connect a display to this surface. Its factory creates the display on
the graphics worker using the same device and queue as the surface. The display
implements `relocade_frontend::display::DisplayRenderer`; an existing `Image`
also works directly. Shared drawing tools remain in `relocade-renderer`, while
frontend contracts have their own crate.
The app crate has no VGA, DOS or machine dependency. The factory runs once and
can move its source into the display. The connection keeps its logical state
across GPU replacement and owns any guest-visible loss/reset behavior through
`device_lost()` and `attach_device(device, queue)`. Replacement is unsupported by
default; a GPU-only static image needs a source to regenerate its contents.

```rust,ignore
let mut graphics = relocade_app::graphics::Graphics::spawn(
    window.surface_setup(event_loop)?,
    move |device, queue| create_display(device, queue),
    move || { let _ = events.send_event(MyEvent::RedrawNeeded); },
);

// On RedrawNeeded, resize or expose, schedule window.winit().request_redraw().
// On winit's RedrawRequested, when the output is drawable:
graphics.request_redraw(window.state().size);

// Poll `graphics.finished()` alongside the main event loop to observe errors.
// When closing, request shutdown and await completion before releasing the window:
graphics.request_close();
graphics.finished().await?;
drop(graphics);
```

`notify_redraw_needed` runs on the graphics worker and asks the app to schedule
a redraw opportunity. On winit's `RedrawRequested`, the app calls
`graphics.request_redraw(size)` to queue drawing the latest image at that size.
While a draw is running, later requests replace one pending size. Zero size
suppresses drawing.
The application stops requesting redraws when hidden or suspended; outstanding
work can settle. Graphics handles completion internally and does not start another
frame without demand. Normal presentation does not wait for GPU completion.

The display's asynchronous `service(queue)` handles backend work independently of
draws. It returns `Some(true)` when a redraw is useful, `Some(false)` for input work that
does not change visible content, and `None` when backend work ends. A backend submits
work that must run without a redraw itself; Graphics does not submit on service
results. Graphics coalesces redraw notifications until the next request.
`encode_image(queue, encoder)` queues uploads and records any GPU work needed for
the current display image, or returns an existing image for reuse. The host records
drawing that image later in the same command batch, then submits before another
service or encode. The image uses reusable GPU storage; recording does not wait for GPU
completion. Guest execution stays independent of these host redraws.

Source closure preserves the display and its last image. `Graphics` owns both
redraw control and the worker lifetime. `request_close()` signals shutdown;
`finished()` reports startup or runtime errors after cleanup on the graphics worker.
The wait can be cancelled and resumed without releasing the worker. Keep the owner
alive and poll completion through shutdown before dropping it and the window.
Dropping it early can terminate a browser worker before Rust destructors run.
The graphics worker waits for backend activity or redraw requests. In the browser,
a sustained burst of ready work posts a message back to the worker so WebGPU
callbacks can run.

The worker handles backend activity, redraw requests and GPU failures in one loop.
Drawing one frame reports whether presentation was requested, skipped or should
be retried.

On GPU-device loss, graphics releases its drawing resources and calls the existing
display's `device_lost()` hook before requesting a replacement device. It then
calls `attach_device(device, queue)` on that same display. The worker, connection,
source and logical backend state stay alive; the initial factory is not rerun.

Successful rebinding means the host can service the connection again. The backend
may return no image while processing a guest reset through `update`. It decides
when to resume output. VGA restores its latest capture automatically; the host
does not impose that policy on other display implementations.

Pending requests still coalesce to the newest size during recovery. Rebinding
failure, or another loss before the replacement requests presentation, ends the
connection with an error. Issuing a presentation request permits recovery from a
later loss; this does not wait for GPU completion. Normal shutdown cancels recovery
and releases its state.

Acquisition can report `Lost` before the asynchronous device-loss callback arrives,
so it also permits one replacement device against the existing target. If the
replacement still cannot present, graphics reports the loss. This does not recreate
the platform surface: doing that can require main-thread participation, which
remains application lifecycle work. Validation failures are terminal.
