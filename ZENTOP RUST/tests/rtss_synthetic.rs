#![cfg(windows)]
#[path = "../src/windows/rtss.rs"]
mod rtss;
use std::ptr;
use windows_sys::Win32::{Foundation::*, System::Memory::*};

struct Fixture(HANDLE, MEMORY_MAPPED_VIEW_ADDRESS);
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.1);
            CloseHandle(self.0);
        }
    }
}
impl Fixture {
    fn new() -> Self {
        // Only run in the dedicated Wine test profile, with no RTSS service.
        assert_eq!(
            std::env::var("ZENTOP_ISOLATED_RTSS_TEST").as_deref(),
            Ok("1")
        );
        let key: Vec<_> = "RTSSSharedMemoryV2".encode_utf16().chain([0]).collect();
        let map = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                ptr::null(),
                PAGE_READWRITE,
                0,
                4096,
                key.as_ptr(),
            )
        };
        let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        assert!(!map.is_null());
        if existing {
            unsafe {
                CloseHandle(map);
            }
            panic!("Refusing to touch an existing mapping");
        }
        let view = unsafe { MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 4096) };
        assert!(!view.Value.is_null());
        let result = Self(map, view);
        for (offset, v) in [
            (0, 0x52545353),
            (4, 0x20000),
            (8, 512),
            (12, 128),
            (16, 2),
            (128, 11),
            (640, 22),
            (904, 10),
            (908, 1000),
            (912, 1500),
            (916, 60),
            (920, 8333),
        ] {
            result.write(offset, v);
        }
        result
    }
    fn write(&self, offset: usize, value: u32) {
        assert!(offset <= 4092 && offset.is_multiple_of(4));
        unsafe {
            self.1
                .Value
                .cast::<u32>()
                .add(offset / 4)
                .write_volatile(value);
        }
    }
}
#[test]
#[ignore = "Private Wine profile required"]
fn selects_matching_record_and_converts_units() {
    let _fixture = Fixture::new();
    let f = rtss::read(22).unwrap();
    assert_eq!(f.api, "Vulkan");
    assert_eq!(f.fps, 120.);
    assert!((f.ms - 8.333).abs() < 0.0001);
    assert_eq!(f.end, 1500);
    assert!(rtss::read(44).is_none());
}
#[test]
#[ignore = "Private Wine profile required"]
fn rejects_invalid_headers_offsets_and_spans() {
    let fixture = Fixture::new();
    for (offset, bad, good) in [
        (0, 0xdead, 0x52545353),
        (4, 0x10000, 0x20000),
        (8, 48, 512),
        (12, 4092, 128),
        (16, u32::MAX, 2),
        (908, 0, 1000),
        (912, 1000, 1500),
        (912, 65000, 1500),
    ] {
        fixture.write(offset, bad);
        assert!(rtss::read(22).is_none());
        fixture.write(offset, good);
        assert!(rtss::read(22).is_some());
    }
}
#[test]
#[ignore = "Private Wine profile required"]
fn handles_tick_counter_wrap_and_missing_provider() {
    {
        let fixture = Fixture::new();
        fixture.write(908, u32::MAX - 249);
        fixture.write(912, 250);
        fixture.write(904, 8);
        let frame = rtss::read(22).unwrap();
        assert_eq!(frame.api, "D3D12");
        assert_eq!(frame.fps, 120.);
    }
    assert!(rtss::read(22).is_none());
}
