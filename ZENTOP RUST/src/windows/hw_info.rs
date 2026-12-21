use sysinfo::Networks;
pub struct HwInfo {
    model: String,
    net: String,
    ram: String,
}
impl Default for HwInfo {
    fn default() -> Self {
        Self::new()
    }
}
impl HwInfo {
    pub fn new() -> Self {
        let model = cpu_model();
        let networks = Networks::new_with_refreshed_list();
        let mut names = networks
            .iter()
            .filter(|(name, n)| !name.starts_with("Loopback") && !n.ip_networks().is_empty())
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>();
        names.sort_unstable();
        Self {
            model,
            net: names.join(" · "),
            ram: ram().unwrap_or_else(|| "Physical memory".into()),
        }
    }
    pub fn cpu_model(&self) -> &str {
        &self.model
    }
    pub fn ram_summary(&self) -> String {
        self.ram.clone()
    }
    pub fn swap_summary(&self) -> String {
        "Windows paging files".into()
    }
    pub fn net_summary(&self) -> String {
        self.net.clone()
    }
}

// RawSMBIOSData starts with an 8-byte header. Walk the variable-size
// structures and their double-NUL terminated string lists (type 17, memory).
fn ram() -> Option<String> {
    use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
    let n = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if !(12..=16 * 1024 * 1024).contains(&n) {
        return None;
    }
    let mut data = vec![0u8; n as usize];
    if unsafe { GetSystemFirmwareTable(RSMB, 0, data.as_mut_ptr(), n) } != n {
        return None;
    }
    let mut tail = &data[8..];
    let mut modules = std::collections::BTreeMap::new();
    while tail.len() >= 4 && tail[0] != 127 {
        let len = tail[1] as usize;
        if len < 4 {
            break;
        }
        let Some(row) = tail.get(..len) else { break };
        if row[0] == 17 && len >= 21 && !matches!(u16::from_le_bytes([row[12], row[13]]), 0 | 65535)
        {
            let kind = match row[18] {
                18 => "DDR",
                19 => "DDR2",
                24 => "DDR3",
                26 => "DDR4",
                27 => "LPDDR",
                28 => "LPDDR2",
                29 => "LPDDR3",
                30 => "LPDDR4",
                34 => "DDR5",
                35 => "LPDDR5",
                _ => "RAM",
            };
            let speed = [32, 21].into_iter().find_map(|i| {
                let s = u16::from_le_bytes(row.get(i..i + 2)?.try_into().ok()?);
                (!matches!(s, 0 | 65535)).then_some(s)
            });
            let key = speed.map_or_else(|| kind.to_owned(), |s| format!("{kind} {s} MT/s"));
            *modules.entry(key).or_insert(0usize) += 1;
        }
        let Some(end) = tail[len..].windows(2).position(|w| w == [0, 0]) else {
            break;
        };
        tail = &tail[len + end + 2..];
    }
    (!modules.is_empty()).then(|| {
        modules
            .into_iter()
            .map(|(k, n)| format!("{n} × {k}"))
            .collect::<Vec<_>>()
            .join(" · ")
    })
}

fn cpu_model() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        if __cpuid(0x80000000).eax >= 0x80000004 {
            let mut bytes = Vec::with_capacity(48);
            for leaf in 0x80000002..=0x80000004 {
                let regs = __cpuid(leaf);
                for word in [regs.eax, regs.ebx, regs.ecx, regs.edx] {
                    bytes.extend(word.to_le_bytes());
                }
            }
            let name = String::from_utf8_lossy(&bytes);
            let name = name.trim_matches(char::from(0)).trim();
            if !name.is_empty() {
                return name.to_owned();
            }
        }
    }
    std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default()
}
