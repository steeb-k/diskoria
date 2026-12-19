//! Physical disk model for UI (WMI-backed on Windows).

use crate::partition_info::PartitionInfo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Hdd,
    Ssd,
    SdCard,
    Flash,
    /// eMMC (tablets / embedded)
    EMmc,
    Unknown,
}

impl MediaKind {
    pub fn label(self) -> &'static str {
        match self {
            MediaKind::Hdd => "HDD",
            MediaKind::Ssd => "SSD",
            MediaKind::SdCard => "SD card",
            MediaKind::Flash => "Flash",
            MediaKind::EMmc => "eMMC",
            MediaKind::Unknown => "Unknown",
        }
    }
}

/// Disk partition table as reported by Windows `MSFT_Disk.PartitionStyle` (Storage WMI).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartitionTableStyle {
    Mbr,
    Gpt,
    /// No partition table signature (blank / not initialized).
    Raw,
    Unknown,
}

impl PartitionTableStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            PartitionTableStyle::Mbr => "MBR",
            PartitionTableStyle::Gpt => "GPT",
            PartitionTableStyle::Raw => "Uninitialized",
            PartitionTableStyle::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusKind {
    Nvme,
    Sata,
    Usb,
    /// Universal Flash Storage (common on mobile; rare on Windows but may appear in WMI).
    Ufs,
}

impl BusKind {
    pub fn label(self) -> &'static str {
        match self {
            BusKind::Nvme => "NVMe",
            BusKind::Sata => "SATA",
            BusKind::Usb => "USB",
            BusKind::Ufs => "UFS",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DetectedDrive {
    pub disk_number: u32,
    /// e.g. `\\.\PhysicalDrive0` — used for raw read access.
    pub device_id: String,
    /// Full model string from WMI (for future sector I/O / tooltips).
    #[allow(dead_code)]
    pub model: String,
    /// Serial number from WMI `Win32_DiskDrive.SerialNumber` (trimmed). Falls back to `"unknown"`.
    pub serial: String,
    /// PNP device ID from WMI, used to correlate with SMART `MSStorageDriver_FailurePredictStatus`.
    pub pnp_device_id: String,
    /// Raw size in bytes from Win32_DiskDrive.
    #[allow(dead_code)]
    pub size_bytes: i64,
    pub media: MediaKind,
    pub bus: BusKind,
    /// One-line label for the combo box
    pub summary: String,
    /// Mounted volumes on this physical disk (for speed test).
    pub partitions: Vec<PartitionInfo>,
    /// From `MSFT_Disk.PartitionStyle` when available.
    pub partition_style: PartitionTableStyle,
}

impl DetectedDrive {
    /// Returns a sanitized `model-serial` string suitable for use as a filename stem.
    /// Non-alphanumeric characters are replaced with dashes; runs of dashes are collapsed.
    pub fn safe_filename_stem(&self) -> String {
        let raw = format!("{}-{}", self.model, self.serial);
        let mut out = String::with_capacity(raw.len());
        let mut last_dash = false;
        for ch in raw.chars() {
            if ch.is_alphanumeric() {
                out.push(ch);
                last_dash = false;
            } else if !last_dash {
                out.push('-');
                last_dash = true;
            }
        }
        out.trim_matches('-').to_string()
    }

    /// Mounted volumes as `C:\, D:\` on Windows / `/, /home` on Linux
    /// (sorted, unique).
    pub fn mounts_display(&self) -> String {
        let mut parts: Vec<String> = self
            .partitions
            .iter()
            .filter_map(|p| crate::partition_info::display_mount(&p.mount_point))
            .collect();
        parts.sort();
        parts.dedup();
        if parts.is_empty() {
            "—".to_string()
        } else {
            parts.join(", ")
        }
    }

    pub fn best_speed_test_partition_index(&self) -> Option<usize> {
        crate::partition_info::best_speed_test_partition_index(&self.partitions)
    }

    /// Identity for the cross-window "drive under test" registry: the device
    /// path a test worker opens (`\\.\PhysicalDrive1`, `/dev/sdb`), which is
    /// unique per attached disk and does not move while the disk is attached.
    ///
    /// Deliberately **not** the serial. That is a firmware-reported string and
    /// is not unique: two identical drives can report the same one, and then
    /// testing either grays out both (KI-63). Falls back to the disk number
    /// only if the path is somehow empty.
    pub fn lock_key(&self) -> String {
        let path = self.device_id.trim();
        if path.is_empty() {
            format!("disk{}", self.disk_number)
        } else {
            path.to_string()
        }
    }

    /// Whether background monitoring and the tray should cover this drive.
    ///
    /// `include_usb` is [`crate::app_settings::Settings::tray_usb_drives`]. The
    /// poll and the tray must ask the *same* question — an icon whose drive
    /// nothing polls would sit there permanently grey — which is why this is
    /// one function rather than a filter repeated at each site.
    pub fn is_monitored(&self, include_usb: bool) -> bool {
        match self.bus {
            BusKind::Nvme | BusKind::Sata | BusKind::Ufs => true,
            BusKind::Usb => include_usb,
        }
    }

    pub fn format_size(bytes: i64) -> String {
        if bytes <= 0 {
            return "—".to_string();
        }
        let gb = 1024_i64.pow(3);
        let tb = 1024_i64.pow(4);
        if bytes >= tb {
            format!("{:.2} TB", bytes as f64 / tb as f64)
        } else if bytes >= gb {
            format!("{:.0} GB", bytes as f64 / gb as f64)
        } else {
            let mb = 1024_i64.pow(2);
            format!("{:.0} MB", bytes as f64 / mb as f64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(serial: &str, disk_number: u32) -> DetectedDrive {
        DetectedDrive {
            disk_number,
            device_id: String::new(),
            model: String::new(),
            serial: serial.into(),
            pnp_device_id: String::new(),
            size_bytes: 0,
            media: MediaKind::Ssd,
            bus: BusKind::Nvme,
            summary: String::new(),
            partitions: Vec::new(),
            partition_style: PartitionTableStyle::Unknown,
        }
    }

    fn on_bus(bus: BusKind) -> DetectedDrive {
        DetectedDrive { bus, ..drive("S", 0) }
    }

    #[test]
    fn usb_is_the_only_opt_in_bus() {
        for bus in [BusKind::Nvme, BusKind::Sata, BusKind::Ufs] {
            assert!(on_bus(bus).is_monitored(false), "{bus:?} is always monitored");
            assert!(on_bus(bus).is_monitored(true));
        }
        assert!(!on_bus(BusKind::Usb).is_monitored(false));
        assert!(on_bus(BusKind::Usb).is_monitored(true));
    }

    fn at(path: &str, serial: &str, disk_number: u32) -> DetectedDrive {
        DetectedDrive { device_id: path.into(), ..drive(serial, disk_number) }
    }

    #[test]
    fn lock_key_is_the_device_path() {
        assert_eq!(at(r"\\.\PhysicalDrive2", "ABC123", 2).lock_key(), r"\\.\PhysicalDrive2");
        assert_eq!(at("  /dev/sdb ", "ABC123", 1).lock_key(), "/dev/sdb");
    }

    /// KI-63: two identical drives reporting one serial are still two drives.
    #[test]
    fn lock_key_separates_drives_that_share_a_serial() {
        let a = at(r"\\.\PhysicalDrive0", "0000_0000_0000_0001.", 0);
        let b = at(r"\\.\PhysicalDrive1", "0000_0000_0000_0001.", 1);
        assert_ne!(a.lock_key(), b.lock_key());
    }

    #[test]
    fn lock_key_falls_back_to_disk_number_when_path_missing() {
        assert_eq!(drive("ABC123", 3).lock_key(), "disk3");
        assert_ne!(drive("ABC123", 0).lock_key(), drive("ABC123", 1).lock_key());
    }
}
