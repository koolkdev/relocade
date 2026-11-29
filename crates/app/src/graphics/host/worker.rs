use super::render::{self, DrawOutcome};
use crate::graphics::{Surface, SurfaceSetup};
use futures_channel::oneshot;
use futures_lite::future::{or, race};
use relocade_frontend::display::DisplayRenderer;
use relocade_renderer::Renderer;
use std::{
    future::{pending, poll_fn, Future},
    pin::pin,
    sync::{Arc, Mutex},
};
use winit::dpi::PhysicalSize;

const MAX_READY_EVENTS_PER_TURN: usize = 32;

pub(super) async fn run<D: DisplayRenderer>(
    setup: SurfaceSetup,
    stopping: oneshot::Receiver<()>,
    create: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> Result<D, String>,
    requests: async_channel::Receiver<PhysicalSize<u32>>,
    notify_redraw_needed: impl Fn(),
) -> Result<(), String> {
    or(
        async {
            let _ = stopping.await;
            Ok(())
        },
        run_display(setup, create, requests, &notify_redraw_needed),
    )
    .await
}

async fn run_display<D: DisplayRenderer>(
    setup: SurfaceSetup,
    create: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> Result<D, String>,
    requests: async_channel::Receiver<PhysicalSize<u32>>,
    notify_redraw_needed: &impl Fn(),
) -> Result<(), String> {
    let mut surface = Surface::new(setup).await?;
    let mut failure = observe_device(&surface.device);
    let mut display = create(&surface.device, &surface.queue)?;
    let mut renderer =
        Renderer::new(surface.device.clone(), surface.format()).map_err(|e| e.to_string())?;
    notify_redraw_needed();
    let mut service_closed = false;
    let mut recovery_allowed = true;
    let mut ready_events = 0;
    let mut yield_to_host = crate::platform::graphics::host_yield();
    loop {
        // An input wait already gives the worker back to its executor. Only a
        // continuous burst needs an explicit turn for shutdown and GPU callbacks.
        if ready_events == MAX_READY_EVENTS_PER_TURN {
            yield_to_host().await;
            ready_events = 0;
        }
        let event = or(
            async {
                Event::Failure(
                    (&mut failure)
                        .await
                        .unwrap_or_else(|_| Failure::Fatal("GPU error observer closed".into())),
                )
            },
            race(
                async {
                    if service_closed {
                        pending::<()>().await;
                    }
                    Event::Serviced(display.service(&surface.queue).await)
                },
                async { Event::Redraw(requests.recv().await.ok()) },
            ),
        );
        let event = {
            let mut event = pin!(event);
            poll_fn(|cx| {
                let result = event.as_mut().poll(cx);
                if result.is_pending() {
                    ready_events = 0;
                }
                result
            })
            .await
        };
        ready_events += 1;
        let failure_reason = match event {
            Event::Serviced(Some(changed)) => {
                if changed {
                    notify_redraw_needed();
                }
                continue;
            }
            Event::Serviced(None) => {
                service_closed = true;
                continue;
            }
            Event::Redraw(None) => return Ok(()),
            Event::Redraw(Some(size)) => {
                match render::draw(&mut surface, &mut display, &mut renderer, size) {
                    Ok(DrawOutcome::PresentRequested) => {
                        // Permit another recovery once presentation is requested;
                        // this does not wait for GPU completion.
                        recovery_allowed = true;
                        continue;
                    }
                    Ok(DrawOutcome::Skipped) => continue,
                    Ok(DrawOutcome::Retry) => {
                        notify_redraw_needed();
                        continue;
                    }
                    Err(failure) => failure,
                }
            }
            Event::Failure(failure) => failure,
        };
        let loss = match failure_reason {
            Failure::Fatal(message) => return Err(message),
            Failure::DeviceLost(message) => format!("GPU device lost: {message}"),
            Failure::SurfaceLost => "Window surface was lost".into(),
        };

        // Release device-bound resources while retaining the logical display.
        drop(renderer);
        display.device_lost();
        if !recovery_allowed {
            return Err(format!(
                "Graphics recovery failed before presentation: {loss}"
            ));
        }
        recovery_allowed = false;
        surface
            .recreate_device()
            .await
            .map_err(|error| format!("GPU device recovery failed after {loss}: {error}"))?;
        failure = observe_device(&surface.device);
        display.attach_device(&surface.device, &surface.queue)?;
        renderer =
            Renderer::new(surface.device.clone(), surface.format()).map_err(|e| e.to_string())?;
        notify_redraw_needed();
    }
}

enum Event {
    Serviced(Option<bool>),
    Redraw(Option<PhysicalSize<u32>>),
    Failure(Failure),
}

// Surface loss and validation errors need different handling from device loss.
pub(super) enum Failure {
    DeviceLost(String),
    SurfaceLost,
    Fatal(String),
}

fn observe_device(device: &wgpu::Device) -> oneshot::Receiver<Failure> {
    let (failed, failure) = oneshot::channel();
    let failed = Arc::new(Mutex::new(Some(failed)));
    let errors = failed.clone();
    device.on_uncaptured_error(Arc::new(move |error| {
        if let Some(failed) = errors.lock().unwrap().take() {
            let _ = failed.send(Failure::Fatal(format!("GPU: {error}")));
        }
    }));
    device.set_device_lost_callback(move |reason, message| {
        if let Some(failed) = failed.lock().unwrap().take() {
            let _ = failed.send(Failure::DeviceLost(format!("{reason:?}: {message}")));
        }
    });
    failure
}
