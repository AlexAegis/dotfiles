use std::{env, path::PathBuf, sync::Arc, thread};

use anyhow::{Context, Result};
use command_center_api::Window;

use crate::queue_folder::QueueFolder;
use subscription::{Mailbox, WindowClient};

mod commands;
mod feed;
mod projection;
mod subscription;
#[cfg(feature = "test-support")]
pub use feed::Feed;

#[derive(Debug, Clone)]
pub struct CommandCenter {
    queue: QueueFolder,
}

impl CommandCenter {
    pub fn from_environment() -> Result<Self> {
        let runtime =
            PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?);
        let queue = QueueFolder::in_runtime_folder(&runtime);
        queue.create()?;
        Ok(Self { queue })
    }

    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn new(queue: QueueFolder) -> Self {
        Self { queue }
    }

    pub fn open_window(&self) -> Result<Window> {
        let lease = self.queue.open_list()?;
        let mailbox = Arc::new(Mailbox::default());
        let worker = Arc::clone(&mailbox);
        let queue = self.queue.clone();
        thread::Builder::new()
            .name("command-center-window".into())
            .spawn(move || worker.run(&queue))?;
        Ok(Box::new(WindowClient::new(mailbox, lease)))
    }
}
