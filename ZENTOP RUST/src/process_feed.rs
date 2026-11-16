use crate::{
    gpu_memory::{GpuDeviceMemory, GpuMemorySampler},
    process_scan::{ProcessCache, ProcessRow},
};
use futures_channel::oneshot;
use gtk::glib::{JoinHandle, MainContext, Priority};
use std::cell::Cell;
use std::io;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

enum Request {
    Processes {
        gpu_memory: bool,
        reply: oneshot::Sender<Vec<ProcessRow>>,
    },
    Gpu(oneshot::Sender<Vec<GpuDeviceMemory>>),
}

struct Worker {
    requests: mpsc::Sender<Request>,
    thread: thread::JoinHandle<()>,
}

impl Worker {
    fn start() -> io::Result<Self> {
        let (requests, pending) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("proc-scan".into())
            .spawn(move || {
                let mut cache = None;
                let mut gpu = None;
                for request in pending {
                    match request {
                        Request::Processes { gpu_memory, reply } => {
                            let mut rows = cache.get_or_insert_with(ProcessCache::new).refresh();
                            if gpu_memory && !reply.is_canceled() {
                                gpu.get_or_insert_with(GpuMemorySampler::new)
                                    .sample_processes(&mut rows);
                            }
                            let _ = reply.send(rows);
                        }
                        Request::Gpu(reply) if !reply.is_canceled() => {
                            let devices = gpu
                                .get_or_insert_with(GpuMemorySampler::new)
                                .sample_devices();
                            let _ = reply.send(devices);
                        }
                        Request::Gpu(_) => {}
                    }
                }
            })?;
        Ok(Self { requests, thread })
    }

    fn stop(self) {
        drop(self.requests);
        let _ = self.thread.join();
    }
}

/// Run the shared Processes and Pie Graph scan off the GTK thread, and
/// deliver rows to the creating thread's GLib context at idle priority.
pub struct ProcessFeed {
    context: MainContext,
    on_rows: Rc<dyn Fn(Vec<ProcessRow>)>,
    in_flight: Rc<Cell<bool>>,
    worker: Option<Worker>,
    dispatch: Option<JoinHandle<()>>,
    closed: bool,
}

impl ProcessFeed {
    pub fn new(on_rows: impl Fn(Vec<ProcessRow>) + 'static) -> Self {
        Self {
            context: MainContext::ref_thread_default(),
            on_rows: Rc::new(on_rows),
            in_flight: Rc::new(Cell::new(false)),
            worker: None,
            dispatch: None,
            closed: false,
        }
    }

    /// Return whether a scan was accepted. Requests are coalesced until the
    /// pending result is delivered on the main context.
    pub fn request(&mut self) -> bool {
        self.request_processes(false)
    }

    pub(crate) fn request_processes(&mut self, gpu_memory: bool) -> bool {
        let on_rows = self.on_rows.clone();
        self.dispatch(
            |reply| Request::Processes { gpu_memory, reply },
            move |rows| on_rows(rows),
        )
    }

    pub(crate) fn request_gpu(
        &mut self,
        on_devices: impl FnOnce(Vec<GpuDeviceMemory>) + 'static,
    ) -> bool {
        self.dispatch(Request::Gpu, on_devices)
    }

    fn dispatch<T: Send + 'static>(
        &mut self,
        request: impl FnOnce(oneshot::Sender<T>) -> Request,
        on_reply: impl FnOnce(T) + 'static,
    ) -> bool {
        if self.closed || self.in_flight.get() {
            return false;
        }
        if self.worker.is_none() {
            match Worker::start() {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => {
                    eprintln!("Could not start the process scan: {error}");
                    return false;
                }
            }
        }

        let (reply, response) = oneshot::channel();
        let worker = self
            .worker
            .as_ref()
            .expect("worker started before dispatch");
        if worker.requests.send(request(reply)).is_err() {
            if let Some(worker) = self.worker.take() {
                worker.stop();
            }
            return false;
        }

        self.in_flight.set(true);
        let in_flight = self.in_flight.clone();
        self.dispatch = Some(self.context.spawn_local_with_priority(
            Priority::DEFAULT_IDLE,
            async move {
                let result = response.await;
                in_flight.set(false);
                if let Ok(result) = result {
                    on_reply(result);
                }
            },
        ));
        true
    }

    pub fn shutdown(&mut self) {
        self.closed = true;
        if let Some(dispatch) = self.dispatch.take() {
            dispatch.abort();
        }
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
        self.in_flight.set(false);
    }
}

impl Drop for ProcessFeed {
    fn drop(&mut self) {
        self.shutdown();
    }
}
