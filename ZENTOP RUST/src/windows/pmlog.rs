// AMD ADL public headers adl_structures.h and adl_defines.h (PMLog).
#[repr(C)]
pub(super) struct Log {
    size: i32,
    // ADLSingleSensorData { supported, value }
    sensors: [[i32; 2]; 256],
}
impl Log {
    pub fn new() -> Self {
        Self {
            size: size_of::<Self>() as i32,
            sensors: [[0; 2]; 256],
        }
    }
    pub fn readings(&self) -> Vec<(usize, &'static str, &'static str, &'static str, f64)> {
        [
            (8, "GPU", "Temperature", "Edge"),
            (9, "GPU", "Temperature", "Memory"),
            (23, "GPU", "Power", "ASIC"),
            (27, "GPU", "Temperature", "Hot spot"),
            (28, "GPU", "Temperature", "Graphics"),
            (32, "CPU", "Temperature", "CPU"),
            (33, "CPU", "Power", "CPU"),
            (73, "GPU", "Power", "Board"),
        ]
        .into_iter()
        .filter_map(|(index, device, kind, label)| {
            let [supported, value] = self.sensors[index];
            let valid = if kind == "Power" {
                (0..=2000).contains(&value)
            } else {
                (1..=180).contains(&value)
            };
            (supported == 1 && valid).then_some((index, device, kind, label, value as f64))
        })
        .collect()
    }
}
#[test]
fn apu_metrics_require_supported_and_valid_samples() {
    let mut data = Log::new();
    assert_eq!(data.size, 2052);
    data.sensors[8] = [0, 88];
    data.sensors[23] = [1, -1];
    data.sensors[27] = [1, 65535];
    assert!(data.readings().is_empty());
    data.sensors[32] = [1, 46];
    data.sensors[33] = [1, 23];
    data.sensors[8] = [1, 40];
    data.sensors[23] = [1, 13];
    let values = data.readings();
    assert_eq!(values.len(), 4);
    assert!(values.contains(&(32, "CPU", "Temperature", "CPU", 46.)));
    assert!(values.contains(&(33, "CPU", "Power", "CPU", 23.)));
    assert!(values.contains(&(23, "GPU", "Power", "ASIC", 13.)));
}
