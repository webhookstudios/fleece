//! What this computer has (memory and graphics memory), and how well a model would run on it.

use sysinfo::{MemoryRefreshKind, RefreshKind, System};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Machine {
    /// Memory, in bytes.
    pub ram: u64,
    /// The graphics card's own memory, in bytes. 0 when there is none, or it isn't known.
    pub vram: u64,
    /// The graphics chip shares the main memory (Macs with Apple chips).
    pub unified: bool,
}

/// How a model would run, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    Fast,
    Well,
    Slow,
    TooBig,
}

impl Fit {
    pub fn label(self) -> &'static str {
        match self {
            Fit::Fast => "Runs fast",
            Fit::Well => "Runs well",
            Fit::Slow => "Slow",
            Fit::TooBig => "Too big",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Fit::Fast => "Fits on your graphics card, or is small enough to be quick without one.",
            Fit::Well => "Shares your graphics card and memory. Quick enough to chat with.",
            Fit::Slow => "It fits, but most of the work falls to the processor, so answers take a while.",
            Fit::TooBig => "Needs more memory than this computer has.",
        }
    }
}

impl Machine {
    /// Reads the memory; `vram` is what the window's graphics driver reported, if anything.
    pub fn detect(vram: Option<u64>) -> Self {
        let sys = System::new_with_specifics(RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()));
        let unified = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        let vram = if unified { 0 } else { vram.or_else(windows_vram).unwrap_or(0) };
        // Built-in graphics report a small slice of the main memory: not worth counting.
        Self { ram: sys.total_memory(), vram: if vram < 3 << 30 { 0 } else { vram }, unified }
    }

    /// How a model of `size` bytes runs here. `mixture`: it only uses a part of itself for each
    /// word, so it stays quick when some of it is in main memory. None when the memory is unknown.
    pub fn fit(&self, size: u64, mixture: bool) -> Option<Fit> {
        if self.ram == 0 {
            return None;
        }
        const GB: f64 = 1e9;
        let (ram, vram) = (self.ram as f64, self.vram as f64);
        // The model, plus room for the conversation.
        let need = size as f64 * 1.05 + 1.5 * GB;
        // The system and other programs keep some.
        let free = ram - (ram * 0.15).max(3.0 * GB);
        if need > free + vram {
            return Some(Fit::TooBig);
        }
        // Measured on a desktop: 5 GB on the processor alone gives about 8 tokens a second, so a
        // model that is mostly on the card stays readable with up to 3.5 GB outside it.
        let gpu = if self.unified { ram * 0.7 } else { vram * 0.92 };
        Some(if need <= gpu {
            if self.unified && !mixture && size as f64 > 20.0 * GB { Fit::Well } else { Fit::Fast }
        } else if size as f64 <= 3.5 * GB {
            Fit::Fast
        } else if mixture || size as f64 <= 5.5 * GB || (gpu > 0.0 && need - gpu <= 3.5 * GB) {
            Fit::Well
        } else {
            Fit::Slow
        })
    }

    /// "64 GB of memory and a graphics card with 12 GB", in the sizes they are sold in.
    pub fn describe(&self) -> String {
        let gb = |b: u64| (b as f64 / (1u64 << 30) as f64).round() as u64;
        // A few GB are often set aside for built-in graphics.
        let ram = [4, 6, 8, 12, 16, 18, 24, 32, 36, 48, 64, 96, 128, 192, 256, 512].into_iter().find(|s| gb(self.ram) <= *s && gb(self.ram) * 100 >= s * 90).unwrap_or(gb(self.ram));
        if self.vram > 0 {
            format!("{ram} GB of memory and a graphics card with {} GB", gb(self.vram))
        } else {
            format!("{ram} GB of memory")
        }
    }
}

/// Windows writes each graphics card's memory in the registry.
#[cfg(windows)]
fn windows_vram() -> Option<u64> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("reg")
        .args(["query", r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}", "/s", "/v", "HardwareInformation.qwMemorySize"])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    parse_reg(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(not(windows))]
fn windows_vram() -> Option<u64> {
    None
}

/// The biggest value in `reg query` output.
#[cfg(any(windows, test))]
fn parse_reg(text: &str) -> Option<u64> {
    text.lines().filter(|l| l.contains("REG_QWORD")).filter_map(|l| l.split_whitespace().last()?.strip_prefix("0x")).filter_map(|h| u64::from_str_radix(h, 16).ok()).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn m(ram: u64, vram: u64) -> Machine {
        Machine { ram: ram * GIB, vram: vram * GIB, unified: false }
    }

    #[test]
    fn fits() {
        let gb = |x: f64| (x * 1e9) as u64;
        let pc = m(60, 12);
        assert_eq!(pc.fit(gb(6.6), false), Some(Fit::Fast));
        assert_eq!(pc.fit(gb(18.6), true), Some(Fit::Well));
        assert_eq!(pc.fit(gb(17.7), false), Some(Fit::Slow));
        // A little over what the card holds.
        assert_eq!(pc.fit(gb(12.4), false), Some(Fit::Well));
        assert_eq!(pc.fit(gb(37.0), true), Some(Fit::Well));
        assert_eq!(pc.fit(gb(86.8), true), Some(Fit::TooBig));
        let laptop = m(8, 0);
        assert_eq!(laptop.fit(gb(2.0), false), Some(Fit::Fast));
        assert_eq!(laptop.fit(gb(6.6), false), Some(Fit::TooBig));
        let mac = Machine { ram: 32 * GIB, vram: 0, unified: true };
        assert_eq!(mac.fit(gb(18.6), true), Some(Fit::Fast));
        assert_eq!(Machine::default().fit(1, false), None);
    }

    #[test]
    fn words() {
        assert_eq!(m(60, 12).describe(), "64 GB of memory and a graphics card with 12 GB");
        assert_eq!(m(8, 0).describe(), "8 GB of memory");
        assert!(Machine::detect(None).ram > 0);
    }

    #[test]
    fn registry() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\0000\r\n    HardwareInformation.qwMemorySize    REG_QWORD    0x300000000\r\n\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\0001\r\n    HardwareInformation.qwMemorySize    REG_QWORD    0x20000000\r\n";
        assert_eq!(parse_reg(text), Some(12 * GIB));
        assert_eq!(parse_reg("nothing"), None);
    }
}
