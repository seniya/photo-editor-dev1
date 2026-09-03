// develop.wgsl — RAW 센서값을 sRGB 픽셀로 현상하는 컴퓨트 셰이더.
//
// 처리 순서는 project.md §4.2의 파이프라인 중 W4 최소 경로에 해당한다.
//
//   블랙 레벨 차감 → 화이트밸런스 → 데모자이킹 → 카메라→sRGB 변환
//   → 노출 → 출력 감마
//
// 하나의 커널로 전부 처리하는 이유는 Phase 0의 목적이 "동작하는 최단 경로"이기
// 때문이다. 모듈 단위 캐싱을 위한 패스 분리는 W5의 최적화 과제다.
//
// 이 셰이더는 **타일 단위**로 동작한다. 소프트웨어 렌더러의 텍스처 한계(8192)와
// GPU 메모리 한계를 회피하기 위한 구조이며, 실기에서도 대형 센서에 필요하다.

// CFA 패턴에서 색 인덱스가 뜻하는 값.
const COLOR_RED: u32 = 0u;
const COLOR_GREEN: u32 = 1u;
const COLOR_BLUE: u32 = 2u;
// 4번째 채널(에메랄드 등). 현재 파이프라인은 녹색으로 취급한다.
const COLOR_OTHER: u32 = 3u;

// 데모자이킹 시 주변 표본을 찾는 반경.
//
// 2로 둔 이유는 X-Trans 6x6 패턴에서도 반경 2 안에 모든 색이 반드시 존재하기
// 때문이다. 베이어는 반경 1로도 충분하지만 같은 코드로 두 패턴을 처리하기 위해
// 넉넉한 쪽을 택했다.
const SAMPLE_RADIUS: i32 = 2;

struct Params {
    // 센서 전체 크기 (마진 포함). 표본 범위 판정의 기준이다.
    sensor_size: vec2<u32>,
    // 이 타일이 센서에서 차지하는 좌상단 좌표.
    tile_origin: vec2<u32>,
    // 이 타일의 크기.
    tile_size: vec2<u32>,
    // CFA 패턴 크기. 베이어는 (2,2), X-Trans는 (6,6).
    cfa_size: vec2<u32>,

    // 블랙 레벨 패턴 크기. (0,0)이면 스칼라 `black_scalar`를 쓴다.
    black_size: vec2<u32>,
    // 패턴이 없을 때 쓰는 전역 블랙 레벨.
    black_scalar: f32,
    // 화이트 레벨. 정규화 분모의 상한이다.
    white_level: f32,

    // 채널별 화이트밸런스 승수 (녹색 기준으로 정규화된 값).
    wb: vec4<f32>,
    // 카메라 색공간 → sRGB 변환 행렬. 각 행의 4번째 성분은 4채널 센서용이다.
    matrix_r: vec4<f32>,
    matrix_g: vec4<f32>,
    matrix_b: vec4<f32>,

    // 노출 보정 (EV).
    exposure_ev: f32,
    // 1이면 데모자이킹을 수행한다. 0이면 입력이 이미 색 분리된 데이터다.
    needs_demosaic: u32,
    // 채널별 블랙 레벨 추가 보정 (4채널).
    black_per_channel: vec4<f32>,

    // 업로드된 센서 영역의 좌상단 좌표 (센서 좌표계).
    //
    // 텍스처에는 센서 전체가 아니라 이 타일에 필요한 부분만 올라온다. 대형 센서가
    // 텍스처 한계를 넘는 문제를 피하고 GPU 메모리를 절약하기 위한 구조다.
    // CFA와 블랙 패턴 조회는 **절대 센서 좌표**로 해야 위상이 어긋나지 않으므로,
    // 텍스처 접근에만 이 오프셋을 적용한다.
    source_origin: vec2<u32>,
    // 업로드된 영역의 크기.
    source_size: vec2<u32>,

    // 출력 한 픽셀이 건너뛰는 센서 픽셀 수. 1이면 원본 해상도다.
    //
    // 다중 해상도 파이프라인(project.md §4.2)의 Preview 계층을 만드는 수단이다.
    // 슬라이더 응답성(<16ms)을 책임지는 것은 화면 크기의 Preview이지 전체 해상도가
    // 아니므로, 이 경로가 성능 게이트의 실제 대상이다.
    scale: u32,
    _pad2: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
// CFA 색 인덱스 패턴. 행 우선, 최대 6x6 = 36칸.
@group(0) @binding(1) var<storage, read> cfa_pattern: array<u32>;
// 블랙 레벨 패턴. 행 우선, 최대 6x6 = 36칸.
@group(0) @binding(2) var<storage, read> black_pattern: array<f32>;
// 센서 원시값. 타일 영역 + 데모자이킹 여유분을 담은 단일 채널 텍스처.
@group(0) @binding(3) var sensor: texture_2d<u32>;
// 출력. 타일 크기의 sRGB 이미지.
@group(0) @binding(4) var output: texture_storage_2d<rgba8unorm, write>;

/// 센서 좌표의 CFA 색 인덱스를 반환한다.
fn cfa_color_at(row: u32, col: u32) -> u32 {
    let r = row % params.cfa_size.y;
    let c = col % params.cfa_size.x;
    return cfa_pattern[r * params.cfa_size.x + c];
}

/// 센서 좌표에 차감해야 할 블랙 레벨을 반환한다.
///
/// 패턴이 있으면 위치별 값을, 없으면 스칼라를 쓴다. 채널별 보정은 항상 더한다.
/// 패턴을 무시하면 일부 카메라(Fujifilm, Leica, DJI)에서 스칼라가 0이라 차감이
/// 전혀 일어나지 않는다 — ADR-0004 §4.5.
fn black_at(row: u32, col: u32, color: u32) -> f32 {
    var base = params.black_scalar;
    if params.black_size.x > 0u && params.black_size.y > 0u {
        let r = row % params.black_size.y;
        let c = col % params.black_size.x;
        base = black_pattern[r * params.black_size.x + c];
    }
    // 벡터를 동적 인덱스로 읽지 않는다.
    //
    // Vulkan(SPIR-V)에서는 `params.black_per_channel[color]`가 통과하지만, D3D12의
    // FXC 컴파일러는 벡터를 배열처럼 동적 접근하는 것을 거부한다("not natively
    // addressable"). 출시 타겟이 Windows이므로(ADR-0001) 두 백엔드에서 모두
    // 컴파일되는 형태로 써야 한다.
    var offset = params.black_per_channel.x;
    if color == COLOR_GREEN {
        offset = params.black_per_channel.y;
    } else if color == COLOR_BLUE {
        offset = params.black_per_channel.z;
    } else if color == COLOR_OTHER {
        offset = params.black_per_channel.w;
    }
    return base + offset;
}

/// 센서 원시값을 읽어 블랙 차감과 정규화를 적용한다.
///
/// 반환값은 0~1 범위로 정규화된 선형 값이다. 블랙 레벨 아래의 값(노이즈)은 0으로
/// 클램프한다 — 음수를 그대로 두면 이후 행렬 연산에서 색이 뒤집힌다.
fn linear_sample(row: u32, col: u32, color: u32) -> f32 {
    // 절대 센서 좌표를 업로드된 영역 안의 좌표로 옮긴다.
    let tex = vec2<i32>(
        i32(col) - i32(params.source_origin.x),
        i32(row) - i32(params.source_origin.y),
    );
    // 업로드 범위를 벗어난 요청은 0으로 본다. 여유분(halo)을 표본 반경만큼 두므로
    // 정상 경로에서는 발생하지 않지만, 텍스처 밖 접근은 미정의 동작이라 막는다.
    if tex.x < 0 || tex.y < 0 || tex.x >= i32(params.source_size.x) || tex.y >= i32(params.source_size.y) {
        return 0.0;
    }
    let raw = f32(textureLoad(sensor, tex, 0).r);
    let black = black_at(row, col, color);
    let span = max(params.white_level - black, 1.0);
    return clamp((raw - black) / span, 0.0, 1.0);
}

/// 주변 표본을 가중 평균해 세 채널을 복원한다.
///
/// 거리 제곱의 역수를 가중치로 쓰는 단순한 방식이다. 화질보다 동작을 우선하는
/// W4 단계의 의도적 선택이며(roadmap_01 W4), 고품질 알고리즘(RCD/AMaZE 계열)은
/// Phase 1 과제다. 이 함수를 교체하는 것만으로 품질을 올릴 수 있게 격리해 두었다.
fn demosaic(row: u32, col: u32) -> vec3<f32> {
    var sums = vec3<f32>(0.0);
    var weights = vec3<f32>(0.0);

    for (var dy = -SAMPLE_RADIUS; dy <= SAMPLE_RADIUS; dy = dy + 1) {
        for (var dx = -SAMPLE_RADIUS; dx <= SAMPLE_RADIUS; dx = dx + 1) {
            let sy = i32(row) + dy;
            let sx = i32(col) + dx;
            // 센서 밖은 건너뛴다. 가장자리에서 표본이 줄어들지만, 없는 값을
            // 복제해 만들어내는 것보다 정직하다.
            if sy < 0 || sx < 0 || sy >= i32(params.sensor_size.y) || sx >= i32(params.sensor_size.x) {
                continue;
            }

            let sample_row = u32(sy);
            let sample_col = u32(sx);
            let color = cfa_color_at(sample_row, sample_col);
            let value = linear_sample(sample_row, sample_col, color);

            // 자기 위치는 거리가 0이므로 큰 가중치를 준다.
            let dist_sq = f32(dx * dx + dy * dy);
            let weight = 1.0 / (1.0 + dist_sq);

            // 4번째 채널은 녹색으로 합산한다. 현재 파이프라인이 3채널만 다루므로,
            // 무시하는 것보다 밝기 정보를 살리는 쪽이 낫다.
            var channel = color;
            if channel == COLOR_OTHER {
                channel = COLOR_GREEN;
            }

            // 누산을 마스크 곱으로 표현한다. `sums[channel] = ...` 형태는 D3D12의
            // FXC 컴파일러가 거부한다 — 벡터 성분을 동적 인덱스로 **쓰는** 것은
            // "not natively addressable" 오류가 되고, 루프 강제 언롤도 실패한다.
            // Vulkan에서는 통과하므로 CI의 Windows 잡이 없었다면 실기 측정 시점에야
            // 발견했을 문제다.
            let mask = vec3<f32>(
                select(0.0, 1.0, channel == COLOR_RED),
                select(0.0, 1.0, channel == COLOR_GREEN),
                select(0.0, 1.0, channel == COLOR_BLUE),
            );
            sums = sums + mask * (value * weight);
            weights = weights + mask * weight;
        }
    }

    // 표본이 없는 채널은 0이 된다. 반경 2 안에는 모든 색이 존재하므로 정상 입력에서는
    // 발생하지 않지만, 흑백 센서 등에서 나올 수 있어 0 나눗셈을 막는다.
    return vec3<f32>(
        select(0.0, sums.r / weights.r, weights.r > 0.0),
        select(0.0, sums.g / weights.g, weights.g > 0.0),
        select(0.0, sums.b / weights.b, weights.b > 0.0),
    );
}

/// 선형 값에 sRGB 전달 함수를 적용한다.
///
/// 단순 감마 2.2가 아니라 sRGB 규격의 조각별 함수를 쓴다. 어두운 부분에서 차이가
/// 눈에 보이며, 이 프로젝트는 색 정확도를 목표로 삼기 때문이다(project.md §3).
fn linear_to_srgb(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    if x <= 0.0031308 {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= params.tile_size.x || gid.y >= params.tile_size.y {
        return;
    }

    // 출력 좌표를 센서 좌표로 옮긴다. 축소 시 표본 위치가 건너뛰지만, CFA 색과
    // 블랙 레벨을 절대 좌표로 조회하므로 위상은 항상 정확하다.
    let sensor_col = params.tile_origin.x + gid.x * params.scale;
    let sensor_row = params.tile_origin.y + gid.y * params.scale;

    var rgb: vec3<f32>;
    if params.needs_demosaic == 1u {
        rgb = demosaic(sensor_row, sensor_col);
    } else {
        // CFA가 아닌 입력. 단일 채널을 그대로 회색으로 쓴다. 실제 다채널 입력
        // 경로는 Phase 1 과제다(ADR-0004 후속 #4).
        let v = linear_sample(sensor_row, sensor_col, COLOR_GREEN);
        rgb = vec3<f32>(v, v, v);
    }

    // 화이트밸런스. 카메라가 기록한 승수를 채널에 적용한다.
    rgb = vec3<f32>(rgb.r * params.wb.r, rgb.g * params.wb.g, rgb.b * params.wb.b);

    // 카메라 색공간 → sRGB. 4번째 성분은 4채널 센서용이며 현재는 0이다.
    let src = vec4<f32>(rgb, 0.0);
    var srgb_linear = vec3<f32>(
        dot(params.matrix_r, src),
        dot(params.matrix_g, src),
        dot(params.matrix_b, src),
    );

    // 노출 보정. EV는 2의 거듭제곱이므로 선형 공간에서 곱셈이다.
    srgb_linear = srgb_linear * exp2(params.exposure_ev);

    let out_color = vec4<f32>(
        linear_to_srgb(srgb_linear.r),
        linear_to_srgb(srgb_linear.g),
        linear_to_srgb(srgb_linear.b),
        1.0,
    );
    textureStore(output, vec2<i32>(i32(gid.x), i32(gid.y)), out_color);
}
