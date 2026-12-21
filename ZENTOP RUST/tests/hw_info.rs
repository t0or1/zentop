#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use zentop::hw_info::{HwInfo, short_vendor};

struct Fixture {
    root: tempfile::TempDir,
    info: HwInfo,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let info = HwInfo::with_roots(root.path().join("sys"), root.path());
        Self { root, info }
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.path().join(rel)
    }
}

#[test]
fn cpu_uses_preferred_key_and_caches_a_clean_name() {
    let f = Fixture::new();
    f.write(
        "proc/cpuinfo",
        "Hardware: Backup (TM) board\nmodel name\t: Intel(R)   Core(TM) CPU\n",
    );
    assert_eq!(f.info.cpu_model(), "Intel Core CPU");
    f.write("proc/cpuinfo", "Hardware: Backup (TM) board\n");
    assert_eq!(f.info.cpu_model(), "Intel Core CPU");
    let other = HwInfo::with_roots(f.path("sys"), f.root.path());
    assert_eq!(other.cpu_model(), "Backup board");
    assert_eq!(short_vendor("Realtek Semiconductor Co., Ltd."), "Realtek");
    assert_eq!(
        short_vendor("Advanced Micro Devices, Inc. [AMD/ATI]"),
        "AMD"
    );
}

#[test]
fn device_names_follow_bus_parents_and_cache_canonical_paths() {
    let f = Fixture::new();
    f.write(
        "usr/share/hwdata/pci.ids",
        "8086  Intel Corporation\n\t1234  Generic Wi-Fi\n\t\t8086 0001  Wi-Fi 6 AX201\n",
    );
    for (field, value) in [
        ("vendor", "0x8086"),
        ("device", "0x1234"),
        ("subsystem_vendor", "0x8086"),
        ("subsystem_device", "0x0001"),
    ] {
        f.write(&format!("sys/devices/pci/{field}"), value);
    }
    let parent = f.path("sys/devices/pci");
    symlink("/sys/bus/pci", parent.join("subsystem")).unwrap();
    let node = parent.join("child");
    fs::create_dir(&node).unwrap();
    assert_eq!(
        f.info.device_name(&node).as_deref(),
        Some("Intel Wi-Fi 6 AX201")
    );
    let alias = f.path("sys/alias");
    symlink(&node, &alias).unwrap();
    f.write("sys/devices/pci/subsystem_vendor", "0x9999");
    assert_eq!(
        f.info.device_name(&alias).as_deref(),
        Some("Intel Wi-Fi 6 AX201")
    );
    let uncached = HwInfo::with_roots(f.path("sys"), f.root.path());
    assert_eq!(
        uncached.device_name(&alias).as_deref(),
        Some("Intel Generic Wi-Fi")
    );

    f.write("sys/devices/usb/product", "Vendor Y Device X");
    f.write("sys/devices/usb/manufacturer", "Vendor Y");
    let usb = f.path("sys/devices/usb");
    symlink("/sys/bus/usb", usb.join("subsystem")).unwrap();
    assert_eq!(
        f.info.device_name(usb).as_deref(),
        Some("Vendor Y Device X")
    );
    assert_eq!(f.info.device_name(f.path("sys/missing")), None);
}

#[test]
fn dmi_formats_board_and_mixed_memory_modules() {
    let f = Fixture::new();
    assert_eq!(f.info.ram_summary(), "");
    assert_eq!(f.info.board_name(), None);
    f.write("sys/class/dmi/id/board_vendor", "ASRock Corporation\n");
    f.write("sys/class/dmi/id/board_name", "To Be Filled By O.E.M.\n");
    assert_eq!(f.info.board_name(), None);
    f.write("sys/class/dmi/id/board_name", "A520M-HDV\n");
    assert_eq!(f.info.board_name().as_deref(), Some("ASRock A520M-HDV"));
    f.write(
        "run/udev/data/+dmi:id",
        "E:MEMORY_DEVICE_0_PRESENT=1\n\
         E:MEMORY_DEVICE_0_SIZE=4294967296\n\
         E:MEMORY_DEVICE_0_FORM_FACTOR=Row Of Chips\n\
         E:MEMORY_DEVICE_0_TYPE=DDR4\n\
         E:MEMORY_DEVICE_0_CONFIGURED_SPEED_MTS=2666\n\
         E:MEMORY_DEVICE_0_SPEED_MTS=1600\n\
         E:MEMORY_DEVICE_1_SIZE=8589934592\n\
         E:MEMORY_DEVICE_1_FORM_FACTOR=SODIMM\n\
         E:MEMORY_DEVICE_1_SPEED_MTS=2400\n\
         E:MEMORY_DEVICE_2_PRESENT=0\n",
    );
    assert_eq!(
        f.info.ram_summary(),
        "DDR4 · 2400 MT/s · 4 GB soldered + 8 GB SODIMM (2 of 3 slots)"
    );
}

#[test]
fn swap_describes_compression_files_partitions_and_cache() {
    let f = Fixture::new();
    assert_eq!(f.info.swap_summary(), "");
    f.write(
        "proc/swaps",
        "Filename Type Size Used Priority\n\
         /dev/zram0 partition 4096 128 5\n\
         /swap\\040file file 4096 0 -2\n\
         /dev/nvme0n1p3 partition 4096 128 -3\n",
    );
    f.write("sys/block/zram0/comp_algorithm", "lzo lz4 [zstd]\n");
    f.write("sys/block/zram0/mm_stat", "3100 1000 4096\n");
    f.write("sys/module/zswap/parameters/enabled", "Y\n");
    f.write("sys/module/zswap/parameters/compressor", "lz4\n");
    assert_eq!(
        f.info.swap_summary(),
        "zram · zstd · 3.1:1 + file /swap file + partition nvme0n1p3 + zswap cache (lz4)"
    );
}

#[test]
fn networking_uses_lowest_metric_up_default_route_or_an_up_interface() {
    let f = Fixture::new();
    f.write(
        "proc/net/route",
        "eth9 00000000 00000000 0000 0 0 0 00000000\n\
         eth0 00000000 00000000 0003 0 0 100 00000000\n\
         wlan0 00000000 00000000 0003 0 0 10 00000000\n\
         local 000000FF 00000000 0003 0 0 0 FFFFFFFF\n",
    );
    f.write("sys/class/net/wlan0/speed", "2500\n");
    fs::create_dir(f.path("sys/class/net/wlan0/wireless")).unwrap();
    assert_eq!(f.info.net_summary(), "wlan0 · Wi-Fi · 2.5 Gb/s");
    f.write("proc/net/route", "");
    f.write("sys/class/net/lo/operstate", "up\n");
    f.write("sys/class/net/eth0/operstate", "up\n");
    f.write("sys/class/net/eth0/type", "1\n");
    f.write("sys/class/net/eth0/speed", "100\n");
    assert_eq!(f.info.net_summary(), "eth0 · Ethernet · 100 Mb/s");
}

#[test]
fn hardware_descriptions_use_the_active_numeric_locale() {
    struct NumericLocale {
        current: libc::locale_t,
        previous: libc::locale_t,
    }

    impl Drop for NumericLocale {
        fn drop(&mut self) {
            // SAFETY: restore this thread's previous locale before freeing the one we created.
            unsafe {
                libc::uselocale(self.previous);
                libc::freelocale(self.current);
            }
        }
    }

    // SAFETY: this only changes the current test thread's locale, and the guard restores it.
    let current = unsafe {
        libc::newlocale(
            libc::LC_NUMERIC_MASK,
            c"es_AR.UTF-8".as_ptr(),
            std::ptr::null_mut(),
        )
    };
    if current.is_null() {
        eprintln!("es_AR.UTF-8 locale is unavailable");
        return;
    }
    let _locale = NumericLocale {
        current,
        previous: unsafe { libc::uselocale(current) },
    };

    let f = Fixture::new();
    f.write(
        "proc/net/route",
        "eth0 00000000 00000000 0003 0 0 10 00000000\n",
    );
    f.write("sys/class/net/eth0/speed", "2500\n");
    f.write(
        "proc/swaps",
        "Filename Type Size Used Priority\n/dev/zram0 partition 4096 128 5\n",
    );
    f.write("sys/block/zram0/mm_stat", "3100 1000 4096\n");
    f.write(
        "run/udev/data/+dmi:id",
        "E:MEMORY_DEVICE_0_SIZE=1610612736\n",
    );
    assert_eq!(f.info.net_summary(), "eth0 · 2,5 Gb/s");
    assert_eq!(f.info.swap_summary(), "zram · 3,1:1");
    assert_eq!(f.info.ram_summary(), "1,5 GB");
}
