//! 사용자가 검토 후 저장하는 제한된 세션 기록. 자동 저장·전송은 하지 않는다.
use std::{collections::VecDeque, io::Write, path::Path, time::Instant};

pub const NOTICES: &str = include_str!("../../../docs/legal/third-party-notices.md");
const LIMIT: usize = 200;
const MESSAGE_LIMIT: usize = 4096;

/// 창 없이도 패키지와 실행 커밋·피처를 식별할 수 있는 버전 문자열.
pub fn version() -> String {
    format!(
        "studio {} ({}; {}-{}; libraw={})",
        env!("CARGO_PKG_VERSION"),
        env!("STUDIO_REVISION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(feature = "libraw")
    )
}

pub struct Diagnostics {
    started: Instant,
    entries: VecDeque<String>,
    omitted: usize,
    resources: [Option<String>; 2],
    workload: Option<String>,
    commands: Option<String>,
    source: Option<String>,
}
impl Default for Diagnostics {
    /// 세션 단조 시계와 빈 제한 큐를 준비한다.
    fn default() -> Self {
        Self {
            started: Instant::now(),
            entries: VecDeque::new(),
            omitted: 0,
            resources: [None, None],
            workload: None,
            commands: None,
            source: None,
        }
    }
}
impl Diagnostics {
    /// UTF-8 문자 경계에서 메시지를 제한하고 오래된 기록의 탈락 수를 남긴다.
    pub fn record(&mut self, kind: &str, message: &str) {
        if self.entries.len() == LIMIT {
            self.entries.pop_front();
            self.omitted += 1;
        }
        let mut value: String = message.chars().take(MESSAGE_LIMIT).collect();
        if message.chars().count() > MESSAGE_LIMIT {
            value.push_str(" [메시지 잘림]");
        }
        self.entries.push_back(format!(
            "{:.3}s [{kind}] {value}",
            self.started.elapsed().as_secs_f64()
        ));
    }

    /// 자원 관측 두 종류를 별도로 유지해 반복 로그가 원본 진단을 밀어내지 않게 한다.
    pub fn resource(&mut self, source: bool, message: String) {
        self.resources[usize::from(!source)] = Some(message.chars().take(MESSAGE_LIMIT).collect());
    }

    /// 원본 진행과 명령 요약은 오류 이력과 독립된 고정 슬롯에 보관한다.
    pub fn responsiveness(&mut self, source: bool, value: String) {
        let target = if source {
            &mut self.source
        } else {
            &mut self.commands
        };
        *target = Some(value.chars().take(MESSAGE_LIMIT).collect());
    }

    /// 혼합 작업 관측은 고정 슬롯 하나로 유지해 반복 진행이 오류 이력을 밀어내지 않게 한다.
    pub fn workload(&mut self, value: String) {
        self.workload = Some(value.chars().take(MESSAGE_LIMIT).collect());
    }

    /// 사진 바이트 없이 실제 환경과 세션 결과를 사용자가 읽을 수 있는 텍스트로 만든다.
    pub fn report(&self, environment: &str) -> String {
        let workload = self.workload.as_deref().unwrap_or("출력 작업 관측 없음");
        let entries = self.entries.iter().cloned().collect::<Vec<_>>().join("\n");
        let resources = self
            .resources
            .iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let commands = self.commands.as_deref().unwrap_or("명령 측정 없음");
        let source = self.source.as_deref().unwrap_or("원본 진행 관측 없음");
        format!(
            "{}\n{environment}\n\n개인정보: 경로·파일명·카메라 정보가 메시지에 포함될 수 있습니다.\n사진 픽셀·RAW·EXIF 전체·환경 변수 전체는 수집하지 않습니다. 자동 전송 없음.\n최근 {LIMIT}건, 이전 {}건 생략. 세션 종료 시 메모리 기록 소멸.\n\n{entries}\n\n마지막 완료/정리 자원 관측 (실시간 RSS/VRAM 아님):\n{resources}\n\n마지막 혼합 작업 관측 (완료 단계 CPU 시간, 실시간 RSS/VRAM 아님):\n{workload}\n\n원본 준비/명령 응답 관측:\n{source}\n{commands}\n\n재현 메모: 실행 단계 / 기대 결과 / 실제 결과 / Windows·GPU 드라이버·DPI / 자료·캐시 조건\n",
            version(),
            self.omitted,
        )
    }
}

/// 새 파일에만 완성된 보고서를 공개해 기존 자료와 실패 시의 내용을 보존한다.
pub fn save(path: &Path, report: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    file.write_all(report.as_bytes())
        .map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist_noclobber(path)
        .map_err(|e| e.error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 원본/명령 진행을 반복해도 오류 이력을 밀어내거나 문자열 한계를 넘지 않는다.
    #[test]
    fn responsiveness_slots_are_bounded_and_do_not_evict_errors() {
        let mut state = Diagnostics::default();
        state.record("오류", "retained-error");
        for index in 0..1000 {
            state.responsiveness(index % 2 == 0, "한".repeat(10000));
        }
        assert_eq!(
            state.commands.as_ref().unwrap().chars().count(),
            MESSAGE_LIMIT
        );
        assert_eq!(
            state.source.as_ref().unwrap().chars().count(),
            MESSAGE_LIMIT
        );
        assert_eq!(state.entries.len(), 1);
        assert!(state.report("GPU").contains("retained-error"));
    }

    /// 반복 출력 계측은 제한 슬롯을 교체하고 중요한 오류 이력과 별도로 유지된다.
    #[test]
    fn workload_updates_are_bounded_and_keep_error_history() {
        let mut state = Diagnostics::default();
        state.record("오류", "keep-error");
        for _ in 0..1000 {
            state.workload("한".repeat(10000));
        }
        assert_eq!(
            state.workload.as_ref().unwrap().chars().count(),
            MESSAGE_LIMIT
        );
        assert!(state.report("test").contains("keep-error"));
        assert_eq!(state.omitted, 0);
    }

    /// 오류·취소·부분 성공 순서와 한글 경계·용량·누락 안내를 확인한다.
    #[test]
    fn results_are_bounded_and_preserved() {
        let mut log = Diagnostics::default();
        log.record("오류", "가져오기 실패");
        log.record("출력", "2/3 성공 · 1 취소");
        let report = log.report("GPU: test");
        assert!(report.find("가져오기 실패").unwrap() < report.find("2/3 성공").unwrap());
        for _ in 0..LIMIT {
            log.record("정상", &"한".repeat(MESSAGE_LIMIT + 1));
        }
        assert_eq!(log.entries.len(), LIMIT);
        let report = log.report("GPU: test");
        assert!(report.contains("이전 2건 생략"));
        assert!(report.contains("[메시지 잘림]"));
        assert!(!report.contains("가져오기 실패"));
    }
    /// 긴 보정 로그 뒤에도 두 자원 관측이 남고 최신 관측만 교체된다.
    #[test]
    fn resource_snapshots_survive_log_rotation() {
        let mut log = Diagnostics::default();
        log.resource(true, "source-old".into());
        log.resource(false, "gpu-current".into());
        log.resource(true, "source-current".into());
        for _ in 0..LIMIT + 1 {
            log.record("정보", "반복");
        }
        let report = log.report("test");
        assert!(report.contains("source-current"));
        assert!(report.contains("gpu-current"));
        assert!(!report.contains("source-old"));
    }

    /// 저장 충돌·없는 폴더에서 원본을 보존하고 새 보고서만 UTF-8로 저장한다.
    #[test]
    fn report_save_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("진단.txt");
        save(&path, "첫 기록").unwrap();
        assert!(save(&path, "다른 기록").is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "첫 기록");
        assert!(save(&dir.path().join("missing/report.txt"), "실패").is_err());
    }
    /// 배포 버전과 피처를 구분하며 고지 원문을 앱에서 제공한다.
    #[test]
    fn identity_and_notices_are_available() {
        assert!(version().contains(env!("STUDIO_REVISION")));
        assert!(version().contains(&format!("libraw={}", cfg!(feature = "libraw"))));
        assert!(NOTICES.contains("Independent JPEG Group"));
    }
}
