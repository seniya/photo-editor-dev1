//! 가져오기 창의 복사·이동 계획과 실행(Lightroom Import: Copy/Move/Add, roadmap_131 C6).
//!
//! 추가는 기존처럼 원본 위치에 등록한다. 복사·이동은 먼저 파일을 목적지로 옮긴 뒤 목적지를
//! 기존 가져오기(등록)로 넘긴다. 파일 작업은 카탈로그 작업자를 막지 않도록 별도 스레드에서
//! 하며, 복사는 임시 파일에 쓴 뒤 이름을 바꾸고, 이동은 복사본의 SHA-256이 원본과 같을 때만
//! 원본을 지운다. 같은 이름·같은 크기의 파일이 목적지에 있으면 중복으로 보고 건너뛴다.
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 가져오기 방식.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// 원본 위치에 그대로 등록한다.
    #[default]
    Add,
    /// 목적지로 복사한 뒤 등록한다. 원본은 그대로다.
    Copy,
    /// 목적지로 복사·검증한 뒤 원본을 지우고 등록한다.
    Move,
}

/// 가져오기 창의 선택.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    pub source: PathBuf,
    pub mode: Mode,
    pub destination: Option<PathBuf>,
    /// 목적지 아래 `YYYY/YYYY-MM-DD` 폴더로 나눈다.
    pub by_date: bool,
    /// 파일 이름 템플릿. 비어 있으면 원본 이름을 쓴다. `{name}` `{date}` `{seq}`를 지원한다.
    pub rename: String,
}

/// 파일 하나의 계획.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub source: PathBuf,
    pub destination: PathBuf,
    /// 목적지에 같은 이름·크기의 파일이 이미 있어 건너뛴다.
    pub duplicate: bool,
}

/// 원본 폴더 아래(하위 포함)의 RAW 파일을 이름순으로 찾는다.
pub fn raw_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                photo_catalog::RAW_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())
            }) {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// 날짜(연, 월, 일). 촬영 현지 시각을 우선하고 없으면 파일 수정 시각(UTC)을 쓴다.
pub type Date = (i32, u32, u32);

/// 파일 수정 시각(UTC)의 날짜.
pub fn modified_date(path: &Path) -> Option<Date> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let days = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs()
        / 86_400;
    Some(civil_from_days(days as i64))
}

/// 1970-01-01로부터의 일수를 그레고리력 날짜로 바꾼다(Howard Hinnant 알고리즘).
fn civil_from_days(days: i64) -> Date {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
}

/// `YYYY-MM-DDTHH:MM:SS` 현지 시각 문자열의 날짜.
#[cfg_attr(not(feature = "libraw"), allow(dead_code))]
pub fn parse_local_date(text: &str) -> Option<Date> {
    let date = text.get(..10)?;
    let mut parts = date.split('-');
    let y = parts.next()?.parse().ok()?;
    let m = parts.next()?.parse().ok()?;
    let d = parts.next()?.parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// 이름 템플릿을 적용한다. 확장자는 원본을 따른다. 파일 이름에 쓸 수 없는 문자는 `_`로 바꾼다.
pub fn file_name(template: &str, source: &Path, date: Option<Date>, seq: usize) -> String {
    let stem = source
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let ext = source
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    if template.trim().is_empty() {
        return format!("{stem}{ext}");
    }
    let date = date
        .map(|(y, m, d)| format!("{y:04}{m:02}{d:02}"))
        .unwrap_or_else(|| "00000000".into());
    let name = template
        .replace("{name}", &stem)
        .replace("{date}", &date)
        .replace("{seq}", &format!("{seq:04}"));
    let safe: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    format!("{}{ext}", safe.trim())
}

/// 복사·이동 계획을 만든다. 추가 방식이면 빈 계획이다. 목적지 안의 같은 경로가 두 번 나오면 거부한다.
pub fn plan(
    options: &Options,
    files: &[PathBuf],
    date_of: impl Fn(&Path) -> Option<Date>,
) -> Result<Vec<Item>, String> {
    if options.mode == Mode::Add {
        return Ok(Vec::new());
    }
    let root = options
        .destination
        .clone()
        .ok_or("복사·이동할 목적지 폴더를 고르세요.")?;
    if root.starts_with(&options.source) {
        return Err("목적지는 원본 폴더 안쪽일 수 없습니다.".into());
    }
    let mut items = Vec::with_capacity(files.len());
    let mut seen = std::collections::HashSet::new();
    for (index, source) in files.iter().enumerate() {
        let date = date_of(source);
        let mut folder = root.clone();
        if options.by_date {
            let (y, m, d) = date.unwrap_or((0, 0, 0));
            folder = folder
                .join(format!("{y:04}"))
                .join(format!("{y:04}-{m:02}-{d:02}"));
        }
        let destination = folder.join(file_name(&options.rename, source, date, index + 1));
        if !seen.insert(destination.clone()) {
            return Err(format!(
                "같은 목적지 이름이 겹칩니다: {} (이름 템플릿에 {{seq}}나 {{name}}을 넣으세요)",
                destination.display()
            ));
        }
        let duplicate = std::fs::metadata(&destination)
            .ok()
            .zip(std::fs::metadata(source).ok())
            .is_some_and(|(a, b)| a.len() == b.len());
        items.push(Item {
            source: source.clone(),
            destination,
            duplicate,
        });
    }
    Ok(items)
}

/// 실행 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub copied: usize,
    pub skipped: usize,
    pub moved: usize,
    pub failed: Vec<String>,
    pub cancelled: bool,
}

/// 파일의 SHA-256.
fn digest(path: &Path) -> Result<[u8; 32], String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(|e| e.to_string())?;
    Ok(hasher.finalize().into())
}

/// 계획을 실행한다. 사이드카(.xmp)가 있으면 함께 옮긴다. 파일마다 취소를 확인한다.
pub fn execute(
    items: &[Item],
    mode: Mode,
    cancel: &AtomicBool,
    progress: impl Fn(usize),
) -> Report {
    let mut report = Report::default();
    for (index, item) in items.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            report.cancelled = true;
            break;
        }
        progress(index);
        if item.duplicate {
            report.skipped += 1;
            continue;
        }
        match copy_one(&item.source, &item.destination) {
            Ok(()) => report.copied += 1,
            Err(error) => {
                report
                    .failed
                    .push(format!("{}: {error}", item.source.display()));
                continue;
            }
        }
        let sidecar = item.source.with_extension("xmp");
        if sidecar.is_file() {
            let target = item.destination.with_extension("xmp");
            if let Err(error) = copy_one(&sidecar, &target) {
                report
                    .failed
                    .push(format!("{}: {error}", sidecar.display()));
            }
        }
        if mode == Mode::Move {
            // 복사본이 원본과 바이트까지 같을 때만 원본을 지운다.
            match (digest(&item.source), digest(&item.destination)) {
                (Ok(a), Ok(b)) if a == b => {
                    if std::fs::remove_file(&item.source).is_ok() {
                        report.moved += 1;
                        let _ = std::fs::remove_file(item.source.with_extension("xmp"));
                    }
                }
                _ => report.failed.push(format!(
                    "{}: 복사본 검증 실패로 원본을 남겼습니다",
                    item.source.display()
                )),
            }
        }
    }
    report
}

/// 같은 폴더의 임시 파일에 쓴 뒤 이름을 바꾼다. 목적지가 있으면 덮어쓰지 않는다.
fn copy_one(source: &Path, destination: &Path) -> Result<(), String> {
    if destination.exists() {
        return Err("목적지에 다른 파일이 있습니다".into());
    }
    let folder = destination.parent().ok_or("목적지 폴더 없음")?;
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let temp = folder.join(format!(
        ".{}.importing",
        destination
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
    ));
    std::fs::copy(source, &temp).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, destination).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        e.to_string()
    })
}

/// 백그라운드 복사·이동 작업. 끝나면 결과와 등록할 목적지 폴더를 돌려준다.
pub struct Job {
    pub cancel: Arc<AtomicBool>,
    pub progress: Arc<std::sync::atomic::AtomicUsize>,
    pub total: usize,
    result: std::sync::mpsc::Receiver<Report>,
    pub destination: PathBuf,
}

/// 날짜를 구하는 함수(작업 스레드에서 부른다).
pub type DateOf = Arc<dyn Fn(&Path) -> Option<Date> + Send + Sync>;

impl Job {
    /// 작업 스레드를 시작한다. 계획은 스레드 안에서 촬영일로 다시 만든다(RAW 머리 읽기가 느리므로).
    /// `wake`는 진행과 끝을 창 루프에 알린다.
    pub fn start(options: Options, date_of: DateOf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (send, result) = std::sync::mpsc::channel();
        let total = raw_files(&options.source).map_or(0, |f| f.len());
        let destination = options.destination.clone().unwrap_or_default();
        {
            let cancel = cancel.clone();
            let progress = progress.clone();
            std::thread::spawn(move || {
                let report = match raw_files(&options.source)
                    .and_then(|files| plan(&options, &files, |p| date_of(p)))
                {
                    Ok(items) => execute(&items, options.mode, &cancel, |i| {
                        progress.store(i, Ordering::Relaxed);
                        wake();
                    }),
                    Err(error) => Report {
                        failed: vec![error],
                        ..Default::default()
                    },
                };
                let _ = send.send(report);
                wake();
            });
        }
        Self {
            cancel,
            progress,
            total,
            result,
            destination,
        }
    }

    /// 끝났으면 결과.
    pub fn poll(&self) -> Option<Report> {
        self.result.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 원본 폴더(하위 포함)의 RAW만 찾고 템플릿·날짜 폴더로 목적지를 계산하며 중복을 표시한다.
    #[test]
    fn plan_computes_destinations_and_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("card");
        std::fs::create_dir_all(card.join("DCIM/100")).unwrap();
        for name in ["DSC001.ARW", "DSC002.ARW", "note.txt"] {
            std::fs::write(card.join("DCIM/100").join(name), name).unwrap();
        }
        let files = raw_files(&card).unwrap();
        assert_eq!(files.len(), 2);
        let dest = dir.path().join("photos");
        std::fs::create_dir_all(dest.join("2026/2026-09-27")).unwrap();
        std::fs::write(dest.join("2026/2026-09-27/jeju_0001.ARW"), "DSC001.ARW").unwrap();
        let options = Options {
            source: card.clone(),
            mode: Mode::Copy,
            destination: Some(dest.clone()),
            by_date: true,
            rename: "jeju_{seq}".into(),
        };
        let items = plan(&options, &files, |_| Some((2026, 9, 27))).unwrap();
        assert_eq!(
            items[0].destination,
            dest.join("2026/2026-09-27/jeju_0001.ARW")
        );
        assert!(items[0].duplicate, "같은 이름·크기");
        assert!(!items[1].duplicate);
        let clash = Options {
            rename: "same".into(),
            ..options.clone()
        };
        assert!(plan(&clash, &files, |_| None).is_err(), "이름 충돌 거부");
        let inside = Options {
            destination: Some(card.join("out")),
            ..options.clone()
        };
        assert!(
            plan(&inside, &files, |_| None).is_err(),
            "원본 안쪽 목적지 거부"
        );
        assert!(
            plan(
                &Options {
                    mode: Mode::Add,
                    ..options
                },
                &files,
                |_| None
            )
            .unwrap()
            .is_empty()
        );
    }

    /// 복사는 원본을 두고, 이동은 검증 뒤 원본과 사이드카를 지우며, 중복은 건너뛴다.
    #[test]
    fn execute_copies_moves_and_skips() {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("card");
        std::fs::create_dir_all(&card).unwrap();
        std::fs::write(card.join("A.ARW"), b"aaa").unwrap();
        std::fs::write(card.join("A.xmp"), b"<x/>").unwrap();
        std::fs::write(card.join("B.ARW"), b"bbb").unwrap();
        let dest = dir.path().join("out");
        let files = raw_files(&card).unwrap();
        let options = Options {
            source: card.clone(),
            mode: Mode::Copy,
            destination: Some(dest.clone()),
            ..Default::default()
        };
        let items = plan(&options, &files, |_| None).unwrap();
        let report = execute(&items, Mode::Copy, &AtomicBool::new(false), |_| {});
        assert_eq!((report.copied, report.skipped), (2, 0));
        assert!(card.join("A.ARW").exists() && dest.join("A.xmp").exists());
        let again = plan(&options, &files, |_| None).unwrap();
        assert!(again.iter().all(|i| i.duplicate), "다시 가져오면 중복");
        let moved_dest = dir.path().join("moved");
        let items = plan(
            &Options {
                mode: Mode::Move,
                destination: Some(moved_dest.clone()),
                ..options
            },
            &files,
            |_| None,
        )
        .unwrap();
        let report = execute(&items, Mode::Move, &AtomicBool::new(false), |_| {});
        assert_eq!(report.moved, 2);
        assert!(!card.join("A.ARW").exists() && !card.join("A.xmp").exists());
        assert_eq!(std::fs::read(moved_dest.join("B.ARW")).unwrap(), b"bbb");
    }

    /// 날짜 변환·템플릿의 안전 문자·현지 시각 해석.
    #[test]
    fn dates_and_names_are_safe() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_723), (2026, 9, 27));
        assert_eq!(parse_local_date("2026-09-27T08:15:00"), Some((2026, 9, 27)));
        assert_eq!(parse_local_date("2026-13-01T00:00:00"), None);
        let name = file_name(
            "{date}_{name}:{seq}",
            Path::new("x/DSC1.ARW"),
            Some((2026, 1, 2)),
            7,
        );
        assert_eq!(name, "20260102_DSC1_0007.ARW");
        assert_eq!(file_name("", Path::new("x/DSC1.ARW"), None, 1), "DSC1.ARW");
    }
}
