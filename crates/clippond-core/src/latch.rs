//! A signal that is given once.

use tokio::sync::Semaphore;

/// Set once, and waited for by any number of tasks.
pub(crate) struct Latch(Semaphore);

impl Latch {
    pub fn new() -> Self {
        Self(Semaphore::new(0))
    }
    pub fn set(&self) {
        self.0.close();
    }
    pub fn is_set(&self) -> bool {
        self.0.is_closed()
    }
    pub async fn wait(&self) {
        // Nothing ever adds a permit, so this ends only when closed.
        let _ = self.0.acquire().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[tokio::test]
    async fn a_latch_opens_once_for_everyone() {
        let l = Arc::new(Latch::new());
        let waiting = tokio::spawn({
            let l = l.clone();
            async move { l.wait().await }
        });
        tokio::task::yield_now().await;
        assert!(!l.is_set() && !waiting.is_finished());
        l.set();
        waiting.await.unwrap();
        l.wait().await;
    }
}
