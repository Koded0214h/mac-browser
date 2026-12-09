//! Sampling the browser's own process tree.

use std::time::Instant;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessSample {
    pub taken_at: Instant,
    /// Resident memory of the browser process plus any child (content) processes.
    pub resident_bytes: u64,
    /// CPU usage summed over the process tree. 100.0 = one core fully busy.
    /// Zero on the first sample, because CPU usage needs two measurements.
    pub cpu_percent: f32,
    /// Threads in the main browser process, if the platform reports it.
    pub threads: Option<u32>,
    /// Number of processes in the tree (1 = single-process mode).
    pub process_count: u32,
    /// Cumulative energy billed to the process tree, in nanojoules, where the
    /// OS reports it (macOS). Use [`ProcessSample::power_watts_since`] for a rate.
    pub energy_nanojoules: Option<u64>,
    /// Cumulative CPU wakeups (interrupt + package-idle) of the browser
    /// process. Frequent wakeups are a major battery drain even at low CPU %.
    pub wakeups: Option<u64>,
    /// Cumulative GPU time used by the browser process, in nanoseconds.
    pub gpu_nanos: Option<u64>,
}

impl ProcessSample {
    /// Average power draw between an earlier sample and this one.
    pub fn power_watts_since(&self, earlier: &ProcessSample) -> Option<f64> {
        let (now, before) = (self.energy_nanojoules?, earlier.energy_nanojoules?);
        let secs = self.taken_at.checked_duration_since(earlier.taken_at)?.as_secs_f64();
        if secs <= 0.0 || now < before {
            return None;
        }
        Some((now - before) as f64 / 1e9 / secs)
    }

    pub fn wakeups_per_sec_since(&self, earlier: &ProcessSample) -> Option<f64> {
        let secs = self.taken_at.checked_duration_since(earlier.taken_at)?.as_secs_f64();
        let delta = self.wakeups?.checked_sub(earlier.wakeups?)?;
        (secs > 0.0).then(|| delta as f64 / secs)
    }

    /// Share of wall time the GPU spent on this process, in percent.
    pub fn gpu_percent_since(&self, earlier: &ProcessSample) -> Option<f64> {
        let secs = self.taken_at.checked_duration_since(earlier.taken_at)?.as_secs_f64();
        let delta = self.gpu_nanos?.checked_sub(earlier.gpu_nanos?)?;
        (secs > 0.0).then(|| delta as f64 / 1e9 / secs * 100.0)
    }
}

/// Samples resource usage of a process and its direct children.
pub struct ProcessSampler {
    system: System,
    root: Pid,
}

impl ProcessSampler {
    /// Sample the current process.
    pub fn new() -> Result<Self, sysinfo::Error> {
        Self::for_pid(std::process::id())
    }

    pub fn for_pid(pid: u32) -> Result<Self, sysinfo::Error> {
        Ok(Self {
            system: System::new()?,
            root: Pid::from_u32(pid),
        })
    }

    pub fn sample(&mut self) -> ProcessSample {
        // We have to refresh every process to find our children. This is cheap
        // enough at the ~1s intervals we sample at.
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_memory()
                .with_cpu()
                .without_tasks()
                .with_exe(UpdateKind::Never),
        );

        let mut resident_bytes = 0;
        let mut cpu_percent = 0.0;
        let mut process_count = 0;
        let mut energy: Option<u64> = None;
        for (pid, process) in self.system.processes() {
            if *pid == self.root || process.parent() == Some(self.root) {
                resident_bytes += process.memory();
                cpu_percent += process.cpu_usage();
                process_count += 1;
                if let Some(e) = energy_nanojoules(pid.as_u32()) {
                    energy = Some(energy.unwrap_or(0) + e);
                }
            }
        }

        let (wakeups, gpu_nanos) = if self.root.as_u32() == std::process::id() {
            task_power().map_or((None, None), |(w, g)| (Some(w), Some(g)))
        } else {
            (None, None)
        };

        ProcessSample {
            taken_at: Instant::now(),
            resident_bytes,
            cpu_percent,
            threads: thread_count(self.root.as_u32()),
            process_count,
            energy_nanojoules: energy,
            wakeups,
            gpu_nanos,
        }
    }
}

/// Energy billed to a process by the OS power model (nanojoules).
#[cfg(target_os = "macos")]
fn energy_nanojoules(pid: u32) -> Option<u64> {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a properly sized, writable rusage_info_v4.
    let rc = unsafe {
        libc::proc_pid_rusage(
            pid as libc::c_int,
            libc::RUSAGE_INFO_V4,
            (&mut info as *mut libc::rusage_info_v4).cast(),
        )
    };
    (rc == 0).then_some(info.ri_billed_energy)
}

#[cfg(not(target_os = "macos"))]
fn energy_nanojoules(_pid: u32) -> Option<u64> {
    None
}

/// (wakeups, GPU nanoseconds) for the current task, via TASK_POWER_INFO_V2.
/// Works on Intel Macs, where the energy counters above are always zero.
#[cfg(target_os = "macos")]
fn task_power() -> Option<(u64, u64)> {
    // Layouts from <mach/task_info.h>.
    #[repr(C)]
    #[derive(Default)]
    struct TaskPowerInfo {
        total_user: u64,
        total_system: u64,
        task_interrupt_wakeups: u64,
        task_platform_idle_wakeups: u64,
        task_timer_wakeups_bin_1: u64,
        task_timer_wakeups_bin_2: u64,
    }
    #[repr(C)]
    #[derive(Default)]
    struct GpuEnergyData {
        task_gpu_utilisation: u64,
        reserved: [u64; 3],
    }
    #[repr(C)]
    #[derive(Default)]
    struct TaskPowerInfoV2 {
        cpu_energy: TaskPowerInfo,
        gpu_energy: GpuEnergyData,
        #[cfg(target_arch = "aarch64")]
        task_energy: u64,
        task_ptime: u64,
        task_pset_switches: u64,
    }
    const TASK_POWER_INFO_V2: libc::task_flavor_t = 26;

    let mut info = TaskPowerInfoV2::default();
    let mut count = (std::mem::size_of::<TaskPowerInfoV2>() / std::mem::size_of::<libc::natural_t>())
        as libc::mach_msg_type_number_t;
    // SAFETY: `info` is a writable buffer of exactly `count` natural_t words,
    // laid out as the kernel's task_power_info_v2.
    #[allow(deprecated)]
    let kr = unsafe {
        libc::task_info(
            libc::mach_task_self(),
            TASK_POWER_INFO_V2,
            (&mut info as *mut TaskPowerInfoV2).cast(),
            &mut count,
        )
    };
    (kr == libc::KERN_SUCCESS).then(|| {
        (
            info.cpu_energy.task_interrupt_wakeups + info.cpu_energy.task_platform_idle_wakeups,
            info.gpu_energy.task_gpu_utilisation,
        )
    })
}

#[cfg(not(target_os = "macos"))]
fn task_power() -> Option<(u64, u64)> {
    None
}

#[cfg(target_os = "macos")]
fn thread_count(pid: u32) -> Option<u32> {
    let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    // SAFETY: `info` is a properly sized, writable proc_taskinfo buffer.
    let written = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTASKINFO,
            0,
            (&mut info as *mut libc::proc_taskinfo).cast(),
            size,
        )
    };
    (written == size).then_some(info.pti_threadnum as u32)
}

#[cfg(target_os = "linux")]
fn thread_count(pid: u32) -> Option<u32> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("Threads:"))
        .and_then(|v| v.trim().parse().ok())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn thread_count(_pid: u32) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_own_process() {
        let mut sampler = ProcessSampler::new().unwrap();
        let first = sampler.sample();
        assert!(first.process_count >= 1);
        assert!(first.resident_bytes > 0, "RSS should be non-zero");
        assert!(first.threads.unwrap_or(1) >= 1);

        // Burn a little CPU so the second sample has something to measure.
        let start = Instant::now();
        let mut x = 0u64;
        while start.elapsed().as_millis() < 300 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        }
        std::hint::black_box(x);
        let second = sampler.sample();
        assert!(second.cpu_percent >= 0.0);
        assert!(second.taken_at > first.taken_at);
        #[cfg(target_os = "macos")]
        {
            assert!(second.energy_nanojoules.is_some(), "macOS reports energy");
            let watts = second.power_watts_since(&first).unwrap();
            assert!(watts >= 0.0 && watts < 500.0, "implausible power {watts}");
            assert!(second.wakeups.unwrap() >= first.wakeups.unwrap());
            assert!(second.wakeups_per_sec_since(&first).is_some());
            assert!(second.gpu_percent_since(&first).is_some());
        }
    }

    #[test]
    fn unknown_pid_yields_empty_sample() {
        let mut sampler = ProcessSampler::for_pid(u32::MAX - 1).unwrap();
        let s = sampler.sample();
        assert_eq!(s.process_count, 0);
        assert_eq!(s.resident_bytes, 0);
    }
}
