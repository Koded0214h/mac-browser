//! Fixed-capacity history of samples for the dashboard graphs.

use std::collections::VecDeque;

use crate::ProcessSample;

pub struct SampleHistory {
    samples: VecDeque<ProcessSample>,
    capacity: usize,
}

impl SampleHistory {
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "capacity must be non-zero");
        Self {
            samples: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    /// Add a sample, evicting the oldest once at capacity.
    pub fn push(&mut self, sample: ProcessSample) {
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    pub fn latest(&self) -> Option<&ProcessSample> {
        self.samples.back()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &ProcessSample> {
        self.samples.iter()
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn peak_resident_bytes(&self) -> Option<u64> {
        self.samples.iter().map(|s| s.resident_bytes).max()
    }

    pub fn average_cpu_percent(&self) -> Option<f32> {
        // The first sample after start reports 0% CPU, but over a long window
        // that hardly matters.
        if self.samples.is_empty() {
            return None;
        }
        Some(self.samples.iter().map(|s| s.cpu_percent).sum::<f32>() / self.samples.len() as f32)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn sample(rss: u64, cpu: f32) -> ProcessSample {
        ProcessSample {
            taken_at: Instant::now(),
            resident_bytes: rss,
            cpu_percent: cpu,
            threads: None,
            process_count: 1,
            energy_nanojoules: None,
            wakeups: None,
            gpu_nanos: None,
        }
    }

    #[test]
    fn evicts_oldest_at_capacity() {
        let mut h = SampleHistory::new(3);
        for i in 1..=5 {
            h.push(sample(i, 0.0));
        }
        assert_eq!(h.len(), 3);
        let rss: Vec<_> = h.iter().map(|s| s.resident_bytes).collect();
        assert_eq!(rss, vec![3, 4, 5]);
        assert_eq!(h.latest().unwrap().resident_bytes, 5);
    }

    #[test]
    fn aggregates() {
        let mut h = SampleHistory::new(10);
        assert_eq!(h.peak_resident_bytes(), None);
        assert_eq!(h.average_cpu_percent(), None);
        h.push(sample(100, 10.0));
        h.push(sample(300, 30.0));
        h.push(sample(200, 20.0));
        assert_eq!(h.peak_resident_bytes(), Some(300));
        assert_eq!(h.average_cpu_percent(), Some(20.0));
    }
}
