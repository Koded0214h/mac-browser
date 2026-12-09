//! Background sampling, so measuring never stalls the UI thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::{ProcessSample, ProcessSampler};

/// Samples the current process tree on a background thread and hands each
/// sample to a callback. The interval can be changed while running (sample
/// often while the dashboard is open, rarely otherwise). Stops on drop.
pub struct SamplerThread {
    interval_ms: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl SamplerThread {
    pub fn spawn(
        interval: Duration,
        mut on_sample: impl FnMut(ProcessSample) + Send + 'static,
    ) -> std::io::Result<Self> {
        let interval_ms = Arc::new(AtomicU64::new(interval.as_millis() as u64));
        let stop = Arc::new(AtomicBool::new(false));
        let handle = {
            let interval_ms = interval_ms.clone();
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("resource-sampler".into())
                .spawn(move || {
                    let Ok(mut sampler) = ProcessSampler::new() else { return };
                    while !stop.load(Ordering::Relaxed) {
                        on_sample(sampler.sample());
                        // Sleep in small steps so stop and interval changes apply quickly.
                        let mut slept = 0;
                        while slept < interval_ms.load(Ordering::Relaxed) {
                            if stop.load(Ordering::Relaxed) {
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(50));
                            slept += 50;
                        }
                    }
                })?
        };
        Ok(Self {
            interval_ms,
            stop,
            handle: Some(handle),
        })
    }

    pub fn set_interval(&self, interval: Duration) {
        self.interval_ms
            .store(interval.as_millis().max(50) as u64, Ordering::Relaxed);
    }
}

impl Drop for SamplerThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn delivers_samples_and_stops_on_drop() {
        let (tx, rx) = mpsc::channel();
        let thread = SamplerThread::spawn(Duration::from_millis(100), move |s| {
            let _ = tx.send(s);
        })
        .unwrap();
        let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(second.taken_at > first.taken_at);
        thread.set_interval(Duration::from_millis(50));
        drop(thread);
        // After drop the sender is gone, so the channel disconnects.
        while rx.recv_timeout(Duration::from_secs(2)).is_ok() {}
    }
}
