//! # raw_dump
//!
//! RAW 파일에서 추출한 메타데이터와 센서값 히스토그램을 텍스트로 출력한다.
//!
//! 이 도구의 목적은 **디코더가 무엇을 주는지 눈으로 확인하는 것**이다. W3의 카메라
//! 호환성 매트릭스를 만들 때 브랜드별로 어떤 값이 어떻게 다른지 비교하는 근거가 되고,
//! W4에서 GPU 파이프라인이 잘못된 이미지를 낼 때 원인이 디코딩인지 셰이더인지 가르는
//! 기준점이 된다.
//!
//! ## 사용법
//!
//! ```text
//! raw_dump <RAW 파일> [...]
//! ```

#![cfg_attr(not(feature = "libraw"), allow(unused))]

use std::process::ExitCode;

#[cfg(feature = "libraw")]
use std::path::Path;

#[cfg(feature = "libraw")]
use photo_core::raw_frame::{CfaPattern, RawFrame};
#[cfg(feature = "libraw")]
use photo_raw::{BuildInfo, LibRawFile, RawDecoder};

/// LibRaw 백엔드 없이 빌드된 경우의 진입점.
///
/// 이 도구는 백엔드가 있어야 의미가 있지만, 피처를 강제하면 워크스페이스 전체 빌드가
/// LibRaw 설치를 요구하게 된다(ADR-0004 D5). 그래서 빌드는 되게 하고 실행 시 안내한다.
#[cfg(not(feature = "libraw"))]
fn main() -> ExitCode {
    eprintln!("이 빌드에는 LibRaw 백엔드가 포함되어 있지 않습니다.");
    eprintln!();
    eprintln!("다음 순서로 다시 빌드하세요:");
    eprintln!("  1) ./scripts/build-libraw.sh");
    eprintln!("  2) cargo run -p raw_dump --features libraw --release -- <RAW 파일>");
    ExitCode::FAILURE
}

/// 히스토그램 구간 수. 16비트 센서값을 이만큼으로 나눈다.
const HISTOGRAM_BINS: usize = 16;

/// 히스토그램 막대의 최대 문자 수.
const BAR_WIDTH: usize = 40;

/// CFA 패턴을 사람이 읽을 수 있는 문자열로 만든다.
#[cfg(feature = "libraw")]
fn describe_cfa(cfa: &CfaPattern) -> String {
    /// 색 하나를 한 글자로 줄인다.
    fn ch(c: photo_core::raw_frame::CfaColor) -> char {
        use photo_core::raw_frame::CfaColor;
        match c {
            CfaColor::Red => 'R',
            CfaColor::Green => 'G',
            CfaColor::Blue => 'B',
            CfaColor::Emerald => 'E',
        }
    }

    match cfa {
        CfaPattern::Bayer(p) => {
            format!("Bayer {}{}/{}{}", ch(p[0]), ch(p[1]), ch(p[2]), ch(p[3]))
        }
        CfaPattern::XTrans(p) => {
            // 6x6 전체를 행마다 나눠 보여준다. 첫 행만으로는 위상을 알 수 없고,
            // X-Trans 전용 데모자이킹을 설계할 때 배치 전체가 필요하다.
            let rows: Vec<String> = p
                .chunks(6)
                .map(|row| row.iter().map(|&c| ch(c)).collect())
                .collect();
            format!("X-Trans 6x6 [{}]", rows.join(" / "))
        }
        CfaPattern::Monochrome => "흑백 (CFA 없음)".to_string(),
        CfaPattern::NoCfa => "색 분리됨 (데모자이킹 불필요)".to_string(),
    }
}

/// 센서값 히스토그램을 계산한다.
///
/// 유효 영역만 집계한다. 마진에 포함된 광학 블랙 영역은 실제 이미지가 아니어서,
/// 함께 세면 히스토그램의 최저 구간이 부풀어 보인다.
#[cfg(feature = "libraw")]
fn histogram(frame: &RawFrame) -> [u64; HISTOGRAM_BINS] {
    let mut bins = [0u64; HISTOGRAM_BINS];
    let area = frame.metadata.active_area;

    // 구간 폭. 16비트 전체 범위를 기준으로 나눈다.
    let bin_width = (u32::from(u16::MAX) + 1) / HISTOGRAM_BINS as u32;

    for y in area.top..area.top + area.height {
        let Some(row) = frame.row(y) else { continue };
        let start = area.left as usize;
        let end = (area.left + area.width) as usize;
        // stride가 유효 영역보다 좁은 비정상 파일을 만나도 패닉하지 않게 자른다.
        let end = end.min(row.len());
        if start >= end {
            continue;
        }

        for &value in &row[start..end] {
            let bin = (u32::from(value) / bin_width) as usize;
            bins[bin.min(HISTOGRAM_BINS - 1)] += 1;
        }
    }
    bins
}

/// 유효 영역의 저역 분위수와 블랙 레벨의 정합을 진단한다.
///
/// **왜 필요한가.** 블랙 레벨이 틀리면 검은 부분이 들리거나 잘려 나가는데, 그것을
/// 히스토그램으로는 볼 수 없다 — 구간 폭이 4096이라 바닥의 1000 단위 차이가 첫 칸
/// 안에 묻힌다.
///
/// 판정 기준은 간단하다. 블랙 레벨이 맞으면 유효 영역의 값이 **거의 전부 그 위에**
/// 있어야 한다. 잡음이 아래로 삐져나가는 화소는 있지만 소수다. 반대로 큰 비율이
/// 아래에 있으면 블랙 레벨이 실제보다 높게 보고된 것이다.
///
/// 이 진단이 실제로 답을 준 사례가 있다 — roadmap_02 §3.3이 남긴 "Fujifilm 블랙
/// 레벨 재확인" 항목이다.
#[cfg(feature = "libraw")]
fn print_black_level_diagnosis(frame: &RawFrame) {
    let meta = &frame.metadata;
    let area = meta.active_area;
    let Some(black) = meta.black_level.uniform_base() else {
        println!("  (위치별 블랙 레벨이라 단일 기준으로 진단할 수 없다)");
        return;
    };

    // 유효 영역의 값을 채널별로 모은다. 채널이 분리된 센서(Foveon)는 층마다 감도가
    // 크게 다르므로 섞어서 보면 어느 층이 문제인지 알 수 없다.
    let channels = frame.channels().max(1) as usize;
    let mut per_channel: Vec<Vec<u16>> = vec![Vec::new(); channels];
    for y in area.top..area.top + area.height {
        let Some(row) = frame.row(y) else { continue };
        let start = area.left as usize * channels;
        let end = (((area.left + area.width) as usize) * channels).min(row.len());
        if start >= end {
            continue;
        }
        for (i, &v) in row[start..end].iter().enumerate() {
            per_channel[i % channels].push(v);
        }
    }
    if per_channel[0].is_empty() {
        println!("  (유효 영역이 비어 있다)");
        return;
    }

    println!("  블랙 기준  : {black}");
    let mut worst_ratio = 0.0f64;
    for (c, values) in per_channel.iter_mut().enumerate() {
        values.sort_unstable();
        let n = values.len();
        let at = |q: f64| values[((n as f64 * q) as usize).min(n - 1)];
        let below = values.partition_point(|&v| u32::from(v) < black);
        let ratio = below as f64 / n as f64 * 100.0;
        worst_ratio = worst_ratio.max(ratio);
        let label = if channels == 1 {
            "  분위수    ".to_string()
        } else {
            format!("  [{c}] 분위수")
        };
        println!(
            "{label} : 최소 {:5} / 0.01% {:5} / 0.1% {:5} / 1% {:5} / 50% {:5}  미달 {ratio:.3}%",
            values[0],
            at(0.0001),
            at(0.001),
            at(0.01),
            at(0.5)
        );
    }

    if worst_ratio > 5.0 {
        println!("  ⚠ 미달이 5%를 넘는다 — 블랙 레벨이 실제보다 높게 보고된 것으로 보인다");
    } else if worst_ratio > 0.5 {
        println!("  참고: 미달이 0.5%를 넘는다. 잡음보다 많으므로 확인할 값이다");
    } else {
        println!("  판정: 블랙 레벨이 센서 바닥과 맞는다 (미달이 잡음 수준)");
    }
}

/// 히스토그램을 막대 그래프로 출력한다.
#[cfg(feature = "libraw")]
fn print_histogram(bins: &[u64; HISTOGRAM_BINS]) {
    let max = bins.iter().copied().max().unwrap_or(0);
    if max == 0 {
        println!("  (유효 픽셀이 없습니다)");
        return;
    }
    let total: u64 = bins.iter().sum();
    let bin_width = (u32::from(u16::MAX) + 1) / HISTOGRAM_BINS as u32;

    for (i, &count) in bins.iter().enumerate() {
        let lo = i as u32 * bin_width;
        let hi = lo + bin_width - 1;
        let filled = (count as f64 / max as f64 * BAR_WIDTH as f64).round() as usize;
        let pct = count as f64 / total as f64 * 100.0;
        println!(
            "  {lo:5}-{hi:5} |{:<width$}| {pct:5.1}%  ({count})",
            "#".repeat(filled),
            width = BAR_WIDTH
        );
    }
}

/// 파일 한 장을 분석해 출력한다. 성공 여부를 반환한다.
#[cfg(feature = "libraw")]
fn dump_one(path: &Path) -> bool {
    println!("\n{}", "=".repeat(72));
    println!("파일: {}", path.display());
    println!("{}", "=".repeat(72));

    let mut file = match LibRawFile::open(path) {
        Ok(f) => f,
        Err(e) => {
            println!("열기 실패: {e}");
            return false;
        }
    };

    // 메타데이터는 언팩 없이 읽을 수 있다. 그리드용 경로가 저렴해야 하기 때문이다.
    let meta = match file.metadata() {
        Ok(m) => m,
        Err(e) => {
            println!("메타데이터 읽기 실패: {e}");
            return false;
        }
    };

    println!("\n[카메라]");
    println!("  제조사     : {}", meta.make);
    println!("  모델       : {}", meta.model);
    println!("  색 채널 수 : {}", meta.colors);

    if let Ok(capture) = file.capture_metadata() {
        println!("\n[촬영 정보]");
        println!(
            "  ISO/셔터/f/초점거리: {:?} / {:?}초 / {:?} / {:?}mm",
            capture.iso, capture.exposure_seconds, capture.aperture, capture.focal_length_mm
        );
        println!("  렌즈       : {:?}", capture.lens);
        println!(
            "  EXIF 원문  : {:?} / {:?}",
            capture.time.original, capture.time.offset_original
        );
        println!(
            "  현지 시각  : {:?} (오프셋 {:?}분)",
            capture.time.local, capture.time.offset_minutes
        );
        println!(
            "  메타 오류  : {:?} {:?}",
            capture.errors, capture.time.errors
        );
    }

    println!("\n[치수]");
    // 방향을 함께 보고한다. 이것이 적용되지 않으면 세로 사진이 누워 나오므로,

    // 파일별로 어떤 값이 오는지 확인할 수 있어야 한다.

    let o = meta.orientation;

    println!(
        "  방향       : {}{}",
        if o.is_identity() {
            "없음".to_string()
        } else {
            format!("교환={} 좌우={} 상하={}", o.swap_xy, o.flip_x, o.flip_y)
        },
        if o.swap_xy {
            " (90도 계열 — 폭/높이 뒤바뀜)"
        } else {
            ""
        }
    );
    println!(
        "  센서 전체  : {} x {}",
        meta.sensor_width, meta.sensor_height
    );
    println!(
        "  유효 영역  : {} x {} (오프셋 {},{})",
        meta.active_area.width,
        meta.active_area.height,
        meta.active_area.left,
        meta.active_area.top
    );
    println!("  유효 화소  : {:.1} MP", meta.megapixels());

    println!("\n[CFA]");
    println!("  패턴       : {}", describe_cfa(&meta.cfa));
    println!(
        "  데모자이킹 : {}",
        if meta.cfa.needs_demosaic() {
            "필요"
        } else {
            "불필요"
        }
    );

    println!("\n[임베디드 썸네일]");
    match meta.thumbnail {
        Some(t) => {
            // 언팩 전 보고값과 언팩 후 확정값을 나란히 보여준다. 둘이 다른 것이
            // 정상이며, 이 차이 자체가 W2에서 확인한 LibRaw의 동작 특성이다.
            println!(
                "  언팩 전 보고: {} x {}, {} bytes",
                t.width, t.height, t.byte_len
            );

            // 파일이 여러 썸네일을 담고 있으면 전부 보여준다. 기본 선택이 항상
            // 쓸 만하지는 않다는 것이 W2에서 확인된 사실이므로, 무엇이 있는지
            // 눈으로 볼 수 있어야 한다.
            let entries = file.thumbnail_list();
            if entries.is_empty() {
                println!("  목록       : (이 형식은 썸네일 목록을 제공하지 않음)");
            } else {
                println!("  목록       : {}개", entries.len());
                for e in &entries {
                    println!(
                        "    [{}] {:5} x {:5}  {:>9} bytes  JPEG={}",
                        e.index, e.width, e.height, e.byte_len, e.is_jpeg
                    );
                }
            }
            match file.thumbnail() {
                Ok((bytes, info)) => {
                    println!(
                        "  언팩 후 확정: {} x {}, {} bytes, 형식={:?}, 그리드사용={}",
                        info.width,
                        info.height,
                        info.byte_len,
                        info.format,
                        info.is_usable_for_grid()
                    );
                    // 선두 바이트를 찍어 실제 컨테이너를 눈으로 확인할 수 있게 한다.
                    // JPEG이 아니면 무엇인지 알아야 그리드 표시 경로를 설계할 수 있다.
                    let head: Vec<String> =
                        bytes.iter().take(16).map(|b| format!("{b:02X}")).collect();
                    let ascii: String = bytes
                        .iter()
                        .take(16)
                        .map(|&b| if b.is_ascii_graphic() { b as char } else { '.' })
                        .collect();
                    println!("  선두 바이트 : {}  |{ascii}|", head.join(" "));

                    // 선두가 JPEG이 아니면 컨테이너에 감싸여 있을 수 있다. 앞부분에서
                    // JPEG 시작 마커를 찾아 오프셋을 보고한다 — 그리드 경로에서
                    // 껍데기를 벗겨야 하는지 판단하는 근거가 된다.
                    if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
                        let scan = &bytes[..bytes.len().min(4096)];
                        match scan.windows(3).position(|w| w == [0xFF, 0xD8, 0xFF]) {
                            Some(off) => println!(
                                "  JPEG 시작   : 오프셋 {off} (앞 {off}바이트는 컨테이너 헤더)"
                            ),
                            None => println!("  JPEG 시작   : 앞 4KB 내에서 찾지 못함"),
                        }
                    }
                }
                Err(e) => println!("  추출 실패 : {e}"),
            }
        }
        None => println!("  없음"),
    }

    println!("\n[센서 데이터 언팩]");
    let frame = match file.unpack() {
        Ok(f) => f,
        Err(e) => {
            println!("  언팩 실패 : {e}");
            return false;
        }
    };
    println!(
        "  버퍼      : {} 요소, {:.1} MB, stride {}",
        frame.data().len(),
        frame.byte_size() as f64 / 1_048_576.0,
        frame.stride()
    );

    // 캘리브레이션은 언팩 후에야 확정된다. 언팩 전 값과 나란히 보여주어 차이가
    // 있는지 눈으로 확인할 수 있게 한다 (W2에서 발견한 LibRaw 동작 특성).
    let cal = &frame.metadata;
    println!("\n[캘리브레이션 — 언팩 후 확정값]");
    println!(
        "  블랙 레벨  : 전역 {} / 채널별 {:?}   (언팩 전: {} / {:?})",
        cal.black_level.global,
        cal.black_level.per_channel,
        meta.black_level.global,
        meta.black_level.per_channel
    );
    // 2D 패턴이 있으면 그것이 실제 차감 기준이다. 스칼라만 보면 0으로 보이는
    // 파일들이 있어(Leica SL2, DJI) 반드시 함께 표시한다.
    match &cal.black_level.pattern {
        Some(p) => {
            println!(
                "  블랙 패턴  : {}x{} = {:?}  → 실제 차감 기준",
                p.rows(),
                p.cols(),
                p.values()
            );
        }
        None => println!("  블랙 패턴  : 없음 (전역값 사용)"),
    }
    println!(
        "  화이트 레벨: {}   (언팩 전: {})",
        cal.white_level, meta.white_level
    );
    println!(
        "  WB 계수    : [{:.1}, {:.1}, {:.1}, {:.1}] (사용가능={})",
        cal.color.camera_multipliers[0],
        cal.color.camera_multipliers[1],
        cal.color.camera_multipliers[2],
        cal.color.camera_multipliers[3],
        cal.color.has_usable_multipliers()
    );
    println!(
        "  WB 적용됨  : {} (디코더 반환 픽셀)",
        cal.color.white_balance_applied
    );
    println!("  적용할 WB  : {:?}", cal.color.effective_multipliers());
    // 카메라가 기록한 계수는 정규화되어 있지 않다. 녹색 기준으로 나눈 값을 함께
    // 보여주어 다른 브랜드와 비교 가능하게 한다.
    let g = cal.color.camera_multipliers[1];
    if g > 0.0 {
        println!(
            "  WB 정규화  : R={:.4} G=1.0000 B={:.4}",
            cal.color.camera_multipliers[0] / g,
            cal.color.camera_multipliers[2] / g
        );
    }
    println!(
        "  기준 WB    : [{:.4}, {:.4}, {:.4}, {:.4}] (pre_mul)",
        cal.color.reference_multipliers[0],
        cal.color.reference_multipliers[1],
        cal.color.reference_multipliers[2],
        cal.color.reference_multipliers[3]
    );
    println!("  sRGB 변환 행렬 (3x4):");
    for r in 0..3 {
        let row = &cal.color.rgb_from_camera[r * 4..r * 4 + 4];
        println!(
            "    [{:8.4} {:8.4} {:8.4} {:8.4}]",
            row[0], row[1], row[2], row[3]
        );
    }

    // 센서값의 실제 범위를 확인한다. 보고된 블랙/화이트 레벨과 크게 어긋나면
    // 디코딩이나 레벨 해석에 문제가 있다는 신호다.
    let (min, max) = frame
        .data()
        .iter()
        .fold((u16::MAX, 0u16), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    println!("  값 범위   : {min} ~ {max}");

    // 채널이 분리된 센서(Foveon, linear DNG)는 채널별 통계가 필요하다. 층마다 감도가
    // 크게 다르므로 전체 범위만으로는 어느 층이 문제인지 알 수 없다.
    let channels = frame.channels();
    if channels > 1 {
        let mut sums = vec![0u64; channels as usize];
        let mut mins = vec![u16::MAX; channels as usize];
        let mut maxs = vec![0u16; channels as usize];
        let mut count = 0u64;
        for pixel in frame.data().chunks_exact(channels as usize) {
            for (c, &v) in pixel.iter().enumerate() {
                sums[c] += u64::from(v);
                mins[c] = mins[c].min(v);
                maxs[c] = maxs[c].max(v);
            }
            count += 1;
        }
        println!("  채널별    : ({channels}채널, {count} 화소)");
        for c in 0..channels as usize {
            let mean = sums[c] as f64 / count as f64;
            println!(
                "    [{c}] 평균 {mean:8.1}  범위 {:5} ~ {:5}",
                mins[c], maxs[c]
            );
        }
    }
    if u32::from(max) > meta.white_level && meta.white_level > 0 {
        println!(
            "  ⚠ 최대값이 보고된 화이트 레벨({})을 초과합니다",
            meta.white_level
        );
    }

    println!("\n[블랙 레벨 정합 — 유효 영역]");
    print_black_level_diagnosis(&frame);

    println!("\n[히스토그램 — 유효 영역]");
    print_histogram(&histogram(&frame));

    true
}

/// 인자로 받은 RAW 파일들을 차례로 분석한다.
#[cfg(feature = "libraw")]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let info = BuildInfo::query();
    println!(
        "LibRaw {} / capabilities=0x{:08x} / 카메라 {}종",
        info.version, info.capabilities, info.camera_count
    );
    // 라이선스 준수 상태를 매 실행마다 드러낸다 (ADR-0003 D5).
    if info.has_forbidden_components() {
        eprintln!("경고: 라이선스 금지 컴포넌트가 링크되어 있습니다 — 배포 불가 빌드입니다");
    }
    if !info.supports_lossy_dng() {
        println!("참고: libjpeg 미포함 빌드 — 손실 압축 DNG는 디코딩할 수 없습니다");
    }

    if args.is_empty() {
        eprintln!("\n사용법: raw_dump <RAW 파일> [...]");
        return ExitCode::FAILURE;
    }

    let mut failed = 0usize;
    for arg in &args {
        if !dump_one(Path::new(arg)) {
            failed += 1;
        }
    }

    println!("\n{}", "-".repeat(72));
    println!(
        "총 {}개 중 {}개 성공, {}개 실패",
        args.len(),
        args.len() - failed,
        failed
    );

    if failed > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
