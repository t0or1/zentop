mod atomic_json;
pub mod config;
#[cfg(windows)]
#[path = "windows/counters.rs"]
mod counters;
#[cfg(unix)]
mod drm_memory;
#[cfg_attr(windows, path = "windows/filesystems_data.rs")]
pub mod filesystems_data;
#[cfg(unix)]
mod gpu_devices;
#[cfg_attr(windows, path = "windows/gpu_memory.rs")]
pub mod gpu_memory;
pub mod graphs;
#[cfg_attr(windows, path = "windows/hw_info.rs")]
pub mod hw_info;
mod model;
#[cfg_attr(windows, path = "windows/native.rs")]
pub mod native;
mod navigation;
#[cfg_attr(windows, allow(dead_code))]
mod nvml;
#[cfg(unix)]
pub mod proc_reader;
pub mod process_actions;
pub mod process_feed;
#[cfg_attr(windows, path = "windows/process_scan.rs")]
pub mod process_scan;
#[cfg_attr(windows, path = "windows/resources_data.rs")]
pub mod resources_data;
pub mod scan_cache;
#[cfg_attr(windows, path = "windows/sensors_data.rs")]
pub mod sensors_data;
pub mod tab_filesystems;
pub mod tab_gpu_memory;
pub mod tab_pie;
pub mod tab_processes;
pub mod tab_resources;
pub mod tab_sensors;
pub mod tab_themes;
pub mod table_text;
pub mod theme;
mod trace;
pub mod util;
pub mod version;
pub mod widgets;
pub mod window;
