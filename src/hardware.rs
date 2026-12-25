//! Automatic host hardware profiling for transparent native tuning.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Simd {
    Avx512,
    Avx2,
    Baseline,
}

impl Simd {
    fn label(self) -> &'static str {
        match self {
            Self::Avx512 => "avx512",
            Self::Avx2 => "avx2",
            Self::Baseline => "baseline",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub cpu_count: usize,
    pub ram_bytes: u64,
    pub simd: Simd,
}

impl Profile {
    pub fn detect() -> Self {
        Self {
            cpu_count: available_cpus(),
            ram_bytes: detect_ram(),
            simd: detect_simd(),
        }
    }

    /// Selects the backend flags that match the detected host.
    pub fn clang_flags(&self) -> Vec<String> {
        match self.simd {
            Simd::Avx512 | Simd::Avx2 => vec!["-O3".to_string(), "-march=native".to_string()],
            Simd::Baseline => vec!["-O2".to_string()],
        }
    }

    pub fn summary(&self) -> String {
        format!(
            "hardware: cpus={} ram_mb={} simd={} flags={}",
            self.cpu_count,
            self.ram_bytes / (1024 * 1024),
            self.simd.label(),
            self.clang_flags().join(" ")
        )
    }
}

fn available_cpus() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
}

fn read_text(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn detect_ram() -> u64 {
    #[cfg(target_os = "linux")]
    {
        parse_mem_total_kb(&read_text("/proc/meminfo"))
            .unwrap_or(0)
            .saturating_mul(1024)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

fn detect_simd() -> Simd {
    #[cfg(target_os = "linux")]
    {
        parse_simd(&read_text("/proc/cpuinfo"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Simd::Baseline
    }
}

fn parse_mem_total_kb(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse().ok())
}

fn parse_simd(text: &str) -> Simd {
    if text.contains("avx512f") {
        Simd::Avx512
    } else if text.contains("avx2") {
        Simd::Avx2
    } else {
        Simd::Baseline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_mem_total_kb_reads_proc_meminfo() {
        let text = "MemFree: 100 kB\nMemTotal:       16384256 kB\n";
        assert_eq!(parse_mem_total_kb(text), Some(16384256));
    }

    #[test]
    fn test_parse_mem_total_kb_rejects_missing_or_invalid_values() {
        assert_eq!(parse_mem_total_kb("MemFree: 100 kB\n"), None);
        assert_eq!(parse_mem_total_kb("MemTotal: unavailable kB\n"), None);
    }

    #[test]
    fn test_parse_simd_detects_avx512_before_avx2() {
        assert_eq!(parse_simd("flags : avx2 avx512f"), Simd::Avx512);
    }

    #[test]
    fn test_parse_simd_detects_avx2() {
        assert_eq!(parse_simd("flags : sse4_2 avx2"), Simd::Avx2);
    }

    #[test]
    fn test_parse_simd_defaults_to_baseline() {
        assert_eq!(parse_simd("flags : sse2"), Simd::Baseline);
    }

    #[test]
    fn test_clang_flags_tune_simd_hosts() {
        let tuned = Profile {
            cpu_count: 8,
            ram_bytes: 16 * 1024 * 1024 * 1024,
            simd: Simd::Avx2,
        };
        assert_eq!(tuned.clang_flags(), ["-O3", "-march=native"]);
        let baseline = Profile {
            simd: Simd::Baseline,
            ..tuned
        };
        assert_eq!(baseline.clang_flags(), ["-O2"]);
    }

    #[test]
    fn test_detect_profile_matches_host() {
        let profile = Profile::detect();
        assert!(profile.cpu_count >= 1);
        assert_eq!(
            profile.clang_flags() == ["-O3", "-march=native"],
            profile.simd != Simd::Baseline
        );
        assert!(profile.summary().starts_with("hardware: cpus="));
    }
}
