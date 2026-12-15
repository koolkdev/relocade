use crate::worker::{AsJs, Post};
use std::sync::Arc;
use wasm_bindgen::{JsCast, JsValue};
use winit::{event_loop::ActiveEventLoop, platform::web::WindowExtWebSys, window::Window};

/// Transfers only the offscreen canvas; GPU objects are created on its worker.
pub struct SurfaceSetup(web_sys::OffscreenCanvas);

pub(crate) struct SurfaceOwner {
    pub(crate) instance: wgpu::Instance,
    pub(crate) surface: wgpu::Surface<'static>,
}

impl SurfaceSetup {
    pub(crate) fn new(window: Arc<Window>, _: &ActiveEventLoop) -> Result<Self, String> {
        window
            .canvas()
            .expect("surface setup runs on main")
            .transfer_control_to_offscreen()
            .map(Self)
            .map_err(|e| format!("Canvas transfer: {e:?}"))
    }

    pub(crate) fn open(self) -> Result<SurfaceOwner, String> {
        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(self.0))
            .map_err(|e| e.to_string())?;
        Ok(SurfaceOwner { instance, surface })
    }
}

impl SurfaceOwner {
    pub(crate) fn present(&self, queue: &wgpu::Queue, frame: wgpu::SurfaceTexture) {
        queue.present(frame);
    }
}

impl AsJs for SurfaceSetup {
    fn to_js(&self) -> Result<JsValue, JsValue> {
        Ok(self.0.clone().into())
    }
    fn from_js(value: JsValue) -> Result<Self, JsValue> {
        value.dyn_into().map(Self)
    }
}

impl Post for SurfaceSetup {
    fn transferables(&self) -> js_sys::Array {
        js_sys::Array::of1(&self.0)
    }
}

/// A message to this worker resumes it in a browser task, allowing WebGPU callbacks to run.
pub(crate) fn host_yield() -> impl AsyncFnMut() {
    let mut channel = None;
    async move || {
        let (sender, receiver) = channel.get_or_insert_with(|| {
            relocade_workers::channel().expect("create the graphics worker's message channel")
        });
        sender.send(()).expect("graphics worker owns the receiver");
        assert!(
            matches!(receiver.recv().await, Some(Ok(()))),
            "graphics worker must receive its own message"
        );
    }
}
