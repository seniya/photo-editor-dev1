//! 합성 파일/촬영정보 5만 행의 등록·복합 질의 측정. 실제 RAW 디코딩·UI 측정과 구별한다.
use photo_catalog::{Catalog, Filter, InitialState, PhotoMetadata, Registration, Selection};
use photo_core::{
    capture::{CaptureMetadata, CaptureTime},
    edit::EditSpec,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

/// 등록할 합성 촬영정보를 만든다. 실제 카메라 파일인 것처럼 위장하지 않는다.
fn metadata(index: usize) -> PhotoMetadata {
    let date = format!(
        "2024:{:02}:{:02} 12:34:56",
        index / 28 % 12 + 1,
        index % 28 + 1
    );
    PhotoMetadata {
        make: format!("Synthetic{}", index % 4),
        model: format!("Model{}", index % 10),
        width: 6000,
        height: 4000,
        capture: (!index.is_multiple_of(11)).then(|| {
            CaptureMetadata::from_reported(
                [100.0 * (1 << (index % 6)) as f32, 0.01, 2.8, 35.0],
                if index.is_multiple_of(5) {
                    ""
                } else if index.is_multiple_of(997) {
                    "Synthetic Prime 35 with a deliberately long imported metadata description used to bound catalog rows"
                } else {
                    "Synthetic Prime 35"
                },
                CaptureTime::from_exif(
                    Some(&date),
                    (index.is_multiple_of(3)).then_some("+09:00"),
                    if index.is_multiple_of(3) { 3 } else { 1 },
                ),
            )
        }),
    }
}

/// fixture의 선별 분포를 등록과 참조 결과 계산이 함께 사용한다.
fn selection(index: usize) -> Selection {
    Selection {
        rating: (index % 6) as u8,
        flag: (index % 3) as i8 - 1,
        label: if index.is_multiple_of(7) {
            "검토".into()
        } else {
            String::new()
        },
    }
}

/// 올림 순위 p95를 사용한다. 표본 1개도 안전하게 처리한다.
fn p95(samples: &mut [f64]) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[(samples.len() * 95).div_ceil(100) - 1]
}

/// 인수는 표본 수만 받는다. 출력은 stdout으로 보내며 원본/기존 DB를 열지 않는다.
fn arguments() -> Result<(usize, usize), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() > 2 {
        return Err("사용법: library_bench [행 수=50000] [반복=20]".into());
    }
    let rows = args
        .first()
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| "행 수 오류")?
        .unwrap_or(50_000);
    let runs = args
        .get(1)
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| "반복 수 오류")?
        .unwrap_or(20);
    if !(1..=100_000).contains(&rows) || !(1..=1000).contains(&runs) {
        return Err("행 1~100000, 반복 1~1000 범위 필요".into());
    }
    Ok((rows, runs))
}

/// 필터별 반환 ID까지 검증해 빠르지만 잘못된 질의를 성능 통과로 처리하지 않는다.
fn measure(
    catalog: &Catalog,
    name: &str,
    filter: &Filter,
    offset: u32,
    runs: usize,
    expected: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    let plan = catalog.search_plan(filter)?;
    eprintln!("QUERY_PLAN {name}: {}", plan.join(" | "));
    let mut timings = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        let page = catalog.search(filter, offset, 100)?;
        timings.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(page.total as usize, expected.len(), "{name} 결과 수");
        let ids: Vec<_> = page.photos.iter().map(|photo| photo.id.as_str()).collect();
        let expected: Vec<_> = expected
            .iter()
            .skip(offset as usize)
            .take(100)
            .map(String::as_str)
            .collect();
        assert_eq!(ids, expected, "{name} 페이지 ID");
    }
    let first = timings[0];
    let percentile = p95(&mut timings);
    println!(
        "| {name} | {offset} | {} | {first:.3} | {percentile:.3} | {:.3} |",
        expected.len(),
        timings.last().unwrap()
    );
    Ok(())
}

/// 임시 폴더에 독립 파일/DB를 만들고 API를 통해 저장한 다음 닫고 다시 열어 질의한다.
fn run(root: &Path, rows: usize, runs: usize) -> Result<(), Box<dyn std::error::Error>> {
    let source = root.join("synthetic");
    std::fs::create_dir(&source)?;
    let db = root.join("catalog.sqlite");
    let mut catalog = Catalog::open(&db)?;
    let mut paths = Vec::with_capacity(rows);
    let file_start = Instant::now();
    for index in 0..rows {
        let path = source.join(format!("SYNTHETIC_{index:06}.ARW"));
        std::fs::write(&path, format!("synthetic fixture {index}"))?;
        paths.push(path);
    }
    let file_creation = file_start.elapsed().as_secs_f64();
    let mut all = Vec::with_capacity(rows);
    let mut camera = Vec::new();
    let mut missing = 0;
    let mut combined = Vec::new();
    let mut selected = Vec::new();
    let start = Instant::now();
    for (chunk_index, chunk) in paths
        .chunks(photo_catalog::REGISTER_CHUNK_LIMIT)
        .enumerate()
    {
        let start_index = chunk_index * photo_catalog::REGISTER_CHUNK_LIMIT;
        let requests = chunk
            .iter()
            .enumerate()
            .map(|(offset, path)| {
                let index = start_index + offset;
                Registration {
                    path: path.clone(),
                    metadata: metadata(index),
                    initial: Some(InitialState {
                        spec: EditSpec::neutral(),
                        selection: selection(index),
                        baseline: None,
                        warning: None,
                        info: None,
                    }),
                }
            })
            .collect();
        let batch = catalog.register_many(requests)?;
        assert!(batch.failures.is_empty(), "합성 fixture 등록 실패");
        for (offset, photo) in batch.photos.into_iter().enumerate() {
            let index = start_index + offset;
            let meta = metadata(index);
            let selected_state = selection(index);
            let id = photo.id.as_str().to_owned();
            if meta.model == "Model7" {
                camera.push(id.clone());
            }
            if selected_state.rating >= 3 && selected_state.flag == 1 {
                selected.push(id.clone());
            }
            if let Some(capture) = &meta.capture {
                if capture.time.local.as_deref().is_some_and(|date| {
                    ("2024-03-01T00:00:00"..="2024-09-30T23:59:59").contains(&date)
                }) && capture
                    .iso
                    .is_some_and(|iso| (400.0..=1600.0).contains(&iso))
                    && capture.lens.is_some()
                    && selected_state.rating >= 2
                {
                    combined.push(id.clone());
                }
            } else {
                missing += 1;
            }
            all.push(id);
        }
    }
    let import = start.elapsed().as_secs_f64();
    assert_eq!(catalog.count()? as usize, rows);
    let sample = source.join("SYNTHETIC_000000.ARW");
    assert_eq!(catalog.register(&sample, &metadata(0))?.id.as_str(), all[0]);
    assert_eq!(catalog.count()? as usize, rows);
    drop(catalog);
    let mut catalog = Catalog::open(&db)?;
    println!(
        "# 합성 카탈로그 질의 벤치마크\n\n- OS: {} / {}\n- 행: {rows}, 반복/조건: {runs}, 촬영정보 미수집: {missing}\n- 합성 파일 생성: {file_creation:.3}초\n- 32장 제한 chunk 등록 + 선별 초기화: {import:.3}초\n- DB 재열기 뒤 측정. OS 파일 캐시는 제거하지 않음. 최초 표본은 디스크 콜드를 뜻하지 않음.\n- 실제 RAW 디코딩, 썸네일, UI, XMP 동기화 비용은 제외.\n\n| 조건 | offset | 일치 수 | 첫 표본 ms | p95 ms | 최대 ms |\n|---|---:|---:|---:|---:|---:|",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    measure(
        &catalog,
        "전체 첫 페이지",
        &Filter::default(),
        0,
        runs,
        &all,
    )?;
    measure(
        &catalog,
        "전체 중간 페이지",
        &Filter::default(),
        rows.saturating_div(2).saturating_sub(50) as u32,
        runs,
        &all,
    )?;
    measure(
        &catalog,
        "전체 끝 페이지",
        &Filter::default(),
        rows.saturating_sub(100) as u32,
        runs,
        &all,
    )?;
    measure(
        &catalog,
        "카메라",
        &Filter {
            text: "Model7".into(),
            ..Default::default()
        },
        0,
        runs,
        &camera,
    )?;
    measure(
        &catalog,
        "별점+플래그",
        &Filter {
            rating_min: 3,
            flag: Some(1),
            ..Default::default()
        },
        0,
        runs,
        &selected,
    )?;
    measure(
        &catalog,
        "날짜+ISO+렌즈+별점",
        &Filter {
            date_from: "2024-03-01".into(),
            date_to: "2024-09-30".into(),
            iso_min: 400,
            iso_max: 1600,
            lens: "prime".into(),
            rating_min: 2,
            ..Default::default()
        },
        0,
        runs,
        &combined,
    )?;
    measure(
        &catalog,
        "없는 이름",
        &Filter {
            text: "does-not-exist".into(),
            ..Default::default()
        },
        0,
        runs,
        &[],
    )?;
    // 정렬 결과는 SQL과 독립적인 Rust 비교로 검증하고 동점은 불투명 안정 ID로 맞춘다.
    for sort in [
        photo_catalog::SortKey::FileName,
        photo_catalog::SortKey::Captured,
        photo_catalog::SortKey::Imported,
        photo_catalog::SortKey::Rating,
    ] {
        for descending in [false, true] {
            let mut indices: Vec<usize> = (0..rows).collect();
            indices.sort_by(|&a, &b| {
                let date_a = metadata(a).capture.and_then(|c| c.time.local);
                let date_b = metadata(b).capture.and_then(|c| c.time.local);
                let order = match sort {
                    photo_catalog::SortKey::Captured => match (&date_a, &date_b) {
                        (None, Some(_)) => return std::cmp::Ordering::Greater,
                        (Some(_), None) => return std::cmp::Ordering::Less,
                        _ => date_a.cmp(&date_b),
                    },
                    photo_catalog::SortKey::Rating => (a % 6).cmp(&(b % 6)),
                    // 가져온 시각의 동점 처리 정확성은 sorting 통합 검사에서 별도 검증한다.
                    _ => a.cmp(&b),
                };
                (if descending { order.reverse() } else { order }).then(all[a].cmp(&all[b]))
            });
            // 실제 가져온 밀리초 분포는 등록 시계에 달려 있으므로 DB 값과 안정 ID로 대조한다.
            if sort == photo_catalog::SortKey::Imported {
                let connection = rusqlite::Connection::open(&db)?;
                let mut statement =
                    connection.prepare("SELECT imported_ms FROM photos ORDER BY file_name")?;
                let times = statement
                    .query_map([], |r| r.get::<_, i64>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                indices.sort_by(|&a, &b| {
                    let order = times[a].cmp(&times[b]);
                    (if descending { order.reverse() } else { order }).then(all[a].cmp(&all[b]))
                });
            }
            let expected: Vec<String> = indices.iter().map(|&i| all[i].clone()).collect();
            measure(
                &catalog,
                &format!(
                    "{} {}",
                    sort.label(),
                    if descending { "내림" } else { "오름" }
                ),
                &Filter {
                    sort,
                    descending,
                    ..Default::default()
                },
                rows.saturating_sub(100) as u32,
                runs,
                &expected,
            )?;
        }
    }
    if let Ok(seconds) = std::env::var("PHOTO_SOAK_SECONDS")
        && let Ok(seconds) = seconds.parse::<u64>()
        && seconds > 0
    {
        soak(&mut catalog, &all, Duration::from_secs(seconds))?;
    }
    Ok(())
}

/// 제한 시간 동안 처음·중간·끝 탐색과 저장을 반복해 WAL·정합·질의 최악값을 함께 본다.
fn soak(
    catalog: &mut Catalog,
    ids: &[String],
    duration: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let mut samples = Vec::new();
    let mut cycles = 0_u64;
    while started.elapsed() < duration {
        for offset in [0, ids.len() / 2, ids.len().saturating_sub(100)] {
            let query = Instant::now();
            let page = catalog.search(&Filter::default(), offset as u32, 100)?;
            samples.push(query.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(page.photos.len(), 100.min(ids.len().saturating_sub(offset)));
        }
        if cycles.is_multiple_of(25) {
            let id = photo_catalog::PhotoId::parse(&ids[cycles as usize % ids.len()]).unwrap();
            let photo = catalog.load(&id)?;
            catalog.save(&photo.id, photo.revision, &photo.spec, &photo.selection)?;
        }
        cycles = cycles.saturating_add(1);
    }
    let (wal_busy, wal_pending) = catalog.wal_status()?;
    let worst = samples.iter().copied().fold(0.0_f64, f64::max);
    let percentile = p95(&mut samples);
    println!(
        "\n장시간 반복: {:.3}초 · cycle={cycles} · query_n={} · p95={percentile:.3}ms · max={worst:.3}ms · WAL busy={wal_busy} pending={wal_pending} pages",
        started.elapsed().as_secs_f64(),
        samples.len()
    );
    Ok(())
}

/// 실패를 정상 측정 출력과 구별하며 임시 자료는 종료 때 정리한다.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (rows, runs) = arguments()?;
    let root = tempfile::tempdir()?;
    run(root.path(), rows, runs)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 작은 실제 DB에서도 모든 벤치마크 질의의 참조 ID 대조를 실행한다.
    #[test]
    fn benchmark_checks_result_identity_and_missing_fields() {
        let root = tempfile::tempdir().unwrap();
        run(root.path(), 120, 2).unwrap();
    }
    /// p95가 최대값이나 평균으로 잘못 바뀌는 것을 막는다.
    #[test]
    fn percentile_uses_nearest_rank() {
        let mut values: Vec<_> = (1..=100).rev().map(f64::from).collect();
        assert_eq!(p95(&mut values), 95.0);
        assert_eq!(p95(&mut [7.0]), 7.0);
    }
}
