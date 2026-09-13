//! 선택적 오너 측정 CSV. 화면 광자 지연이나 전체 GPU 메모리를 추정하지 않는다.
use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{BufWriter, Write},
    path::Path,
    time::Instant,
};

const SAMPLE_LIMIT: usize = 4096;

/// 최대 20만 행, 고정 크기 버퍼로 장시간 측정의 메모리 사용을 제한한다.
pub struct Metrics {
    writer: Option<BufWriter<File>>,
    start: Instant,
    rows: u32,
    frames: VecDeque<f64>,
    preview: [VecDeque<f64>; 4],
    preview_input: VecDeque<f64>,
    surface: [[VecDeque<f64>; 3]; 2],
    preview_requests: u64,
    preview_replaced: u64,
    queries: VecDeque<f64>,
    thumbnail_hits: u64,
    thumbnail_misses: u64,
    page_requests: u64,
    page_rejections: u64,
    peak_textures: (u64, u64),
    import_elapsed_ms: f64,
    import_processed: u64,
    import_failed: u64,
    import_attempt: u32,
    import_canceled: u64,
    wal_busy: u64,
    wal_pending_peak: u64,
}
impl Metrics {
    /// 지정한 경우에만 새 파일을 생성한다. 기존 측정 결과는 덮어쓰지 않는다.
    pub fn from_environment() -> Self {
        let path = std::env::var_os("PHOTO_METRICS_PATH");
        let writer = path.and_then(|path| match Self::writer(Path::new(&path)) {
            Ok(writer) => Some(writer),
            Err(error) => {
                eprintln!("측정 CSV 비활성: {error}");
                None
            }
        });
        Self {
            writer,
            start: Instant::now(),
            rows: 0,
            frames: VecDeque::new(),
            preview: Default::default(),
            preview_input: VecDeque::new(),
            surface: Default::default(),
            preview_requests: 0,
            preview_replaced: 0,
            queries: VecDeque::new(),
            thumbnail_hits: 0,
            thumbnail_misses: 0,
            page_requests: 0,
            page_rejections: 0,
            peak_textures: (0, 0),
            import_elapsed_ms: 0.0,
            import_processed: 0,
            import_failed: 0,
            import_attempt: 0,
            import_canceled: 0,
            wal_busy: 0,
            wal_pending_peak: 0,
        }
    }

    /// CSV 열은 단위와 측정 구간을 이름에 담는다.
    fn writer(path: &Path) -> std::io::Result<BufWriter<File>> {
        let mut writer =
            BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
        writeln!(
            writer,
            "elapsed_ms,phase,draw_ms,input_to_present_call_ms,thumb_texture_bytes,preview_texture_bytes"
        )?;
        writer.flush()?;
        Ok(writer)
    }

    /// draw 시작부터 present 호출 반환까지의 CPU 경과와 캐시 텍스처 논리 크기를 기록한다.
    pub fn record(&mut self, phase: &str, draw_ms: f64, input_ms: Option<f64>, bytes: (u64, u64)) {
        push_sample(&mut self.frames, draw_ms);
        self.peak_textures.0 = self.peak_textures.0.max(bytes.0);
        self.peak_textures.1 = self.peak_textures.1.max(bytes.1);
        let Some(writer) = self.writer.as_mut() else {
            return;
        };
        if self.rows >= 200_000 {
            self.writer = None;
            return;
        }
        self.rows += 1;
        let result = writeln!(
            writer,
            "{:.3},{phase},{draw_ms:.3},{},{},{}",
            self.start.elapsed().as_secs_f64() * 1000.0,
            input_ms.map(|v| format!("{v:.3}")).unwrap_or_default(),
            bytes.0,
            bytes.1
        )
        .and_then(|()| {
            if self.rows.is_multiple_of(60) {
                writer.flush()
            } else {
                Ok(())
            }
        });
        if let Err(error) = result {
            eprintln!("측정 CSV 쓰기 중지: {error}");
            self.writer = None;
        }
    }

    /// 완료된 최신 페이지 질의만 제한 표본에 추가한다.
    pub fn record_query(&mut self, elapsed_ms: f64) {
        if elapsed_ms.is_finite() && elapsed_ms >= 0.0 {
            push_sample(&mut self.queries, elapsed_ms);
        }
    }

    /// 페이지 제어 큐의 수락/포화를 제한 카운터로 기록한다.
    pub fn record_page_request(&mut self, accepted: bool) {
        self.page_requests = self.page_requests.saturating_add(1);
        if !accepted {
            self.page_rejections = self.page_rejections.saturating_add(1);
        }
    }

    /// 썸네일 캐시 hit/miss만 세고 사진 식별자나 경로는 보관하지 않는다.
    pub fn record_thumbnail(&mut self, cache_hit: bool) {
        if cache_hit {
            self.thumbnail_hits = self.thumbnail_hits.saturating_add(1);
        } else {
            self.thumbnail_misses = self.thumbnail_misses.saturating_add(1);
        }
    }

    /// 최신 가져오기 진행과 WAL 상한만 보존하고 루트·파일명은 기록하지 않는다.
    #[allow(clippy::too_many_arguments)]
    pub fn record_import(
        &mut self,
        elapsed_ms: f64,
        processed: u64,
        failed: u64,
        attempt: u32,
        done: bool,
        canceled: bool,
        wal_busy: u64,
        wal_pending_frames: u64,
    ) {
        if processed == 0 {
            self.import_elapsed_ms = 0.0;
            self.import_failed = 0;
            self.wal_busy = 0;
            self.wal_pending_peak = 0;
        }
        self.import_elapsed_ms = elapsed_ms.max(self.import_elapsed_ms);
        self.import_processed = processed;
        self.import_failed = failed;
        self.import_attempt = attempt;
        if done && canceled {
            self.import_canceled = self.import_canceled.saturating_add(1);
        }
        self.wal_busy = self.wal_busy.saturating_add(wal_busy);
        self.wal_pending_peak = self.wal_pending_peak.max(wal_pending_frames);
    }

    /// 요청 병합 횟수를 경로 없이 누적한다.
    pub fn record_preview_request(&mut self, replaced: bool) {
        self.preview_requests += 1;
        self.preview_replaced += u64::from(replaced);
    }

    /// 진행 중 계산을 보존하고 최신 편집값만 남긴 UI 프레임 수를 센다.
    pub fn record_preview_deferred(&mut self) {
        self.preview_replaced += 1;
    }

    /// 완료 결과의 큐/작업/출력 복사/표시 호출 반환 구간을 별도로 보존한다.
    pub fn record_preview(
        &mut self,
        queue: f64,
        work: f64,
        copy: f64,
        present: f64,
        input: Option<f64>,
    ) {
        if let Some(input) = input {
            push_sample(&mut self.preview_input, input);
        }
        for (samples, value) in self.preview.iter_mut().zip([queue, work, copy, present]) {
            push_sample(samples, value);
        }
    }

    /// CPU의 서피스 획득/제출/표시 호출 반환을 작업 대기 유무별 제한 표본으로 남긴다.
    pub fn record_surface(&mut self, pending: bool, values: [f64; 3]) {
        for (samples, value) in self.surface[usize::from(pending)].iter_mut().zip(values) {
            push_sample(samples, value);
        }
    }

    /// 경로·사진 내용 없이 최근 질의/프레임·캐시·논리 텍스처 범위를 요약한다.
    pub fn report(&self) -> String {
        let (frame_p50, frame_p95, frame_max) = percentiles(&self.frames);
        let (query_p50, query_p95, query_max) = percentiles(&self.queries);
        let frame_status = limit_status(self.frames.len(), frame_p95, 16.0);
        let query_status = limit_status(self.queries.len(), query_p95, 200.0);
        let wal_status = if self.import_attempt == 0 {
            "INSUFFICIENT"
        } else if self.wal_pending_peak <= 16_384 {
            "PASS"
        } else {
            "WARN"
        };
        let mut surface = String::new();
        for (label, samples) in ["안정", "보정 대기"].into_iter().zip(&self.surface) {
            surface.push_str(&format!(
                "표시 {label}: n={} 획득/submit/present p95={:.3}/{:.3}/{:.3}ms (CPU 호출)\n",
                samples[0].len(),
                percentiles(&samples[0]).1,
                percentiles(&samples[1]).1,
                percentiles(&samples[2]).1
            ));
        }
        let preview = format!(
            "미리보기: 제출={} 대기 병합 프레임={} 완료={} · 큐/작업/출력복사/요청→present p95={:.3}/{:.3}/{:.3}/{:.3}ms\n",
            self.preview_requests,
            self.preview_replaced,
            self.preview[0].len(),
            percentiles(&self.preview[0]).1,
            percentiles(&self.preview[1]).1,
            percentiles(&self.preview[2]).1,
            percentiles(&self.preview[3]).1
        );
        format!(
            "{surface}{preview}입력→미리보기 present: n={} p95={:.3}ms (광자 지연 아님)\n탐색 응답성 (최근 최대 {SAMPLE_LIMIT}표본; 세션 메모리; 자동 전송 없음)\n\
             프레임: n={} p50={frame_p50:.3}ms p95={frame_p95:.3}ms max={frame_max:.3}ms\n\
             페이지 질의: n={} p50={query_p50:.3}ms p95={query_p95:.3}ms max={query_max:.3}ms\n\
             페이지 큐: 요청={} 거부={}\n\
             썸네일 캐시: hit={} miss={} · 논리 텍스처 peak={}B/{}B\n\
             가져오기: 시도={} 확인={} 실패={} 경과={:.3}ms 취소={} · WAL busy={} pending_peak={} pages\n\
             제한 판정: frame_p95<16ms={frame_status} · query_p95<200ms={query_status} · WAL_pending<=16384pages={wal_status}\n\
             범위: CPU draw/present 호출 반환과 worker SQLite 질의. 광자 지연·전체 VRAM·Windows D3D12는 별도.",
            self.preview_input.len(),
            percentiles(&self.preview_input).1,
            self.frames.len(),
            self.queries.len(),
            self.page_requests,
            self.page_rejections,
            self.thumbnail_hits,
            self.thumbnail_misses,
            self.peak_textures.0,
            self.peak_textures.1,
            self.import_attempt,
            self.import_processed,
            self.import_failed,
            self.import_elapsed_ms,
            self.import_canceled,
            self.wal_busy,
            self.wal_pending_peak,
        )
    }
}

/// 오래된 측정부터 버려 세션 메모리와 보고서 비용을 고정한다.
fn push_sample(samples: &mut VecDeque<f64>, value: f64) {
    if samples.len() == SAMPLE_LIMIT {
        samples.pop_front();
    }
    samples.push_back(value);
}

/// 빈 표본은 0으로 표시하고 나머지는 nearest-rank p50/p95와 최댓값을 계산한다.
fn percentiles(samples: &VecDeque<f64>) -> (f64, f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut values: Vec<_> = samples.iter().copied().collect();
    values.sort_by(f64::total_cmp);
    let rank = |percent: usize| values[(values.len() * percent).div_ceil(100) - 1];
    (rank(50), rank(95), *values.last().unwrap())
}

/// 표본 20개 전에는 성능 통과를 주장하지 않고 충분한 표본만 상한과 비교한다.
fn limit_status(samples: usize, value: f64, limit: f64) -> &'static str {
    if samples < 20 {
        "INSUFFICIENT"
    } else if value < limit {
        "PASS"
    } else {
        "WARN"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 대기/안정 분포가 섞이지 않으며 표본 수가 상한을 넘지 않는다.
    #[test]
    fn surface_phases_are_bounded_and_separate() {
        let mut metrics = Metrics::from_environment();
        for _ in 0..SAMPLE_LIMIT + 8 {
            metrics.record_surface(true, [2.0, 3.0, 4.0]);
        }
        metrics.record_surface(false, [5.0, 6.0, 7.0]);
        let report = metrics.report();
        assert!(
            report.contains("표시 보정 대기: n=4096 획득/submit/present p95=2.000/3.000/4.000ms")
        );
        assert!(report.contains("표시 안정: n=1 획득/submit/present p95=5.000/6.000/7.000ms"));
    }

    /// 파일 생성은 기존 자료를 보존하고 입력이 없는 표본을 0ms로 꾸미지 않는다.
    #[test]
    fn csv_preserves_existing_files_and_missing_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frames.csv");
        let mut metrics = Metrics {
            writer: Some(Metrics::writer(&path).unwrap()),
            start: Instant::now(),
            rows: 0,
            frames: VecDeque::new(),
            preview: Default::default(),
            preview_input: VecDeque::new(),
            surface: Default::default(),
            preview_requests: 0,
            preview_replaced: 0,
            queries: VecDeque::new(),
            thumbnail_hits: 0,
            thumbnail_misses: 0,
            page_requests: 0,
            page_rejections: 0,
            peak_textures: (0, 0),
            import_elapsed_ms: 0.0,
            import_processed: 0,
            import_failed: 0,
            import_attempt: 0,
            import_canceled: 0,
            wal_busy: 0,
            wal_pending_peak: 0,
        };
        metrics.record("library", 12.5, None, (1024, 0));
        drop(metrics);
        assert!(Metrics::writer(&path).is_err());
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains(",library,12.500,,1024,0"));
        assert_eq!(text.lines().count(), 2);
    }

    /// 제한 표본의 p50/p95와 경로 없는 캐시·텍스처 집계를 고정한다.
    #[test]
    fn bounded_responsiveness_report_uses_recent_samples() {
        let mut metrics = Metrics::from_environment();
        for value in 1..=SAMPLE_LIMIT + 4 {
            metrics.record("library", value as f64, None, (value as u64, 0));
        }
        for value in 1..=100 {
            metrics.record_query(value as f64);
        }
        metrics.record_thumbnail(true);
        metrics.record_thumbnail(false);
        metrics.record_page_request(true);
        metrics.record_page_request(false);
        assert!(
            metrics
                .report()
                .contains("WAL_pending<=16384pages=INSUFFICIENT")
        );
        metrics.record_import(1250.0, 32, 2, 2, true, true, 0, 3);
        let report = metrics.report();
        assert!(report.contains("프레임: n=4096"));
        assert!(report.contains("페이지 질의: n=100 p50=50.000ms p95=95.000ms"));
        assert!(report.contains("hit=1 miss=1"));
        assert!(report.contains("페이지 큐: 요청=2 거부=1"));
        assert!(report.contains("시도=2 확인=32 실패=2 경과=1250.000ms 취소=1"));
        assert!(report.contains("pending_peak=3 pages"));
        assert!(report.contains("frame_p95<16ms=WARN"));
        assert!(report.contains("query_p95<200ms=PASS"));
        assert!(report.contains("WAL_pending<=16384pages=PASS"));
        assert!(!report.contains("/home/"));
    }
}

/// 명령 대기/처리는 종류별 최근128개만 보관하며 파일 식별자는 저장하지 않는다.
#[derive(Clone, Default)]
pub struct Commands {
    analysis: Option<String>,
    xmp: Option<String>,
    image: Option<String>,
    samples: [VecDeque<(f64, f64)>; 2],
    counts: [u64; 2],
    failures: [u64; 2],
}

impl Commands {
    /// 분석 진단은 고정 길이 슬롯에만 저장한다.
    pub fn analysis(&mut self, report: String) {
        self.analysis = Some(report.chars().take(2048).collect());
    }

    /// XMP 관측도 고정 길이 슬롯에 보관하며 명령 표본을 유지한다.
    pub fn xmp(&mut self, report: String) {
        self.xmp = Some(report.chars().take(1024).collect());
    }

    /// 이미지 작업 관측은 고정 슬롯에만 저장하여 명령 표본과 오류 이력을 밀어내지 않는다.
    pub fn image(&mut self, report: String) {
        self.image = Some(report.chars().take(2048).collect());
    }

    /// writer의 짧은 계측 잠금 안에서 유한 표본만 추가한다.
    pub fn record(&mut self, kind: usize, queue_ms: f64, handler_ms: f64, success: bool) {
        if kind > 1
            || !queue_ms.is_finite()
            || !handler_ms.is_finite()
            || queue_ms < 0.
            || handler_ms < 0.
        {
            return;
        }
        self.counts[kind] = self.counts[kind].saturating_add(1);
        self.failures[kind] = self.failures[kind].saturating_add(u64::from(!success));
        let samples = &mut self.samples[kind];
        if samples.len() == 128 {
            samples.pop_front();
        }
        samples.push_back((queue_ms, handler_ms));
    }

    /// 큐 대기와 writer 처리의 p95를 구분한다. 처리에는 결과 전달 대기가 포함될 수 있다.
    pub fn report(&self) -> String {
        let mut report = String::from(
            "command_metrics samples≤128/kind; queue=request acceptance→handler start; handler includes DB/XMP and result delivery; not input-to-present\n",
        );
        for (kind, name) in ["page", "save"].iter().enumerate() {
            let mut queue: Vec<_> = self.samples[kind].iter().map(|sample| sample.0).collect();
            let mut work: Vec<_> = self.samples[kind].iter().map(|sample| sample.1).collect();
            queue.sort_by(f64::total_cmp);
            work.sort_by(f64::total_cmp);
            let index = (queue.len() * 95).div_ceil(100).saturating_sub(1);
            report.push_str(&format!(
                "{name} processed={} failed={} recent={} queue_p95_ms={:.3} handler_p95_ms={:.3}\n",
                self.counts[kind],
                self.failures[kind],
                queue.len(),
                queue.get(index).copied().unwrap_or(0.),
                work.get(index).copied().unwrap_or(0.)
            ));
        }
        if let Some(analysis) = &self.analysis {
            report.push_str(analysis);
        }
        if let Some(xmp) = &self.xmp {
            report.push_str(xmp);
        }
        if let Some(image) = &self.image {
            report.push_str(image);
        }
        report
    }
}

#[cfg(test)]
mod command_tests {
    use super::*;

    /// 오래된 느린 표본을 버리고 종류/실패 집계를 분리하며 잘못된 수치를 거부한다.
    #[test]
    fn command_windows_are_bounded_and_separate_queue_from_handler() {
        let mut metrics = Commands::default();
        metrics.record(0, 9999., 8888., true);
        for _ in 0..128 {
            metrics.record(0, 2., 3., true);
        }
        metrics.record(1, 5., 7., false);
        metrics.record(1, f64::NAN, 0., true);
        assert_eq!(metrics.samples[0].len(), 128);
        assert_eq!(metrics.counts, [129, 1]);
        let report = metrics.report();
        assert!(report.contains(
            "page processed=129 failed=0 recent=128 queue_p95_ms=2.000 handler_p95_ms=3.000"
        ));
        assert!(report.contains(
            "save processed=1 failed=1 recent=1 queue_p95_ms=5.000 handler_p95_ms=7.000"
        ));
        assert!(!report.contains("9999"));
    }
    /// 반복 이미지 진단은 고정 슬롯만 교체하고 기존 페이지/저장 표본을 보존한다.
    #[test]
    fn image_diagnostics_are_bounded_without_erasing_commands() {
        let mut metrics = Commands::default();
        metrics.record(1, 2., 3., true);
        for _ in 0..100 {
            metrics.image("한".repeat(10000));
        }
        assert_eq!(metrics.image.as_ref().unwrap().chars().count(), 2048);
        assert!(metrics.report().contains("save processed=1"));
    }
}

#[cfg(test)]
mod xmp_tests {
    use super::*;

    /// 긴 XMP 진단도 고정 슬롯을 넘지 않으며 페이지/저장 계측을 밀어내지 않는다.
    #[test]
    fn xmp_slot_is_bounded_and_preserves_command_samples() {
        let mut metrics = Commands::default();
        metrics.record(1, 2., 3., true);
        metrics.xmp("x".repeat(5000));
        assert_eq!(metrics.xmp.as_ref().unwrap().len(), 1024);
        assert!(metrics.report().contains("save processed=1"));
        metrics.xmp("xmp_workload active=0".into());
        assert!(metrics.report().contains("xmp_workload active=0"));
    }
}

#[cfg(test)]
mod analysis_tests {
    use super::*;
    /// 분석 슬롯도 고정 길이이며 다른 진단·명령 표본을 지우지 않는다.
    #[test]
    fn bounded_analysis_report_keeps_other_metrics() {
        let mut metrics = Commands::default();
        metrics.record(0, 1., 2., true);
        metrics.xmp("xmp marker".into());
        metrics.analysis("x".repeat(10000));
        assert_eq!(metrics.analysis.as_ref().unwrap().len(), 2048);
        assert!(metrics.report().contains("page processed=1"));
        assert!(metrics.report().contains("xmp marker"));
    }
}
