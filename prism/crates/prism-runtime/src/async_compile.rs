//! A bounded worker with per-request results; no async executor dependency.
use prism_core::{Error, Result, ShaderStage};
use prism_ir::ShaderModule;
use prism_parser::{ParseOptions, Source};
use std::{
    sync::{Arc, mpsc},
    thread,
};
struct Request {
    source: Source,
    stage: ShaderStage,
    options: ParseOptions,
    reply: mpsc::Sender<Result<Arc<ShaderModule>>>,
}
/// At most `capacity` queued requests plus one running compilation. Submission
/// never blocks the render thread. Dropping the worker drains and joins it.
pub struct CompileWorker {
    sender: Option<mpsc::SyncSender<Request>>,
    thread: Option<thread::JoinHandle<()>>,
}
pub struct CompileTask {
    receiver: mpsc::Receiver<Result<Arc<ShaderModule>>>,
}
impl CompileWorker {
    pub fn new(capacity: usize) -> Result<Self> {
        if capacity == 0 {
            return Err(Error::new("worker", "capacity must be nonzero"));
        }
        let (sender, receiver) = mpsc::sync_channel::<Request>(capacity);
        let thread = thread::Builder::new()
            .name("prism-compiler".into())
            .spawn(move || {
                for request in receiver {
                    let result =
                        prism_compiler::compile(request.source, request.stage, &request.options)
                            .map(Arc::new);
                    let _ = request.reply.send(result);
                }
            })?;
        Ok(Self {
            sender: Some(sender),
            thread: Some(thread),
        })
    }
    pub fn submit(
        &self,
        source: Source,
        stage: ShaderStage,
        options: ParseOptions,
    ) -> Result<CompileTask> {
        let (reply, receiver) = mpsc::channel();
        self.sender
            .as_ref()
            .expect("worker alive")
            .try_send(Request {
                source,
                stage,
                options,
                reply,
            })
            .map_err(|e| Error::new("worker", e))?;
        Ok(CompileTask { receiver })
    }
}
impl Drop for CompileWorker {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
impl CompileTask {
    /// `None` means pending. Call once more only while pending; results are consumed.
    pub fn try_result(&self) -> Result<Option<Arc<ShaderModule>>> {
        match self.receiver.try_recv() {
            Ok(result) => result.map(Some),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(e) => Err(Error::new("worker", e)),
        }
    }
    pub fn wait(self) -> Result<Arc<ShaderModule>> {
        self.receiver.recv().map_err(|e| Error::new("worker", e))?
    }
}
