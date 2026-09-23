//! 프로세스 전체 메모리 관측과 논리 상주 회계의 대조.
//!
//! [`crate::resident_budget`]는 소유 수명이 분명한 센서·GPU 타깃·출력 버퍼·UI 텍스처만
//! 예약한다. 드라이버·OS·할당기·SQLite 페이지 캐시·JPEG 해독기의 실제 사용은 예약으로
//! 막을 수 없으므로, 이 모듈은 관측값(RSS, wgpu 할당기 보고)을 함께 적어
//! “회계 밖”이 얼마인지 보여 준다. 관측은 진단용이며 입장 판정에 쓰지 않는다.

/// SQLite 연결별 페이지 캐시 상한(`PRAGMA cache_size`). catalog의 설정과 같아야 한다.
pub const CATALOG_PAGE_CACHE_BYTES: u64 = 16 * 1024 * 1024;
/// 썸네일 캐시 DB 연결의 페이지 캐시 상한.
pub const THUMBNAIL_PAGE_CACHE_BYTES: u64 = 4 * 1024 * 1024;

/// 한 시점의 관측.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// 프로세스 상주 메모리(RSS). 지원하지 않는 플랫폼에서는 `None`.
    pub rss_bytes: Option<u64>,
    /// 논리 상주 예약 합계.
    pub ledger_bytes: u64,
    /// 종류별 예약(sensor, gpu, export, ui_texture).
    pub by_kind: [u64; 4],
    /// wgpu 할당기가 보고한 (할당, 예약 블록) 바이트. 백엔드가 지원하지 않으면 `None`.
    pub gpu_allocator: Option<(u64, u64)>,
}

impl Snapshot {
    /// 현재 프로세스를 관측한다. GPU 디바이스가 없으면 할당기 보고를 생략한다.
    pub fn take(device: Option<&wgpu::Device>) -> Self {
        let (ledger_bytes, by_kind) = crate::resident_budget::global().usage();
        Self {
            rss_bytes: process_rss_bytes(),
            ledger_bytes,
            by_kind,
            gpu_allocator: device
                .and_then(wgpu::Device::generate_allocator_report)
                .map(|r| (r.total_allocated_bytes, r.total_reserved_bytes)),
        }
    }

    /// 경로 없는 한 줄 보고. RSS에서 CPU 쪽 예약(센서·출력·UI 텍스처 사본)을 뺀 값을
    /// 회계 밖으로 적는다. GPU 타깃 예약은 VRAM이므로 RSS 차감에 넣지 않는다.
    pub fn report(&self) -> String {
        let cpu_ledger = self.by_kind[0] + self.by_kind[2] + self.by_kind[3];
        let rss = self
            .rss_bytes
            .map_or("unmeasured".to_string(), |v| v.to_string());
        let unaccounted = self.rss_bytes.map_or("unmeasured".to_string(), |v| {
            v.saturating_sub(cpu_ledger).to_string()
        });
        let gpu = self
            .gpu_allocator
            .map_or("unreported".to_string(), |(a, r)| {
                format!("allocated={a} reserved={r}")
            });
        format!(
            "memory_snapshot rss={rss} ledger={} cpu_ledger={cpu_ledger} rss_outside_ledger={unaccounted} gpu_allocator[{gpu}] gpu_ledger={} fixed_caps[catalog_page_cache={}/connection thumbnail_page_cache={}]; observation only, not an admission limit",
            self.ledger_bytes,
            self.by_kind[1],
            CATALOG_PAGE_CACHE_BYTES,
            THUMBNAIL_PAGE_CACHE_BYTES
        )
    }
}

/// Linux `/proc/self/status`의 VmRSS를 바이트로 읽는다.
#[cfg(target_os = "linux")]
fn process_rss_bytes() -> Option<u64> {
    parse_vm_rss(&std::fs::read_to_string("/proc/self/status").ok()?)
}

/// 다른 플랫폼은 아직 관측하지 않는다. Windows는 `scripts/measure-studio.ps1`의 외부 측정을 쓴다.
#[cfg(not(target_os = "linux"))]
fn process_rss_bytes() -> Option<u64> {
    None
}

/// `VmRSS:   12345 kB` 줄을 바이트로 바꾼다.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_vm_rss(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let mut parts = line.split_whitespace().skip(1);
    let value: u64 = parts.next()?.parse().ok()?;
    match parts.next()? {
        "kB" => value.checked_mul(1024),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// VmRSS 줄만 kB 단위로 해석하고 형식이 다르면 관측하지 않은 것으로 둔다.
    #[test]
    fn parses_vm_rss_in_kilobytes_only() {
        assert_eq!(
            parse_vm_rss("Name:\tstudio\nVmRSS:\t   2048 kB\nVmSwap: 0 kB\n"),
            Some(2048 * 1024)
        );
        assert_eq!(parse_vm_rss("VmRSS: 12 MB\n"), None);
        assert_eq!(parse_vm_rss("Name: x\n"), None);
    }

    /// 보고서는 RSS에서 CPU 쪽 예약만 빼고, 관측할 수 없으면 추정하지 않고 미측정으로 적는다.
    #[test]
    fn report_subtracts_only_cpu_side_reservations() {
        let snapshot = Snapshot {
            rss_bytes: Some(1000),
            ledger_bytes: 700,
            by_kind: [300, 400, 0, 0],
            gpu_allocator: Some((64, 128)),
        };
        let report = snapshot.report();
        assert!(report.contains("cpu_ledger=300"));
        assert!(report.contains("rss_outside_ledger=700"));
        assert!(report.contains("gpu_allocator[allocated=64 reserved=128]"));
        let blind = Snapshot {
            rss_bytes: None,
            gpu_allocator: None,
            ..snapshot
        };
        assert!(blind.report().contains("rss=unmeasured"));
        assert!(blind.report().contains("gpu_allocator[unreported]"));
    }

    /// 실제 프로세스와 GPU에서 관측이 동작하고 UI 텍스처 예약이 원장에 보인다.
    #[test]
    fn live_snapshot_reports_ledger_and_process() {
        let lease = crate::resident_budget::global()
            .reserve_kind(crate::resident_budget::Kind::UiTexture, 4096)
            .unwrap();
        let ctx = photo_gpu::GpuContext::for_tests();
        let snapshot = Snapshot::take(ctx.as_ref().map(|c| c.device()));
        assert!(snapshot.by_kind[3] >= 4096);
        #[cfg(target_os = "linux")]
        assert!(snapshot.rss_bytes.unwrap() > 0);
        println!("{}", snapshot.report());
        drop(lease);
    }
}
