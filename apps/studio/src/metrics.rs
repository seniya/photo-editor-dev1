//! 선택적 오너 측정 CSV. 화면 광자 지연이나 전체 GPU 메모리를 추정하지 않는다.
use std::{
    fs::{File, OpenOptions},
    io::{BufWriter, Write},
    path::Path,
    time::Instant,
};

/// 최대 20만 행, 고정 크기 버퍼로 장시간 측정의 메모리 사용을 제한한다.
pub struct Metrics {
    writer: Option<BufWriter<File>>,
    start: Instant,
    rows: u32,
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
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 파일 생성은 기존 자료를 보존하고 입력이 없는 표본을 0ms로 꾸미지 않는다.
    #[test]
    fn csv_preserves_existing_files_and_missing_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frames.csv");
        let mut metrics = Metrics {
            writer: Some(Metrics::writer(&path).unwrap()),
            start: Instant::now(),
            rows: 0,
        };
        metrics.record("library", 12.5, None, (1024, 0));
        drop(metrics);
        assert!(Metrics::writer(&path).is_err());
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains(",library,12.500,,1024,0"));
        assert_eq!(text.lines().count(), 2);
    }
}
