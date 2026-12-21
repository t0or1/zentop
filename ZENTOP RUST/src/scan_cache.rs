use crate::{
    atomic_json,
    filesystems_data::{Partition, ScanEntry},
};
use gtk::glib::{DateTime, user_cache_dir};
use serde_core::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_core::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::OsString;
#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::{fs, io};

const MAX_ENTRIES: usize = 2000;
const MAX_DISKS: usize = 32;

#[derive(Debug)]
pub struct CachedScan {
    pub scanned_at: i64,
    pub seconds: f64,
    pub used_then: u64,
    pub entries: Vec<ScanEntry>,
    pub(crate) saved: bool,
    item_count: Option<usize>,
    filesystem: Option<(PathBuf, String)>,
}

impl CachedScan {
    /// Number of top-level items before compaction, if the cache recorded it.
    pub fn item_count(&self) -> usize {
        self.item_count.unwrap_or(self.entries.len())
    }
}

pub struct ScanCache {
    path: PathBuf,
    scans: BTreeMap<PathBuf, CachedScan>,
    pub last: Option<PathBuf>,
}

impl Default for ScanCache {
    fn default() -> Self {
        Self::from_path(user_cache_dir().join("zentop/disk_scans.json"))
    }
}

impl ScanCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        let mut cache = Self {
            path: path.into(),
            scans: BTreeMap::new(),
            last: None,
        };
        let Ok(bytes) = fs::read(&cache.path) else {
            return cache;
        };
        // The writer uses fixed, signed triples. Older caches can also
        // contain unsigned sizes, extra fields or individual malformed rows.
        // Fall back to the tolerant decoder only if the typed read fails.
        let mut decoder = serde_json::Deserializer::from_slice(&bytes);
        if let Ok(file) = decoder.deserialize_map(CacheReader)
            && decoder.end().is_ok()
        {
            cache.last = last_path(&file.fields);
            for (mount, disk) in file.scans {
                cache.insert_scan(mount.into(), disk.scan);
            }
            for disk in file.raw_scans {
                if let Some(mount) = disk.mount {
                    cache.insert_scan(mount, disk.scan);
                }
            }
            return cache;
        }
        let Ok(mut root) = serde_json::from_slice::<Value>(&bytes) else {
            return cache;
        };
        cache.last = last_path(&root);
        if let Some(scans) = root.get_mut("scans").and_then(Value::as_object_mut) {
            for (mount, scan) in scans {
                if let Some(scan) = decode_scan(scan) {
                    cache.insert_scan(mount.into(), scan);
                }
            }
        }
        if let Some(scans) = root.get_mut("raw_scans").and_then(Value::as_array_mut) {
            for scan in scans {
                if let Some(mount) = decode_raw_path(&scan["mount_bytes"])
                    && let Some(scan) = decode_scan(scan)
                {
                    cache.insert_scan(mount, scan);
                }
            }
        }
        cache
    }

    fn insert_scan(&mut self, mountpoint: PathBuf, scan: CachedScan) {
        // Retain the latest spelling of equivalent paths for the JSON key.
        self.scans.remove(&mountpoint);
        self.scans.insert(mountpoint, scan);
    }

    pub fn get_scan(&self, mountpoint: impl AsRef<Path>) -> Option<&CachedScan> {
        self.scans.get(mountpoint.as_ref())
    }

    pub(crate) fn get_for_partition(&self, partition: &Partition) -> Option<&CachedScan> {
        self.get_scan(&partition.mountpoint).filter(|scan| {
            scan.filesystem.as_ref().is_none_or(|(device, fstype)| {
                device == &partition.device && fstype == &partition.fstype
            })
        })
    }

    pub(crate) fn forget(&mut self, path: &Path) {
        self.scans.remove(path);
        if self.last.as_deref() == Some(path) {
            self.last = None;
        }
    }

    /// Call after a complete scan, with the entries ordered largest first.
    pub fn put(
        &mut self,
        mountpoint: impl AsRef<Path>,
        sorted: &[ScanEntry],
        seconds: f64,
        used: u64,
    ) -> io::Result<()> {
        self.put_scan(mountpoint.as_ref(), sorted, seconds, used, None)
    }

    pub(crate) fn put_for_partition(
        &mut self,
        partition: &Partition,
        sorted: &[ScanEntry],
        seconds: f64,
    ) -> io::Result<()> {
        self.put_scan(
            &partition.mountpoint,
            sorted,
            seconds,
            partition.used,
            Some((partition.device.clone(), partition.fstype.clone())),
        )
    }

    fn put_scan(
        &mut self,
        mountpoint: &Path,
        sorted: &[ScanEntry],
        seconds: f64,
        used: u64,
        filesystem: Option<(PathBuf, String)>,
    ) -> io::Result<()> {
        let mut entries: Vec<_> = sorted.iter().take(MAX_ENTRIES).cloned().collect();
        if let Some(tail) = sorted.get(MAX_ENTRIES..).filter(|tail| !tail.is_empty()) {
            let bytes = tail
                .iter()
                .fold(0_u64, |sum, item| sum.saturating_add(item.size));
            entries.push(ScanEntry::new(
                format!("{} smaller items", tail.len()),
                bytes,
                false,
            ));
        }
        self.insert_scan(
            mountpoint.to_owned(),
            CachedScan {
                scanned_at: unix_now(),
                seconds,
                used_then: used,
                entries,
                saved: false,
                item_count: Some(sorted.len()),
                filesystem,
            },
        );
        self.last = Some(mountpoint.to_owned());
        while self.scans.len() > MAX_DISKS {
            let Some((path, _)) = self
                .scans
                .iter()
                .filter(|(path, _)| path.as_path() != mountpoint)
                .min_by_key(|(_, scan)| scan.scanned_at)
            else {
                break;
            };
            let path = path.clone();
            self.scans.remove(&path);
        }
        self.save()?;
        for scan in self.scans.values_mut() {
            scan.saved = true;
        }
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        let mut scans = BTreeMap::new();
        let mut raw_scans = Vec::new();
        for (mountpoint, scan) in &self.scans {
            // Keep non-UTF-8 paths separate from the legacy string keys.
            if let Some(mount) = mountpoint.to_str() {
                scans.insert(
                    mount,
                    StoredScan {
                        scan,
                        mount_bytes: None,
                    },
                );
            } else {
                raw_scans.push(StoredScan {
                    scan,
                    mount_bytes: Some(mountpoint.as_os_str().as_encoded_bytes()),
                });
            }
        }
        atomic_json::write(&self.path, 0o700, 64 * 1024, |file| {
            let mut serializer = serde_json::Serializer::new(file);
            let mut root = serializer.serialize_map(None)?;
            root.serialize_entry("version", &1)?;
            root.serialize_entry("scans", &scans)?;
            if !raw_scans.is_empty() {
                root.serialize_entry("raw_scans", &raw_scans)?;
            }
            if let Some(last) = &self.last {
                if let Some(last) = last.to_str() {
                    root.serialize_entry("last", last)?;
                } else {
                    root.serialize_entry("last_bytes", last.as_os_str().as_encoded_bytes())?;
                }
            }
            root.end()
        })
    }

    pub fn age(then: i64) -> String {
        age_at(then, unix_now())
    }
}

fn last_path(root: &Value) -> Option<PathBuf> {
    root["last"]
        .as_str()
        .map(PathBuf::from)
        .or_else(|| decode_raw_path(&root["last_bytes"]))
}

// Keep the small metadata objects flexible, but deserialize the potentially
// tens of thousands of entries without constructing a JSON tree for them.
#[derive(Default)]
struct CacheFile {
    fields: Value,
    scans: BTreeMap<String, Disk>,
    raw_scans: Vec<Disk>,
}

struct CacheReader;
impl<'de> Visitor<'de> for CacheReader {
    type Value = CacheFile;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a scan cache")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<CacheFile, A::Error> {
        let mut file = CacheFile::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "scans" => file.scans = map.next_value()?,
                "raw_scans" => file.raw_scans = map.next_value()?,
                _ => file.fields[key] = map.next_value()?,
            }
        }
        Ok(file)
    }
}

impl<'de> Deserialize<'de> for ScanEntry {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let (name, size, dir) = <(String, i64, bool)>::deserialize(decoder)?;
        Ok(ScanEntry::new(name, size as u64, dir))
    }
}

struct Disk {
    mount: Option<PathBuf>,
    scan: CachedScan,
}
impl<'de> Deserialize<'de> for Disk {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct DiskReader;
        impl<'de> Visitor<'de> for DiskReader {
            type Value = Disk;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a disk scan")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Disk, A::Error> {
                let mut fields = Value::Null;
                let mut rows = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == "entries" {
                        rows = Some(map.next_value::<Vec<ScanEntry>>()?);
                    } else {
                        fields[key] = map.next_value()?;
                    }
                }
                let entries =
                    rows.ok_or_else(|| serde_core::de::Error::missing_field("entries"))?;
                Ok(Disk {
                    scan: scan_with_entries(&fields, entries),
                    mount: decode_raw_path(&fields["mount_bytes"]),
                })
            }
        }
        decoder.deserialize_map(DiskReader)
    }
}

fn decode_raw_path(value: &Value) -> Option<PathBuf> {
    let bytes = value
        .as_array()?
        .iter()
        .map(|byte| u8::try_from(byte.as_u64()?).ok())
        .collect::<Option<Vec<_>>>()?;
    if bytes.is_empty() || bytes.contains(&0) {
        return None;
    }
    #[cfg(unix)]
    let name = OsString::from_vec(bytes);
    #[cfg(windows)]
    let name = OsString::from(String::from_utf8(bytes).ok()?);
    Some(name.into())
}

fn decode_scan(scan: &mut Value) -> Option<CachedScan> {
    let entries: Vec<_> = scan
        .get_mut("entries")?
        .as_array_mut()?
        .iter_mut()
        .filter_map(decode_entry)
        .collect();
    Some(scan_with_entries(scan, entries))
}

fn scan_with_entries(scan: &Value, entries: Vec<ScanEntry>) -> CachedScan {
    let item_count = scan["item_count"]
        .as_u64()
        .and_then(|count| usize::try_from(count).ok())
        .filter(|&count| count >= entries.len());
    CachedScan {
        scanned_at: scan["scanned_at"].as_i64().unwrap_or_default(),
        seconds: scan["seconds"].as_f64().unwrap_or_default(),
        used_then: byte_count(&scan["used"]).unwrap_or_default(),
        entries,
        saved: true,
        item_count,
        filesystem: decode_raw_path(&scan["device_bytes"])
            .zip(scan["fstype"].as_str().map(str::to_owned)),
    }
}

fn decode_entry(value: &mut Value) -> Option<ScanEntry> {
    let entry = value.as_array_mut()?;
    let [Value::String(name), size, is_dir, ..] = entry.as_mut_slice() else {
        return None;
    };
    Some(ScanEntry::new(
        std::mem::take(name),
        byte_count(size)?,
        is_dir.as_bool()?,
    ))
}

fn byte_count(value: &Value) -> Option<u64> {
    // Vala stores the unsigned bit pattern through JSON-GLib's signed int API.
    value.as_u64().or_else(|| value.as_i64().map(|n| n as u64))
}

struct StoredScan<'a> {
    scan: &'a CachedScan,
    mount_bytes: Option<&'a [u8]>,
}

impl Serialize for StoredScan<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let scan = self.scan;
        let mut fields = serializer.serialize_map(None)?;
        fields.serialize_entry("scanned_at", &scan.scanned_at)?;
        fields.serialize_entry("seconds", &scan.seconds)?;
        fields.serialize_entry("used", &(scan.used_then as i64))?;
        fields.serialize_entry("entries", &StoredEntries(&scan.entries))?;
        if let Some(count) = scan.item_count {
            fields.serialize_entry("item_count", &count)?;
        }
        if let Some((device, fstype)) = &scan.filesystem {
            fields.serialize_entry("device_bytes", device.as_os_str().as_encoded_bytes())?;
            fields.serialize_entry("fstype", fstype)?;
        }
        if let Some(bytes) = self.mount_bytes {
            fields.serialize_entry("mount_bytes", bytes)?;
        }
        fields.end()
    }
}

// Stream borrowed tuples directly into the atomic writer, without building
// a second JSON tree for up to 32 disks of 2000 entries each.
struct StoredEntries<'a>(&'a [ScanEntry]);

impl Serialize for StoredEntries<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            self.0
                .iter()
                .map(|entry| (entry.name.as_str(), entry.size as i64, entry.is_dir)),
        )
    }
}

fn unix_now() -> i64 {
    DateTime::now_utc().map_or(0, |time| time.to_unix())
}

fn age_at(then: i64, now: i64) -> String {
    let elapsed = now.saturating_sub(then);
    match elapsed {
        ..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", elapsed / 60),
        3600..=86399 => format!("{} h ago", elapsed / 3600),
        86400..=172799 => "yesterday".into(),
        172800..=1209599 => format!("{} days ago", elapsed / 86400),
        _ => DateTime::from_unix_local(then)
            .and_then(|date| date.format("%b %d"))
            .map_or_else(|_| String::new(), |date| date.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_age_at_the_vala_boundaries() {
        let now = 1_700_000_000;
        for (elapsed, expected) in [
            (-1, "just now"),
            (59, "just now"),
            (60, "1 min ago"),
            (3599, "59 min ago"),
            (3600, "1 h ago"),
            (86399, "23 h ago"),
            (86400, "yesterday"),
            (172800, "2 days ago"),
            (1209599, "13 days ago"),
        ] {
            assert_eq!(age_at(now - elapsed, now), expected);
        }
        let then = now - 1209600;
        let date = DateTime::from_unix_local(then)
            .unwrap()
            .format("%b %d")
            .unwrap();
        assert_eq!(age_at(then, now), date.as_str());
    }
}
