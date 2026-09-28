// develop.wgsl — RAW 센서값을 sRGB 픽셀로 현상하는 컴퓨트 셰이더.
//
// 처리 순서는 project.md §4.2의 파이프라인 중 W4 최소 경로에 해당한다.
//
//   블랙 레벨 차감 → 화이트밸런스 → 데모자이킹 → 카메라→sRGB 변환
//   → 노출 → 톤 곡선 → 색역 맞춤 → 출력 감마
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
    active_area: vec4<u32>,
    denoise: vec4<f32>,
    sharpen: vec4<f32>,
    lens_geometry: vec4<f32>,
    lens_vignette: vec4<f32>,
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
    // 톤 곡선의 로그 공간 기울기. 1.0이면 곡선이 항등이므로 아무 일도 일어나지 않는다.
    //
    // `_pad2`가 있던 자리를 쓴다. 구조체 전체 크기가 바뀌지 않으므로 Rust 쪽 정렬
    // 검사 테스트도 그대로 통과한다.
    contrast: f32,

    // 입력 화소당 값의 개수.
    //
    // 1이면 CFA 센서 — 화소마다 필터 하나를 통과한 값 하나뿐이라 데모자이킹이 필요하다.
    // 3 이상이면 **이미 색이 분리된 데이터**(Foveon, linear DNG)이며 채널을 그대로
    // 읽는다. 텍스처는 4채널로 올라오지만 유효한 성분은 이 값만큼이다.
    channels: u32,

    // 섀도 보정. 0이면 변화 없음, 양수는 어두운 부분을 들어올리고 음수는 눌러 내린다.
    shadows: f32,
    // 하이라이트 보정. 0이면 변화 없음, 음수는 밝은 부분을 눌러 내리고 양수는 들어올린다.
    highlights: f32,

    // 화이트 레벨을 넘는 밝기를 담을 여유. 1.0이면 여유 없음(항등)이다.
    //
    // 자세한 설명은 [`apply_highlight_headroom`]에 있다. `_pad2`가 있던 자리를
    // 쓰므로 구조체 크기가 바뀌지 않는다.
    highlight_headroom: f32,

    // 색상 밴드 조절이 걸려 있는가. 0이면 [`apply_hsl`]이 즉시 돌아간다.
    //
    // 값이 모두 0이면 대수적으로도 항등이지만, 화소마다 여섯 밴드를 도는 비용은
    // 남는다. 대부분의 사진에서 이 조절을 쓰지 않으므로 미리 걸러 낸다.
    hsl_active: u32,

    // 입력의 어느 밝기를 검정과 흰색으로 볼지. (0, 1)이면 항등이다.
    black_point: f32,
    white_point: f32,
    // Rust 유니폼의 기존 패딩 첫 슬롯을 사용한다.
    look_active: u32,

    // 색상 밴드별 조절. `xyz`가 각각 색상 회전(회전 수) · 채도 · 휘도이고 `w`는 정렬용
    // 여백이다. 유니폼 배열의 원소는 16바이트 경계에 놓여야 하므로 vec3가 아니라 vec4다.
    //
    // **배열들을 스칼라 뒤에 둔다.** 배열의 정렬 때문에 앞에 두면 그 앞뒤로 패딩이 생기고,
    // Rust 쪽 `#[repr(C)]`는 최대 정렬이 4라 같은 패딩을 자동으로 넣어 주지 않는다.
    // 끝에 두면 패딩 위치가 한 곳(`_pad3`)으로 모여 맞추기 쉽다.
    hsl: array<vec4<f32>, 6>,
    camera_look: array<vec4<f32>, 33>,
    mask_active: vec4<u32>,
    mask_data: array<vec4<f32>,144>,
    color_active: vec4<u32>,
    color_data: array<vec4<f32>, 20>,
    // Lightroom Basic 확장(PED10). [0] = 흰색·검정·텍스처·부분 대비, [1] = 안개 제거·생동감·채도·흑백.
    // 끝에 붙여 이전 레이아웃을 읽는 동결 셰이더도 같은 버퍼를 그대로 쓴다.
    basic: array<vec4<f32>, 2>,
    // 안내 영상 대기광(카메라 RGB, xyz)과 준비 표시(w).
    guide: vec4<f32>,
    // 화면 전용 표시. x: 클리핑 표시(J). 출력 경로는 항상 0이다.
    display: vec4<u32>,
    // 자르기 후 효과(E1). [0] 비네팅 양·중간점·원형도·페더, [1] 그레인 양·크기·거칠기·켜짐,
    // [2]·[3] 활성 영역 정규 좌표 → 자르기 정규 좌표 아핀 행(xyz), w는 자르기 출력 폭·높이(px).
    effects: array<vec4<f32>, 4>,
    // 편집 확장 층(E2·E3). [0] 주황 hsl·켜짐, [1] 보라 hsl·곡선 켜짐, [2] 곡선 x1~x4, [3] y1~y4,
    // [4] 접선 t0~t3, [5] t4·t5. 끝점은 (0,0)·(1,1)로 고정이다.
    extension: array<vec4<f32>, 6>,
    // 마스크별 로컬 Basic 세트(E5, PED12). x: 켜짐. 값은 마스크마다 vec4 넷(16슬롯).
    mask_local: vec4<u32>,
    mask_locals: array<vec4<f32>, 16>,
    // 두 번째 마스크 묶음(마스크 5~8, G2). 래스터는 쓰지 않는다. 켜짐은 `mask_active.y`다.
    mask_data2: array<vec4<f32>, 144>,
    mask_locals2: array<vec4<f32>, 16>,
    // 출력 색공간(G3). 행 = 선형 sRGB → 목표 원색 행렬, [0].w 켜짐, [1].w 감마 곡선 켜짐, [2].w 감마.
    output: array<vec4<f32>, 3>,
}

/// 화소 하나의 톤 조절 값. 전역 슬라이더에 마스크 가중치 × 로컬 값을 더한 결과다.
struct Tone {
    contrast: f32,
    shadows: f32,
    highlights: f32,
    whites: f32,
    blacks: f32,
    texture: f32,
    clarity: f32,
    dehaze: f32,
    saturation: f32,
}

@group(0) @binding(0) var<uniform> params: Params;
// CFA 색 인덱스 패턴. 행 우선, 최대 6x6 = 36칸.
@group(0) @binding(1) var<storage, read> cfa_pattern: array<u32>;
// 블랙 레벨 패턴. 행 우선, 최대 6x6 = 36칸.
@group(0) @binding(2) var<storage, read> black_pattern: array<f32>;
// 센서 원시값. 타일 영역 + 데모자이킹 여유분을 담은 텍스처.
//
// CFA 입력은 단일 채널(R16Uint), 이미 색이 분리된 입력은 4채널(Rgba16Uint)로 올라온다.
// 표본 타입이 같은 정수라 바인드 그룹 레이아웃은 하나로 충분하다 — 포맷은 레이아웃의
// 일부가 아니기 때문이다.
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

/// 이미 색이 분리된 입력에서 세 채널을 그대로 읽는다.
///
/// Foveon(3채널)이나 linear DNG(4채널)처럼 화소마다 이미 여러 값이 있는 데이터를 위한
/// 경로다. **데모자이킹을 하지 않는다** — 추정할 것이 없기 때문이다.
///
/// 블랙 레벨 차감과 정규화는 CFA 경로와 같은 규칙을 따른다. 채널별 블랙 보정도 채널
/// 순서대로 적용한다. 4번째 채널은 읽지 않는다 — 3x4 색 변환 행렬의 4번째 열이 0이라
/// 결과에 기여하지 않고, LibRaw도 `colors`가 3이면 앞 세 개만 의미 있다고 본다.
fn separated_sample(row: u32, col: u32) -> vec3<f32> {
    let tex = vec2<i32>(
        i32(col) - i32(params.source_origin.x),
        i32(row) - i32(params.source_origin.y),
    );
    if tex.x < 0 || tex.y < 0 || tex.x >= i32(params.source_size.x) || tex.y >= i32(params.source_size.y) {
        return vec3<f32>(0.0);
    }

    let raw = textureLoad(sensor, tex, 0);

    // 블랙 레벨은 위치 패턴·스칼라가 채널에 공통이고 채널별 보정만 다르다.
    // `black_at`이 둘을 합쳐 주므로 채널마다 부른다.
    let black = vec3<f32>(
        black_at(row, col, COLOR_RED),
        black_at(row, col, COLOR_GREEN),
        black_at(row, col, COLOR_BLUE),
    );
    let span = max(vec3<f32>(params.white_level) - black, vec3<f32>(1.0));
    let value = vec3<f32>(f32(raw.r), f32(raw.g), f32(raw.b));
    return clamp((value - black) / span, vec3<f32>(0.0), vec3<f32>(1.0));
}

/// 좌표를 센서 범위 안으로 되접는다(mirror).
///
/// ## 왜 잘라내지 않고 되접는가
///
/// 2x2 베이어에서 `-x` 되접기와 `2(n-1)-x` 되접기는 모두 **좌표의 홀짝을 보존한다.**
/// 따라서 되접힌 위치의 필터 색이 원래와 같아 CFA 위상이 어긋나지 않는다.
///
/// 단순히 잘라내면(clamp) 홀짝이 바뀌어 **경계에서 색이 뒤집힌다** — 빨강을 읽어야
/// 하는 자리에서 녹색을 읽게 되기 때문이다. 오류가 나지 않고 조용히 틀리는 종류다.
///
/// X-Trans(6x6)에는 이 성질이 성립하지 않으므로 이 함수를 쓰지 않는다.
fn mirror_coord(v: i32, n: i32) -> i32 {
    var x = v;
    if x < 0 {
        x = -x;
    }
    if x >= n {
        x = 2 * (n - 1) - x;
    }
    return clamp(x, 0, max(n - 1, 0));
}

/// 되접기를 적용해 그 위치의 필터 색에 해당하는 원시값을 읽는다.
fn raw_mirrored(row: i32, col: i32) -> f32 {
    let r = mirror_coord(row, i32(params.sensor_size.y));
    let c = mirror_coord(col, i32(params.sensor_size.x));
    return linear_sample(u32(r), u32(c), cfa_color_at(u32(r), u32(c)));
}

/// 베이어 격자에서 지정 위치의 녹색값을 구한다.
///
/// 녹색 위치면 원시값을 그대로 쓰고, 적/청 위치면 **방향성 보간**을 한다.
///
/// ## 방향을 고르는 이유
///
/// 이전 구현은 주변을 거리 가중 평균했다. 평탄면에서는 정확하지만 **경계를 가로질러
/// 섞어 버린다.** 실측에서 사선 경계의 오차가 평탄면의 180배였다
/// (docs/validation/demosaic-quality.md §6.2).
///
/// 경계를 가로지르지 않으려면 **경계가 뻗은 방향으로만** 보간해야 한다. 그 방향은
/// 기울기가 작은 쪽이다. 그래서 가로·세로 각각의 기울기를 재고 작은 쪽을 고른다.
///
/// ## 곡률 보정 항
///
/// 단순히 녹색 이웃 둘을 평균하면 저역 통과 필터가 되어 해상력을 잃는다. 중심 채널
/// (적 또는 청)의 **2차 미분**을 더해 그것을 보정한다.
///
/// ```text
/// 가로 추정 = (G_좌 + G_우)/2 + (2C - C_좌좌 - C_우우)/4
/// ```
///
/// 근거는 적·청·녹이 같은 장면을 보므로 **국소 곡률이 서로 비슷하다**는 점이다.
/// 중심 채널에서 관측한 곡률을 녹색에 옮겨 쓰면 이웃 평균이 놓친 세부를 되살린다.
/// `±2` 위치는 2x2 베이어에서 중심과 같은 색이므로 곡률을 직접 잴 수 있다.
fn bayer_green(row: i32, col: i32) -> f32 {
    let r = mirror_coord(row, i32(params.sensor_size.y));
    let c = mirror_coord(col, i32(params.sensor_size.x));
    let color = cfa_color_at(u32(r), u32(c));
    if color != COLOR_RED && color != COLOR_BLUE {
        return linear_sample(u32(r), u32(c), color);
    }

    let center = linear_sample(u32(r), u32(c), color);

    let g_left = raw_mirrored(r, c - 1);
    let g_right = raw_mirrored(r, c + 1);
    let g_up = raw_mirrored(r - 1, c);
    let g_down = raw_mirrored(r + 1, c);

    let c_left = raw_mirrored(r, c - 2);
    let c_right = raw_mirrored(r, c + 2);
    let c_up = raw_mirrored(r - 2, c);
    let c_down = raw_mirrored(r + 2, c);

    let curve_h = 2.0 * center - c_left - c_right;
    let curve_v = 2.0 * center - c_up - c_down;

    // 기울기는 녹색 이웃의 차이와 중심 채널의 곡률을 함께 본다. 전자는 경계의 존재를,
    // 후자는 세부의 급격함을 알려 준다.
    let grad_h = abs(g_left - g_right) + abs(curve_h);
    let grad_v = abs(g_up - g_down) + abs(curve_v);

    let est_h = 0.5 * (g_left + g_right) + 0.25 * curve_h;
    let est_v = 0.5 * (g_up + g_down) + 0.25 * curve_v;

    // 기울기가 작은 방향이 경계를 가로지르지 않는 방향이다. 같으면 평균한다 —
    // 평탄면이나 대각 경계에서 한쪽을 임의로 고르면 격자 무늬가 생긴다.
    var green = 0.5 * (est_h + est_v);
    if grad_h < grad_v {
        green = est_h;
    } else if grad_v < grad_h {
        green = est_v;
    }
    return clamp(green, 0.0, 1.0);
}

/// 녹색 유사도가 이 값보다 가까우면 같은 물체로 본다 (선형 0~1 기준).
///
/// 0.02는 8비트로 약 5계조에 해당한다. 이보다 작게 잡으면 잡음에 흔들려 한 이웃만
/// 극단적으로 신뢰하게 되고, 크게 잡으면 단순 평균에 가까워져 경계를 가로지른다.
const GREEN_GUIDE_FLOOR: f32 = 0.02;

/// 녹색 유사도로 가중치를 만든다.
///
/// ## 왜 녹색이 안내자인가
///
/// 녹색은 표본이 두 배 많고 방향성 보간으로 이미 정확히 구해 두었다. 따라서 **어느
/// 이웃이 같은 물체에 속하는지**를 녹색이 알려 준다. 녹색이 크게 다른 이웃은 경계
/// 반대편에 있는 것이다.
///
/// 이 보정이 필요한 이유는 실측이 알려 주었다. 색차를 그대로 평균했을 때 유채색
/// 막대 경계에서 **적색이 옆 막대의 값으로 바뀌었다** — 정답 (225,69,69) 자리에
/// (69,69,69)가 나왔다. 녹색은 전 구간 정확했으므로 원인이 색차 단계임이 분명했다.
fn green_guided_weight(green_center: f32, green_neighbor: f32) -> f32 {
    return 1.0 / (GREEN_GUIDE_FLOOR + abs(green_neighbor - green_center));
}

/// 대각 이웃에서 색차(색 − 녹색)를 녹색 유사도로 가중 평균한다.
///
/// 적/청 위치에서 **반대쪽 색**을 구할 때 쓴다. 대각 네 이웃이 그 색이다.
///
/// ## 왜 색 자체가 아니라 색차를 보간하는가
///
/// 적색값을 직접 보간하면 경계에서 크게 틀린다. 적색은 장면의 명암을 그대로 담아
/// 급격히 변하기 때문이다. 반면 **색차 `R − G`는 훨씬 매끄럽다** — 명암 변화가 두
/// 채널에 함께 나타나 상쇄되고, 남는 것은 물체의 색조뿐이다.
///
/// 그래서 매끄러운 색차를 보간한 뒤 이미 정확히 구한 녹색을 더해 되돌린다. 이것이
/// 데모자이킹에서 색차를 쓰는 표준적인 이유다.
fn bayer_diagonal_color_diff(row: i32, col: i32, green_center: f32) -> f32 {
    var sum = 0.0;
    var weight = 0.0;
    for (var dy = -1; dy <= 1; dy = dy + 2) {
        for (var dx = -1; dx <= 1; dx = dx + 2) {
            let rr = row + dy;
            let cc = col + dx;
            let g = bayer_green(rr, cc);
            let w = green_guided_weight(green_center, g);
            sum = sum + w * (raw_mirrored(rr, cc) - g);
            weight = weight + w;
        }
    }
    return sum / max(weight, 1e-6);
}

/// 축 방향 두 이웃에서 색차를 녹색 유사도로 가중 평균한다.
///
/// 녹색 위치에서 적/청을 구할 때 쓴다. 녹색 위치에서는 한 축이 적색, 다른 축이
/// 청색이므로 축별로 따로 계산해야 한다.
///
/// 축은 CFA가 정하므로 방향을 고를 수 없다. 대신 **같은 축의 두 이웃 중 어느 쪽이
/// 같은 물체인지**를 녹색으로 가려낸다.
fn bayer_axis_color_diff(row: i32, col: i32, horizontal: bool, green_center: f32) -> f32 {
    var a = vec2<i32>(row, col - 1);
    var b = vec2<i32>(row, col + 1);
    if !horizontal {
        a = vec2<i32>(row - 1, col);
        b = vec2<i32>(row + 1, col);
    }

    let ga = bayer_green(a.x, a.y);
    let gb = bayer_green(b.x, b.y);
    let wa = green_guided_weight(green_center, ga);
    let wb = green_guided_weight(green_center, gb);
    let da = raw_mirrored(a.x, a.y) - ga;
    let db = raw_mirrored(b.x, b.y) - gb;
    return (wa * da + wb * db) / max(wa + wb, 1e-6);
}

/// 2x2 베이어 전용 데모자이킹.
///
/// 녹색을 방향성 보간으로 먼저 구하고, 적·청은 색차를 보간해 되돌린다. 설계 근거는
/// [`bayer_green`]과 [`bayer_diagonal_color_diff`]의 설명에 있다.
fn demosaic_bayer(row: u32, col: u32) -> vec3<f32> {
    let r = i32(row);
    let c = i32(col);
    let center_color = cfa_color_at(row, col);
    let green = bayer_green(r, c);

    var red = green;
    var blue = green;

    if center_color == COLOR_RED {
        red = linear_sample(row, col, COLOR_RED);
        blue = green + bayer_diagonal_color_diff(r, c, green);
    } else if center_color == COLOR_BLUE {
        blue = linear_sample(row, col, COLOR_BLUE);
        red = green + bayer_diagonal_color_diff(r, c, green);
    } else {
        // 녹색 위치. 좌우가 한 색, 상하가 다른 색이다. 어느 축이 적색인지는 패턴에
        // 따라 다르므로(RGGB/BGGR/GRBG/GBRG) 이웃의 필터 색을 직접 확인한다.
        let horizontal_diff = bayer_axis_color_diff(r, c, true, green);
        let vertical_diff = bayer_axis_color_diff(r, c, false, green);

        let hr = mirror_coord(r, i32(params.sensor_size.y));
        let hc = mirror_coord(c - 1, i32(params.sensor_size.x));
        if cfa_color_at(u32(hr), u32(hc)) == COLOR_RED {
            red = green + horizontal_diff;
            blue = green + vertical_diff;
        } else {
            blue = green + horizontal_diff;
            red = green + vertical_diff;
        }
    }

    return vec3<f32>(clamp(red, 0.0, 1.0), green, clamp(blue, 0.0, 1.0));
}

/// 되접기를 적용한 위치의 CFA 필터 색.
fn cfa_color_mirrored(row: i32, col: i32) -> u32 {
    let r = mirror_coord(row, i32(params.sensor_size.y));
    let c = mirror_coord(col, i32(params.sensor_size.x));
    return cfa_color_at(u32(r), u32(c));
}

/// 그 위치가 녹색 자리면 1.0, 아니면 0.0.
///
/// 분기 대신 마스크를 쓰는 이유는 [`xtrans_green`]의 설명에 있다.
fn green_mask(row: i32, col: i32) -> f32 {
    let color = cfa_color_mirrored(row, col);
    return select(0.0, 1.0, color == COLOR_GREEN);
}

/// 라그랑주 4탭 보간의 안쪽·바깥쪽 계수.
///
/// 노드 −2, −1, +1, +2를 지나는 3차 다항식을 0에서 평가한 값이다. 계수는 유도로
/// 나온다 — 유리수로 정확히 2/3과 −1/6이고 합이 1이다.
///
/// 바깥 계수가 **음수**인 것이 핵심이다. 그래서 이 보간기는 단순 평균보다 중간
/// 주파수를 훨씬 잘 살린다. 0.2 cyc/px에서 응답이 0.682인데 2탭 평균은 0.309다.
const LAGRANGE_INNER: f32 = 0.666666667;
const LAGRANGE_OUTER: f32 = -0.166666667;

/// 한 축을 따라 녹색을 라그랑주 4탭으로 추정한다.
///
/// `(dr, dc)`가 축 방향의 단위 벡터다. 축 위의 −2, −1, +1, +2 위치에서 **녹색
/// 자리만** 골라 쓰고, 쓰이지 않은 계수는 정규화에서도 빼므로 표본이 일부만 있어도
/// 결과가 편향되지 않는다.
///
/// 반환값의 `x`는 가중 합, `y`는 적용된 계수의 합, `z`는 안쪽(±1) 녹색 표본 수다.
/// `z`가 축을 고르는 근거가 된다 — 강제된 축은 2이고 직교 축은 1 이하다.
fn xtrans_green_axis(row: i32, col: i32, dr: i32, dc: i32) -> vec3<f32> {
    let m_in_neg = green_mask(row - dr, col - dc);
    let m_in_pos = green_mask(row + dr, col + dc);
    let m_out_neg = green_mask(row - 2 * dr, col - 2 * dc);
    let m_out_pos = green_mask(row + 2 * dr, col + 2 * dc);

    let v_in_neg = raw_mirrored(row - dr, col - dc);
    let v_in_pos = raw_mirrored(row + dr, col + dc);
    let v_out_neg = raw_mirrored(row - 2 * dr, col - 2 * dc);
    let v_out_pos = raw_mirrored(row + 2 * dr, col + 2 * dc);

    let sum = LAGRANGE_INNER * (m_in_neg * v_in_neg + m_in_pos * v_in_pos)
        + LAGRANGE_OUTER * (m_out_neg * v_out_neg + m_out_pos * v_out_pos);
    let weight = LAGRANGE_INNER * (m_in_neg + m_in_pos)
        + LAGRANGE_OUTER * (m_out_neg + m_out_pos);

    return vec3<f32>(sum, weight, m_in_neg + m_in_pos);
}

/// X-Trans 격자에서 지정 위치의 녹색값을 구한다.
///
/// ## 왜 베이어 경로를 쓸 수 없는가
///
/// 베이어에서는 적/청 자리의 상하좌우가 모두 녹색이라 **가로냐 세로냐를 고를** 수
/// 있고, ±2가 중심과 같은 색이라 곡률을 직접 잴 수 있다. X-Trans는 두 전제가 모두
/// 깨진다.
///
/// 6x6 배치를 조사한 결과가 이렇다.
///
/// ```text
/// G G R G G B
/// G G B G G R
/// B R G R B G
/// G G B G G R
/// G G R G G B
/// R B G B R G
/// ```
///
/// 비녹색 자리 16개는 **예외 없이 한 축에만** ±1 녹색이 있다(8개는 가로, 8개는
/// 세로). 방향을 고를 여지가 없고 패턴이 축을 강제한다. 대신 그 축을 따라
/// **네 개의 녹색**이 −2, −1, +1, +2에 놓인다 — 어느 자리에서나 `B G G R G G B`
/// 꼴이다. 같은 색은 축을 따라 ±2에 하나도 없으므로(0/16) 곡률을 직접 잴 수 없다.
///
/// ## 그래서 무엇을 하는가
///
/// 네 녹색 표본으로 **라그랑주 4탭 보간**을 한다. 곡률을 따로 재는 대신 3차
/// 다항식이 곡률까지 흡수하며, 음의 외곽 계수가 그 역할을 한다. 축은 안쪽 표본
/// 수가 많은 쪽을 고른다 — 강제된 축은 2개, 직교 축은 1개 이하다.
///
/// ## 분기하지 않는 이유
///
/// 자리별로 `if`를 쓰면 워프 안에서 분기가 갈라진다. 베이어에서 홀수 배율이 3배
/// 느려진 원인이 그것이다([phase0-benchmark
/// §5.1](../../../docs/validation/phase0-benchmark.md)). 베이어는 배율을 짝수로 골라
/// 피할 수 있지만 X-Trans는 주기가 6이라 배율 6의 배수가 아니면 한 워프에 여러
/// 위상이 섞인다. **피할 수 없으므로 처음부터 마스크로 쓴다.**
///
/// ## 링잉 제한
///
/// 음의 외곽 계수는 세부를 살리는 대신 경계에서 넘치게 한다(나이키스트 응답
/// −1.667). 그래서 결과를 **안쪽 두 표본의 범위로 제한**한다. 없던 극값을 만들지
/// 않는다는 원리이며, 중간 주파수 이득은 범위 안에서 그대로 유지된다.
fn xtrans_green(row: i32, col: i32) -> f32 {
    let center_color = cfa_color_mirrored(row, col);
    let center = raw_mirrored(row, col);

    let h = xtrans_green_axis(row, col, 0, 1);
    let v = xtrans_green_axis(row, col, 1, 0);

    // 안쪽 녹색이 둘 있는 축이 패턴이 강제한 축이다. 같으면 가로를 쓴다 —
    // X-Trans에서는 그런 경우가 없지만 다른 패턴이 들어와도 정의되어 있어야 한다.
    let use_h = h.z >= v.z;
    let sum = select(v.x, h.x, use_h);
    let weight = select(v.y, h.y, use_h);
    let dr = select(1, 0, use_h);
    let dc = select(0, 1, use_h);

    var green = center;
    if weight > 1e-6 {
        green = sum / weight;
    }

    // 링잉 제한 — 안쪽 두 표본의 범위를 넘지 않게 한다. 표본이 하나뿐이면 범위가
    // 한 점이 되어 그 값으로 고정된다.
    let a = raw_mirrored(row - dr, col - dc);
    let b = raw_mirrored(row + dr, col + dc);
    let ma = green_mask(row - dr, col - dc);
    let mb = green_mask(row + dr, col + dc);
    let lo = min(select(b, a, ma > 0.5), select(a, b, mb > 0.5));
    let hi = max(select(b, a, ma > 0.5), select(a, b, mb > 0.5));
    green = clamp(green, lo, hi);

    // 녹색 자리에서는 추정하지 않고 측정값을 쓴다.
    green = select(green, center, center_color == COLOR_GREEN);
    return clamp(green, 0.0, 1.0);
}

/// 복원된 녹색 평면의 한 축에서 **교대 진동의 세기**를 잰다.
///
/// 나이키스트 근처에서 CFA가 담지 못한 정보를 색으로 만들어내는 것을 막기 위한
/// 판별식이다. 축의 양쪽에서 바깥에서 안쪽으로 가는 변화를 각각 재고 곱한다.
///
/// ```text
///   d₋ = g₋₁ − g₋₂        d₊ = g₊₁ − g₊₂        결과 = √max(0, d₋·d₊)
/// ```
///
/// - **주기 2로 번갈아 오르내리면** 양쪽이 같은 방향으로 꺾여 곱이 크게 양수가 된다.
///   진폭 A에서 2A가 나온다
/// - **램프면** 한쪽은 오르고 한쪽은 내려 곱이 음수다 → 0으로 자른다
/// - **계단이면** 한쪽 변화가 0이어서 곱이 0이다. 계단이 창 안 **어디에 있어도**
///   그렇다
///
/// 마지막 성질이 핵심이다. 처음에는 `|g₋₂ − g₋₁ − g₊₁ + g₊₂|`를 썼는데 그것은
/// 계단이 **정확히 중앙에 있을 때만** 0이고 다른 위치에서는 계단 높이만큼 반응했다.
/// 그래서 모든 경계에서 채도가 빠졌다 — 실측에서 color_bars가 32.5dB에서 19.2dB로
/// 무너졌다.
///
/// 원시 표본이 아니라 **복원된 녹색 평면**에서 재는 이유가 또 있다. 원시 표본으로
/// 재면 녹색 자리(36칸 중 20칸)에서는 강제 축의 네 탭이 모두 녹색이 아니어서 판별식이
/// 아예 성립하지 않는다. 그 절반 이상의 화소에서 채도가 그대로 통과해 앨리어싱이
/// 남았다. 복원된 평면에서는 어느 자리에서나 성립한다.
fn green_alternation(g_out_neg: f32, g_in_neg: f32, g_in_pos: f32, g_out_pos: f32) -> f32 {
    let d_neg = g_in_neg - g_out_neg;
    let d_pos = g_in_pos - g_out_pos;
    return sqrt(max(0.0, d_neg * d_pos));
}

/// X-Trans 색차 가중의 녹색 유사도 하한. 실험용으로 분리했다.
/// X-Trans 색차 가중의 녹색 유사도 하한.
///
/// 베이어와 같은 값을 쓴다. 이 값을 키우면 나이키스트 위색이 줄지만 실제 색 경계의
/// 정확도가 함께 떨어진다 — 실측에서 0.02일 때 color_bars 32.5dB / 나이키스트 위색
/// 75.3이고, 0.50일 때 27.4dB / 37.7이었다. 앨리어싱은
/// [`XTRANS_ALTERNATION_LIMIT`]으로 따로 다루고 이 값은 실제 색을 위해 남긴다.
const XTRANS_GUIDE_FLOOR: f32 = 0.02;

/// 이 세기의 교대 진동에서 채도를 완전히 없앤다 (선형 0~1 기준).
///
/// 나이키스트 근처에서는 CFA가 담지 못한 정보를 복원할 수 없다. 그때 **없는 색을
/// 만들어내는 것보다 무채색으로 무너지는 편이 낫다** — 사람 눈에 위색은 해상력
/// 부족보다 훨씬 거슬린다.
///
/// 값은 측정으로 정한다. 작게 잡으면 실제 색 경계에서도 채도가 빠지고, 크게 잡으면
/// 앨리어싱이 그대로 남는다.
const XTRANS_ALTERNATION_LIMIT: f32 = 0.35;

/// 이 정도로 색차가 흩어지면 채도를 완전히 없앤다 (표준편차, 선형 0~1 기준).
///
/// 값은 측정으로 정한다. 작게 잡으면 실제 색 경계에서도 채도가 빠지고, 크게 잡으면
/// 앨리어싱이 남는다.
const XTRANS_DIFF_SPREAD_LIMIT: f32 = 0.50;

/// 가중 색차의 표준편차.
///
/// 가중 평균의 이차 모멘트에서 분산을 낸다. 부동소수 오차로 분산이 아주 작은 음수가
/// 될 수 있으므로 0으로 자른다.
fn xtrans_diff_spread(sum: f32, sum_sq: f32, weight: f32) -> f32 {
    if weight <= 1e-6 {
        return 0.0;
    }
    let mean = sum / weight;
    return sqrt(max(0.0, sum_sq / weight - mean * mean));
}

/// 색차용 값싼 녹색 추정.
///
/// [`xtrans_green`]의 4탭 라그랑주는 조회를 24회 한다. 색차 창의 13자리마다 그것을
/// 부르면 화소당 336회가 되어 예산(138회)을 크게 넘는다 — 실측에서 9.04ms/MP였다.
///
/// 그래서 이웃에는 **강제 축의 2탭 평균**을 쓴다. 조회는 8회로 3배 싸다. 근거는
/// 색차가 매끄럽다는 전제 자체다 — 이웃의 녹색은 `색 − 녹색`을 만드는 데만 쓰이고
/// 그 값은 저주파다. 선명함이 필요한 곳은 출력 화소의 녹색이며 거기에는 4탭을 쓴다.
///
/// 녹색 자리에서는 측정값을 그대로 쓰므로 추정 오차가 없다(36칸 중 20칸).
fn xtrans_green_cheap(row: i32, col: i32) -> f32 {
    let center_color = cfa_color_mirrored(row, col);
    let center = raw_mirrored(row, col);

    // 안쪽 마스크 넷으로 축을 고른다. 강제된 축은 양쪽이 녹색이고 직교 축은 아니다.
    let mh = green_mask(row, col - 1) + green_mask(row, col + 1);
    let mv = green_mask(row - 1, col) + green_mask(row + 1, col);
    let use_h = mh >= mv;
    let dr = select(1, 0, use_h);
    let dc = select(0, 1, use_h);

    let a = raw_mirrored(row - dr, col - dc);
    let b = raw_mirrored(row + dr, col + dc);
    let ma = green_mask(row - dr, col - dc);
    let mb = green_mask(row + dr, col + dc);

    var green = center;
    let weight = ma + mb;
    if weight > 0.5 {
        green = (ma * a + mb * b) / weight;
    }
    green = select(green, center, center_color == COLOR_GREEN);
    return clamp(green, 0.0, 1.0);
}

/// X-Trans 격자에서 세 채널을 복원한다.
///
/// 녹색은 [`xtrans_green`]이 만들고, 적·청은 **색차 `색 − 녹색`을 보간**한다.
/// 색차를 쓰는 이유는 [`bayer_diagonal_color_diff`]의 설명과 같다 — 색 자체는
/// 장면의 명암을 담아 급격히 변하지만 색차는 매끄럽다.
///
/// ## 창의 모양과 크기
///
/// `|dr| + |dc| <= 2`인 다이아몬드 13자리를 본다. 6x6 배치의 모든 위치에서 이 창에
/// **적색이 최소 2개, 청색이 최소 2개** 들어 있다(3x3은 최소 1개뿐이라 잡음에
/// 흔들리고, 5x5는 최소 4개지만 읽기 예산을 넘는다).
///
/// 읽기 횟수는 중심 녹색 8회 + 13자리 × (원값 1회 + 녹색 8회) = **125회**다.
/// 프리뷰 배율 4에서 화소당 상한이 138회이므로 예산 안이다
/// (roadmap_02 §4.3, `git show dd864b4:docs/roadmaps/roadmap_02.md`).
///
/// ## 가중
///
/// 녹색 유사도로 가중한다([`green_guided_weight`]). 색차가 매끄럽다는 전제는 같은
/// 물체 안에서만 성립하므로, 경계를 넘는 이웃을 그대로 평균하면 색이 번진다.
/// 베이어에서 이 가중을 넣지 않았을 때 색 경계의 PSNR이 26.1dB에서 24.1dB로
/// 나빠졌다(ADR-0009).
fn demosaic_xtrans(row: u32, col: u32) -> vec3<f32> {
    let r = i32(row);
    let c = i32(col);
    let green = xtrans_green(r, c);

    // 축 위의 복원된 녹색을 모은다. 색차 루프가 어차피 계산하는 값이므로 추가
    // 읽기가 없다.
    var gh = vec4<f32>(0.0); // (−2, −1, +1, +2) 가로
    var gv = vec4<f32>(0.0); // (−2, −1, +1, +2) 세로

    var red_sum = 0.0;
    var red_weight = 0.0;
    var blue_sum = 0.0;
    var blue_weight = 0.0;

    // 다이아몬드 창을 **루프 범위로** 표현한다. 마스크로 걸러도 몸통은 그대로
    // 실행되므로 25자리의 비용을 다 치른다 — 실측에서 창을 3x3으로 줄여도 빨라지지
    // 않은 이유가 그것이었다. 범위 자체를 좁히면 13번만 돈다.
    //
    // `dr`은 레인 간 균일하므로 안쪽 범위가 그것에 의존해도 분기가 갈라지지 않는다.
    for (var dr = -2; dr <= 2; dr = dr + 1) {
        let span = 2 - abs(dr);
        for (var dc = -span; dc <= span; dc = dc + 1) {
            let sr = r + dr;
            let sc = c + dc;

            let color = cfa_color_mirrored(sr, sc);
            let value = raw_mirrored(sr, sc);
            let neighbor_green = xtrans_green_cheap(sr, sc);
            let diff = value - neighbor_green;

            // 축 위의 값을 골라 담는다. 동적 인덱싱은 D3D12에서 컴파일되지 않으므로
            // 선택으로 쓴다.
            let h_row = dr == 0;
            let v_col = dc == 0;
            gh.x = gh.x + select(0.0, neighbor_green, h_row && dc == -2);
            gh.y = gh.y + select(0.0, neighbor_green, h_row && dc == -1);
            gh.z = gh.z + select(0.0, neighbor_green, h_row && dc == 1);
            gh.w = gh.w + select(0.0, neighbor_green, h_row && dc == 2);
            gv.x = gv.x + select(0.0, neighbor_green, v_col && dr == -2);
            gv.y = gv.y + select(0.0, neighbor_green, v_col && dr == -1);
            gv.z = gv.z + select(0.0, neighbor_green, v_col && dr == 1);
            gv.w = gv.w + select(0.0, neighbor_green, v_col && dr == 2);

            let w = 1.0 / (XTRANS_GUIDE_FLOOR + abs(neighbor_green - green));
            let is_red = select(0.0, 1.0, color == COLOR_RED);
            let is_blue = select(0.0, 1.0, color == COLOR_BLUE);

            red_sum = red_sum + w * is_red * diff;
            red_weight = red_weight + w * is_red;
            blue_sum = blue_sum + w * is_blue * diff;
            blue_weight = blue_weight + w * is_blue;
        }
    }

    // 창에 그 색이 하나도 없으면 색차를 0으로 본다 — 6x6 배치에서는 일어나지
    // 않지만(최소 2개), 다른 패턴이 들어와도 0으로 나누지 않아야 한다.
    var red = green;
    if red_weight > 1e-6 {
        red = green + red_sum / red_weight;
    }
    var blue = green;
    if blue_weight > 1e-6 {
        blue = green + blue_sum / blue_weight;
    }

    // 색을 얼마나 믿을지 두 가지로 판단한다.
    //
    // **첫째, 녹색 평면의 교대 진동.** 두 축 중 큰 쪽을 쓴다 — 한 방향으로만
    // 진동하는 1픽셀 선도 복원할 수 없다. 근거는 [`green_alternation`]에 있다.
    let alternation = max(
        green_alternation(gh.x, gh.y, gh.z, gh.w),
        green_alternation(gv.x, gv.y, gv.z, gv.w),
    );
    let confidence = 1.0 - clamp(alternation / XTRANS_ALTERNATION_LIMIT, 0.0, 1.0);

    // 색차의 **분산**을 신뢰도로 쓰는 것도 시도했으나 되돌렸다. 위색은 거의 사라졌지만
    // (나이키스트 평균 32.2 → 0.01) 실제 색 경계가 무너졌다(color_bars 32.3 → 17.3dB).
    //
    // 이유가 원리적이다. **녹색이 같은데 색만 다른 경계**가 실제로 존재한다 — 밝기가
    // 비슷한 적색 막대와 회색이 그렇다. 그런 곳에서 색차는 두 값으로 갈리므로 분산이
    // 크고, 앨리어싱과 구별되지 않는다. 둘을 가르는 것은 흩어짐의 **크기**가 아니라
    // 공간적 배열이며(경계는 한쪽씩 뭉치고 앨리어싱은 번갈아 놓인다) 분산은 그 정보를
    // 버린다.
    //
    // 나이키스트 위색을 더 줄이는 일은 별도 항목으로 남긴다(roadmap_02).

    red = green + (red - green) * confidence;
    blue = green + (blue - green) * confidence;

    return vec3<f32>(clamp(red, 0.0, 1.0), green, clamp(blue, 0.0, 1.0));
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

/// Rec.709 휘도 가중치. 선형 sRGB에서 휘도를 뽑는 표준 계수다.
const LUMA_709: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

/// 원주율. WGSL에 내장 상수가 없다.
const PI: f32 = 3.14159265;

/// 톤 곡선의 회전축이 되는 선형값 — 중간 회색(18% 반사율)이다.
const TONE_PIVOT: f32 = 0.18;

/// 휘도 하나에 톤 곡선을 적용한다.
///
/// ## 구성
///
/// 두 단계다. 먼저 **중간 회색을 축으로 로그 공간에서 기울기**를 준다. 축이 보존되므로
/// 대비를 올려도 중간 톤의 밝기가 밀리지 않는다 — 대비 슬라이더가 노출 슬라이더처럼
/// 동작해 버리는 것을 막는다.
///
/// 기울기를 올리면 입력 1.0이 1보다 큰 값으로 나가므로, 그 지점을 정확히 흰색으로
/// 맞추는 **확장 Reinhard 어깨**를 붙여 부드럽게 되돌린다. 하드 클리핑 대신 어깨를
/// 쓰는 이유는 클리핑이 하이라이트의 색을 뭉개기 때문이다.
///
/// ## 성질
///
/// - `contrast == 1.0`이면 어깨의 백색점 `w`가 정확히 1이 되어 **곡선이 항등이 된다.**
///   즉 이 파라미터는 기존 동작을 그대로 포함하며, 기본값에서 아무것도 바꾸지 않는다
/// - 도함수가 항상 양수여서 **엄격히 단조 증가**한다. 그레이 램프의 명도 순서가
///   뒤집히지 않는다는 뜻이며, 색 측정의 E2b 판정이 곡선과 무관하게 유지된다
/// - `x = 1`은 `contrast`와 무관하게 항상 `1`로 간다
fn tone_curve(x: f32, contrast: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let y = TONE_PIVOT * pow(x / TONE_PIVOT, contrast);
    // 입력 1.0이 기울기 적용 후 도달하는 값. 이것을 어깨의 백색점으로 삼는다.
    let w = TONE_PIVOT * pow(1.0 / TONE_PIVOT, contrast);
    return y * (1.0 + y / (w * w)) / (1.0 + y);
}

/// 영역 가중 보정의 계수 상한.
///
/// ## 왜 이 값인가 — 단조성을 보장하기 위해서다
///
/// 보정은 `y = x + a·w(x)` 형태다. 이것이 단조 증가하려면 모든 x에서
/// `1 + a·w'(x) > 0`이어야 한다.
///
/// 섀도 가중 함수 `w_s(x) = 4x(1-x)²`의 도함수는 `4(1-x)(1-3x)`이고 `x = 0`에서 최대
/// 절댓값 **4**를 갖는다. 하이라이트 가중 `w_h(x) = 4x²(1-x)`의 도함수는 `4x(2-3x)`이고
/// `x = 1`에서 절댓값 **4**다.
///
/// 따라서 `|a| ≤ 1/4`이면 `1 + a·w' ≥ 1 - 1 = 0`을 넘지 않으므로 **단조성이 보장된다.**
/// 사용자 값 −1~+1을 이 범위로 옮긴다.
const REGION_GAIN_LIMIT: f32 = 0.25;

/// 섀도 영역 가중 함수. 0과 1에서 0이 되고 어두운 쪽에 치우쳐 있다.
///
/// 양 끝에서 0이 되는 것이 중요하다 — **검정은 검정으로, 흰색은 흰색으로 남는다.**
/// 그래서 섀도를 조절해도 흰색이 회색이 되거나 검정이 들뜨지 않는다.
fn shadow_weight(x: f32) -> f32 {
    let inv = 1.0 - x;
    return 4.0 * x * inv * inv;
}

/// 하이라이트 영역 가중 함수. 0과 1에서 0이 되고 밝은 쪽에 치우쳐 있다.
fn highlight_weight(x: f32) -> f32 {
    return 4.0 * x * x * (1.0 - x);
}

/// 섀도·하이라이트 보정을 적용한다.
///
/// ## 왜 영역 가중인가
///
/// 대비(`tone_curve`)는 전 계조를 한꺼번에 기울인다. 그러나 사진 편집에서 필요한 것은
/// **어두운 부분만 들어올리거나 밝은 부분만 눌러 내리는 것**이다 — 역광 사진의 그림자를
/// 살리면서 하늘은 그대로 두는 식이다.
///
/// 그래서 영역에 치우친 가중 함수를 곱해 더한다. 계수 상한이 단조성을 보장하므로
/// (`REGION_GAIN_LIMIT` 참고) 어떤 조합에서도 계조가 뒤집히지 않는다.
///
/// 두 보정은 **순서와 무관하게 합산**한다. 곱하거나 순차 적용하면 한쪽이 다른 쪽의
/// 유효 범위를 바꿔 조절이 서로 간섭한다.
fn apply_regions(x: f32, shadows: f32, highlights: f32) -> f32 {
    if shadows == 0.0 && highlights == 0.0 {
        return x;
    }
    let s = clamp(shadows, -1.0, 1.0) * REGION_GAIN_LIMIT;
    let h = clamp(highlights, -1.0, 1.0) * REGION_GAIN_LIMIT;
    let y = x + s * shadow_weight(x) + h * highlight_weight(x);
    return clamp(y, 0.0, 1.0);
}

/// 톤 곡선을 **휘도에만** 적용하고 채널 비율을 유지한다.
///
/// ## 왜 채널별로 적용하지 않는가
///
/// RGB 각 채널에 곡선을 따로 걸면 구현이 더 간단하고 채도가 올라가 보기에 화려해진다.
/// 그러나 그 과정에서 **색상이 틀어진다** — 채널마다 곡선의 기울기가 다른 지점에
/// 놓이므로 비율이 깨지기 때문이다.
///
/// 이 프로젝트는 색 정확도를 목표로 삼으므로(project.md §3) 색상을 보존하는 쪽을 택했다.
/// 부수적으로 **중성색이 중성으로 유지된다** — `r == g == b`이면 휘도가 곧 그 값이고
/// 비율 배수가 세 채널에 같게 걸리므로 결과도 `r == g == b`다. 색 측정의 E2a 판정이
/// 톤 곡선과 무관하게 유지되는 근거다.
///
/// 결과가 표현 범위를 넘을 수 있으므로 호출 측이 이어서 [`fit_to_gamut`]을 적용한다.
fn apply_tone(rgb: vec3<f32>, tone: Tone) -> vec3<f32> {
    let lum = dot(rgb, LUMA_709);
    // 행렬 변환 후 음수나 0이 나올 수 있다. 그 경우 비율 배수를 계산할 수 없다.
    if lum <= 1e-6 {
        return rgb;
    }
    // 대비를 먼저 걸고 영역 보정을 얹는다. 순서가 중요하다 — 영역 가중 함수가
    // 0~1 범위를 전제하므로 어깨를 거쳐 범위가 정리된 뒤에 적용해야 한다.
    let curved = tone_curve(lum, tone.contrast);
    let adjusted = apply_whites_blacks(
        apply_regions(curved, tone.shadows, tone.highlights),
        tone.whites,
        tone.blacks,
    );
    return rgb * (adjusted / lum);
}

/// 밝은 영역·흰색 계열을 누를 때, 노출 뒤 1을 넘었던 화소를 넘은 정도만큼 휘도 쪽으로 탈색한다.
///
/// 센서에서 잘린 하이라이트는 채널 비율이 WB 승수(흔히 자홍)다. 1을 넘은 채로 두면 색역 맞춤이
/// 흰색으로 정리하지만, 누르기로 범위 안에 들어오면 그 비율이 분홍빛으로 드러난다.
/// 누르기가 없으면(밝은 영역·흰색 계열 ≥ 0) 아무것도 바꾸지 않아 기존 출력과 같다.
fn desaturate_compressed_highlights(rgb: vec3<f32>, overflow: f32, tone: Tone) -> vec3<f32> {
    if (tone.highlights >= 0.0 && tone.whites >= 0.0) || overflow <= 0.0 {
        return rgb;
    }
    let amount = clamp(overflow / 0.5, 0.0, 1.0);
    return mix(rgb, vec3<f32>(dot(rgb, LUMA_709)), amount);
}

/// 흰색·검정 계열(Lightroom Whites/Blacks). `photo_core::basic::whites_blacks`와 같은 식이다.
///
/// 감마 2.2 지각 공간에서 양 끝을 움직인다: 흰색 `p + a·p⁴`, 검정 `p + b·(1−p)⁴`.
/// 계수 상한(0.25, 0.15) 안에서 단조 증가하며 두 값이 0이면 왕복 없이 그대로 돌려준다.
fn apply_whites_blacks(lum: f32, whites: f32, blacks: f32) -> f32 {
    if (whites == 0.0 && blacks == 0.0) || lum <= 0.0 {
        return lum;
    }
    let p = pow(lum, 1.0 / 2.2);
    let pc = min(p, 1.0);
    let inv = 1.0 - pc;
    let a = clamp(whites, -1.0, 1.0) * 0.25;
    let b = clamp(blacks, -1.0, 1.0) * 0.15;
    let q = p + a * pc * pc * pc * pc + b * inv * inv * inv * inv;
    if q <= 0.0 {
        return 0.0;
    }
    return pow(q, 2.2);
}

/// 생동감·채도(Lightroom Vibrance/Saturation). `photo_core::basic::vibrance_saturation`과 같은 식이다.
///
/// 휘도를 축으로 색 차이를 늘이거나 줄인다. 생동감은 이미 채도가 높은 색과 주황(피부) 계열을
/// 덜 움직인다. 두 값이 0이면 그대로 돌려준다.
fn apply_vibrance_saturation(rgb: vec3<f32>, saturation: f32) -> vec3<f32> {
    let vibrance = params.basic[1].y;
    if vibrance == 0.0 && saturation == 0.0 {
        return rgb;
    }
    let lum = dot(rgb, LUMA_709);
    let mx = max(rgb.r, max(rgb.g, rgb.b));
    let mn = min(rgb.r, min(rgb.g, rgb.b));
    var sat = 0.0;
    if mx > 1e-6 {
        sat = clamp((mx - mn) / mx, 0.0, 1.0);
    }
    var skin = 0.0;
    if rgb.r >= rgb.g && rgb.g >= rgb.b && mx - mn > 1e-6 {
        let t = (rgb.g - rgb.b) / (rgb.r - rgb.b);
        skin = clamp(1.0 - abs((t - 0.45) / 0.3), 0.0, 1.0);
    }
    let v = clamp(vibrance, -1.0, 1.0) * (1.0 - sat) * (1.0 - 0.5 * skin);
    let factor = max((1.0 + clamp(saturation, -1.0, 1.0)) * (1.0 + v), 0.0);
    return vec3<f32>(lum) + (rgb - vec3<f32>(lum)) * factor;
}

/// 범위를 넘는 색을 **색상을 유지한 채** 표현 가능한 범위로 되돌린다.
///
/// ## 무엇이 문제였나
///
/// 이전에는 채널을 각각 0~1로 잘라냈다. 그러면 세 채널이 서로 다른 시점에 멈추므로
/// **채널 비율이 깨져 색이 틀어진다.** 밝은 하늘이 분홍빛이 되는 원인이 그것이었다
/// (ADR-0005 §4.5). 실측에서 Nikon Z 8의 하이라이트 픽셀 **65.5%** 가 R과 B가 모두
/// G를 넘는 마젠타 상태였다.
///
/// 범위를 벗어나는 방향은 **두 가지**다.
///
/// - **위로**: 노출이나 톤으로 채널이 1을 넘는다. 밝은 영역에서 일어난다
/// - **아래로**: 카메라→sRGB 행렬이 채널을 음수로 보낸다. **sRGB 색역 밖의 색**이
///   그렇게 된다 — 카메라 센서는 sRGB보다 넓은 범위를 담을 수 있기 때문이다.
///   실측에서 행렬의 비대각 성분이 −0.94, −5.28처럼 큰 음수를 갖는다
///
/// 둘 다 잘라내면 색상이 틀어진다. 아래쪽을 잘라내는 것은 특히 **채도가 높은 색**에서
/// 나타나므로 꽃이나 조명처럼 선명한 피사체가 영향을 받는다.
///
/// ## 어떻게 고치는가
///
/// 잘라내는 대신 **목표 휘도의 회색 쪽으로 필요한 만큼만 섞는다.** 회색은 색상이 없는
/// 방향이므로 이 혼합은 색상을 그대로 두고 채도만 낮춘다.
///
/// 위아래를 같은 원리로 다룬다.
///
/// - 최소 채널이 음수면 **정확히 0이 되는 비율**만큼 섞는다 (색역 압축)
/// - 최대 채널이 1을 넘으면 **정확히 1이 되는 비율**만큼 섞는다
///
/// 필요 이상으로 탈색하지 않으므로 색이 회색 덩어리로 뭉개지지 않는다. 아래쪽을 먼저
/// 처리하는 이유는 그 혼합이 최대 채널을 낮추기도 해서, 이후 위쪽 처리가 덜 필요해지기
/// 때문이다 — 반대 순서면 두 번 탈색한다.
///
/// 사람이 아주 밝은 것을 흰색으로 보는 것과도 맞는다 — 노출이 오를수록 색이 흰쪽으로
/// 수렴한다.
///
/// 실측 결과 마젠타 비율이 Nikon Z 8에서 65.5% → 0.1%, Leica SL2에서 31.6% → 0.3%로
/// 떨어졌다.
///
/// ## 주의 — 기본 동작을 바꾼다
///
/// 이 처리는 톤 설정과 무관하게 **항상** 적용된다. 잘라내기가 틀린 처리이므로 되돌릴
/// 이유가 없다.
/// 블랙·화이트 포인트. 입력의 어느 밝기를 검정과 흰색으로 볼지 정한다.
///
/// ## 톤 곡선과 무엇이 다른가
///
/// 톤 곡선은 계조를 **재배치**한다 — 양 끝을 움직이지 않고 가운데를 늘이거나 줄인다.
/// 블랙·화이트 포인트는 **범위를 잘라낸다.** 검정보다 어두운 것은 검정이 되고 흰색보다
/// 밝은 것은 흰색이 된다. 잘린 정보는 돌아오지 않는다.
///
/// 그래서 톤 곡선 **앞**에 둔다. 곡선이 다룰 입력 범위를 먼저 정하는 것이 순서다.
///
/// ## 형태
///
/// ```text
///   y' = (y − black) / (white − black)
/// ```
///
/// `black = 0`, `white = 1`이면 `y' = y`로 **정확히 항등**이다 — 나눗셈이 1로
/// 나누는 것이 되므로 근사가 아니다.
///
/// 휘도에만 걸고 RGB를 비례로 조정한다. 채널마다 따로 걸면 채널이 서로 다른 시점에
/// 잘려 **색상이 틀어진다** — 하이라이트 마젠타와 같은 종류의 결함이다
/// ([`fit_to_gamut`] 참고).
///
/// ## 음수는 검정으로
///
/// 블랙 포인트보다 어두운 화소는 `y'`가 음수가 된다. 그것을 그대로 두면 뒤의 색역
/// 맞춤이 **색상을 유지하려고** 회색을 섞어 되살린다 — 잘라내려던 의도와 반대다.
/// 여기서 0으로 눌러 검정으로 만든다.
fn apply_levels(rgb: vec3<f32>, black: f32, white: f32) -> vec3<f32> {
    // 정확히 중립이면 손대지 않는다. 대수적으로도 항등이지만 아래의 잘라내기 분기가
    // **색역 밖 화소를 검정으로 만들어 버리므로** 일찍 돌려주어야 한다.
    if black <= 0.0 && abs(white - 1.0) < 1e-9 {
        return rgb;
    }

    let span = white - black;
    // 화이트가 블랙보다 낮거나 같으면 정의되지 않는다. 손대지 않는다.
    if span <= 1e-6 {
        return rgb;
    }
    let y = dot(rgb, LUMA_709);
    let mapped = (y - black) / span;
    if mapped <= 0.0 {
        // 블랙 포인트를 올린 것은 **잘라내겠다는 뜻**이므로 검정으로 만든다.
        if black > 0.0 {
            return vec3<f32>(0.0);
        }
        // 블랙이 0인데 휘도가 0 이하인 것은 잘라낼 대상이 아니라 **색역 밖의 색**이다.
        // 카메라→sRGB 행렬이 채도 높은 색을 음수로 보낸 결과이며, 뒤의 색역 맞춤이
        // 색상을 유지한 채 되돌린다. 여기서 검정으로 만들면 그 색이 사라진다 —
        // 일반 사진에서 0.5~6% 화소가 해당한다(ADR-0007 §5.7).
        return rgb;
    }
    // 휘도가 0이면 이미 검정이라 비율을 구할 수 없다.
    if y <= 1e-6 {
        return rgb;
    }
    return rgb * (mapped / y);
}

/// 색상 밴드 수. RGB 원색과 보색 여섯 곳에 하나씩 둔다.
///
/// 60도 간격으로 고르게 놓으면 **가중치의 합이 정확히 1**이 되는 올림 코사인
/// 창을 쓸 수 있다(±60도 폭). 밴드마다 폭이 다르면 합이 1이 아니어서 파라미터를
/// 모두 같게 두어도 색이 미묘하게 변한다.
///
/// 순서: 적(0°) · 황(60°) · 녹(120°) · 청록(180°) · 청(240°) · 자홍(300°)
const HSL_BANDS: u32 = 6u;
/// Rec.709 순수 빨강의 Cb·Cr 각도(회전 수). 밴드 0(빨강)의 중심이다.
const HSL_RED_TURNS: f32 = 0.2859;

/// Rec.709의 Cb·Cr 계수. 색상 회전과 채도 조절을 **선형 변환**으로 표현하기 위한 것이다.
///
/// 왜 이 공간인가. RGB를 HSL로 바꿨다 되돌리면 부동소수 왕복 오차가 남아 **중립
/// 파라미터에서도 결과가 미세하게 바뀐다.** Cb·Cr 평면에서는 색상 회전이 회전 행렬,
/// 채도가 배율이므로 0에서 **정확히 항등 행렬**이 된다 — 근사가 아니다.
const CB_SCALE: f32 = 1.8556;
const CR_SCALE: f32 = 1.5748;

/// 색상 밴드 가중치. 밴드 중심에서 1, ±60도에서 0이 되는 올림 코사인이다.
///
/// 여섯 밴드의 가중치를 모두 더하면 **어느 색상에서나 정확히 1**이다. 그래서
/// 파라미터가 모두 같으면 밴드 경계에서 값이 튀지 않는다.
fn hsl_band_weight(hue_turns: f32, band: u32) -> f32 {
    let center = f32(band) / f32(HSL_BANDS);
    // 색상은 원형이다. 가장 가까운 방향의 거리를 쓴다.
    var d = hue_turns - center;
    d = d - round(d);
    let x = abs(d) * f32(HSL_BANDS);
    // x는 밴드 간격 단위의 거리다. 1을 넘으면 이 밴드의 영향 밖이다.
    if x >= 1.0 {
        return 0.0;
    }
    return 0.5 * (1.0 + cos(PI * x));
}

/// 색상·채도·휘도를 밴드별로 조절한다.
///
/// ## 형태
///
/// 세 조절 모두 **0에서 정확히 항등**이 되도록 잡았다.
///
/// - **색상**: Cb·Cr 평면에서 회전. 0도 회전은 항등 행렬이다
/// - **채도**: Cb·Cr 벡터의 배율. 1배는 항등이다
/// - **휘도**: Y의 배율. 1배는 항등이다
///
/// 밴드 가중치로 섞은 뒤 한 번에 적용한다. 밴드마다 따로 적용하면 순서에 따라 결과가
/// 달라진다.
///
/// ## 무채색은 건드리지 않는다
///
/// 채도가 0이면 색상이 정의되지 않는다. 그런 화소에 색상 회전을 걸면 수치 잡음이
/// 색으로 증폭된다. 채도에 비례한 가중을 곱해 무채색 근처에서 자연히 0이 되게 한다.
fn apply_hsl(rgb: vec3<f32>) -> vec3<f32> {
    if params.hsl_active == 0u {
        return rgb;
    }

    let y = dot(rgb, LUMA_709);
    let cb = (rgb.b - y) / CB_SCALE;
    let cr = (rgb.r - y) / CR_SCALE;

    let chroma = sqrt(cb * cb + cr * cr);
    // 무채색에 가까우면 손대지 않는다. 0.001은 8비트로 4분의 1계조 아래다.
    if chroma < 0.001 {
        return rgb;
    }

    // 색상을 회전 수(0~1)로 잡는다. atan2의 결과를 그대로 쓰면 밴드 중심을 도 단위로
    // 적어야 해서 읽기 어렵다.
    // Cb·Cr 각도 0은 파랑 쪽이다. 순수 빨강(Rec.709)의 각도(0.2859회전)를 빼서 밴드 0이 빨강에
    // 오게 한다. 이전에는 이 보정이 없어 "빨강" 밴드가 파랑을 움직였다(roadmap_131 B5에서 발견).
    let hue_turns = atan2(cr, cb) / (2.0 * PI) - HSL_RED_TURNS;

    var hue_shift = 0.0;
    var sat_gain = 0.0;
    var lum_gain = 0.0;
    for (var b = 0u; b < HSL_BANDS; b = b + 1u) {
        let w = hsl_band_weight(hue_turns, b);
        if w <= 0.0 {
            continue;
        }
        let p = params.hsl[b].xyz;
        hue_shift = hue_shift + w * p.x;
        sat_gain = sat_gain + w * p.y;
        lum_gain = lum_gain + w * p.z;
    }
    // 주황(30°)·보라(270°): 기존 밴드 위에 겹쳐 더하는 ±30° 좁은 밴드(E2). 0이면 기여가 없다.
    if params.extension[0].w != 0.0 {
        for (var e = 0u; e < 2u; e = e + 1u) {
            let center = select(0.75, 1.0 / 12.0, e == 0u);
            var d = hue_turns - center;
            d = d - round(d);
            let x = abs(d) * 12.0;
            if x < 1.0 {
                let w = 0.5 * (1.0 + cos(PI * x));
                let p = params.extension[e].xyz;
                hue_shift = hue_shift + w * p.x;
                sat_gain = sat_gain + w * p.y;
                lum_gain = lum_gain + w * p.z;
            }
        }
    }

    // 회전. 0에서 정확히 항등이다.
    let angle = hue_shift * 2.0 * PI;
    let c = cos(angle);
    let s = sin(angle);
    let cb2 = cb * c - cr * s;
    let cr2 = cb * s + cr * c;

    let sat = max(0.0, 1.0 + sat_gain);
    let y2 = y * max(0.0, 1.0 + lum_gain);

    // Cb·Cr에서 RGB로 되돌린다. 녹색은 휘도 정의에서 유도한다 — 따로 저장하지 않으므로
    // 왕복이 대수적으로 닫힌다.
    let r = y2 + CR_SCALE * cr2 * sat;
    let b_ = y2 + CB_SCALE * cb2 * sat;
    let g = (y2 - LUMA_709.r * r - LUMA_709.b * b_) / LUMA_709.g;
    return vec3<f32>(r, g, b_);
}

/// 화이트 레벨을 넘는 밝기를 표현 범위 안으로 눌러 담는다.
///
/// ## 왜 필요한가
///
/// 하이라이트가 포화되면 채널이 **동시에** 잘리지 않는다. 화이트밸런스 승수가 다르므로
/// 중성 하이라이트에서도 녹색이 먼저, 적색이 나중에 잘린다. 그 시차 덕분에 첫 채널이
/// 잘린 뒤에도 남은 채널에 밝기 정보가 있다.
///
/// 실측으로 확인했다 — 포화 채널이 1~2개인 구역에서 노출을 0.5EV 내리면 밝기 순서가
/// 순위 상관 0.995 이상으로 되살아난다(`apps/highlightcheck`). **정보는 파이프라인을
/// 온전히 통과하고 있었고**, 없는 것은 1.0 위쪽을 담을 표현 범위뿐이었다.
///
/// ## 왜 매개변수인가 (기본값 1.0 = 끔)
///
/// `f(1) = 1`을 유지하면서 1보다 큰 입력을 보여주는 단조 함수는 **존재할 수 없다.**
/// 출력이 1을 넘을 수 없으므로 1 위쪽을 보여주려면 화이트를 1 아래로 내려야 한다.
/// 즉 하이라이트 디테일은 **화이트가 회색이 되는 대가**로만 얻는다.
///
/// 그 대가를 기본값으로 삼는 것은 제품의 룩에 대한 결정이고, 화질·색 하네스의
/// 기준선을 모두 무효화한다. 그래서 능력은 넣되 기본은 끄고, 켜는 판단을 분리했다.
///
/// ## 형태
///
/// [`tone_curve`]가 쓰는 확장 Reinhard 숄더와 같은 식이며 화이트 포인트만 다르다.
///
/// ```text
///   f(y) = y · (1 + y/H²) / (1 + y)
/// ```
///
/// `H = 1`이면 `f(y) = y(1+y)/(1+y) = y`로 **정확히 항등**이다. 근사가 아니라
/// 대수적으로 같으므로 기본값에서 결과가 한 비트도 바뀌지 않는다.
///
/// `f(H) = 1`이다 — 여유만큼 밝은 값이 정확히 화이트로 간다.
///
/// 휘도에만 적용하고 RGB를 비례로 조정한다. 채널마다 따로 적용하면 비율이 바뀌어
/// 색상이 틀어진다 — [`fit_to_gamut`]이 고친 것과 같은 종류의 실수다.
fn apply_highlight_headroom(rgb: vec3<f32>, headroom: f32) -> vec3<f32> {
    // 여유가 없으면 손대지 않는다. 대수적으로도 항등이지만 부동소수 오차조차 남기지
    // 않도록 일찍 돌려준다.
    if headroom <= 1.0 {
        return rgb;
    }
    let y = dot(rgb, LUMA_709);
    if y <= 1e-6 {
        return rgb;
    }
    let mapped = y * (1.0 + y / (headroom * headroom)) / (1.0 + y);
    return rgb * (mapped / y);
}

fn fit_to_gamut(rgb: vec3<f32>, target_luminance: f32) -> vec3<f32> {
    var out = rgb;

    // ── 아래쪽: 색역 밖의 색을 압축한다 ──────────────────────────────
    let floor_value = min(out.r, min(out.g, out.b));
    if floor_value < 0.0 {
        // floor < 0 <= target이므로 분모는 양수다. 하한은 target이 0에 붙는
        // 경계에서 0으로 나누지 않기 위한 것이다.
        let t = -floor_value / max(target_luminance - floor_value, 1e-6);
        out = mix(out, vec3<f32>(target_luminance), clamp(t, 0.0, 1.0));
    }

    // ── 위쪽: 표현 범위를 넘는 밝기를 되돌린다 ───────────────────────
    let peak = max(out.r, max(out.g, out.b));
    if peak > 1.0 {
        let t = (peak - 1.0) / max(peak - target_luminance, 1e-6);
        out = mix(out, vec3<f32>(target_luminance), clamp(t, 0.0, 1.0));
    }

    return out;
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

/// 출력 색공간의 전달 함수로 부호화한다. 감마 공간(Adobe RGB)이 아니면 sRGB 곡선이다.
fn encode_output(c: f32) -> f32 {
    if params.output[1].w != 0.0 {
        return pow(clamp(c, 0.0, 1.0), 1.0 / params.output[2].w);
    }
    return linear_to_srgb(c);
}

/// sRGB 축의 저장 곡선을 적용한 뒤 선형 작업 공간으로 되돌린다. HDR 범위는 보존한다.
fn camera_look_channel(value: f32, channel: u32) -> f32 {
    if value <= 0.0 || value >= 1.0 { return value; }
    let pos = clamp(linear_to_srgb(value) * 32.0, 0.0, 32.0);
    let index = min(u32(pos), 31u);
    let a = params.camera_look[index];
    let b = params.camera_look[index + 1u];
    // D3D12에서도 벡터 동적 인덱싱을 피한다.
    let va = select(select(a.x, a.y, channel == 1u), a.z, channel == 2u);
    let vb = select(select(b.x, b.y, channel == 1u), b.z, channel == 2u);
    let encoded = mix(va, vb, pos - f32(index));
    if encoded <= 0.04045 { return encoded / 12.92; }
    return pow((encoded + 0.055) / 1.055, 2.4);
}

/// 절대 센서 표본의 카메라 RGB — 블랙 차감·정규화·데모자이킹까지이며 화이트밸런스 전이다.
///
/// 이 값은 WB 조정과 무관하다. 디테일 경로는 이것을 선형 작업면에 담아 WB만 바뀔 때 데모자이킹을
/// 다시 하지 않는다(ADR-0123).
fn camera_sample(sensor_row: u32, sensor_col: u32) -> vec3<f32> {
    var rgb: vec3<f32>;
    if params.needs_demosaic == 1u {
        if params.cfa_size.x == 2u && params.cfa_size.y == 2u {
            // 2x2 베이어는 방향성 경로를 쓴다. 격자가 규칙적이라 "가로 또는 세로"라는
            // 방향 선택이 성립하고, ±2 위치가 중심과 같은 색이라 곡률을 직접 잴 수 있다.
            rgb = demosaic_bayer(sensor_row, sensor_col);
        } else if params.cfa_size.x == 6u && params.cfa_size.y == 6u {
            // X-Trans(6x6)는 두 전제가 모두 깨진다 — 전용 경로가 필요하다.
            rgb = demosaic_xtrans(sensor_row, sensor_col);
        } else {
            // 알려지지 않은 주기의 CFA. 거리 가중 평균은 어떤 배치에서도 동작한다.
            rgb = demosaic(sensor_row, sensor_col);
        }
    } else if params.channels >= 3u {
        // 이미 색이 분리된 데이터. 데모자이킹을 건너뛰고 채널을 그대로 읽는다.
        rgb = separated_sample(sensor_row, sensor_col);
    } else {
        // CFA도 아니고 다채널도 아닌 경우 — 흑백 센서다. 단일 값을 회색으로 쓴다.
        let v = linear_sample(sensor_row, sensor_col, COLOR_GREEN);
        rgb = vec3<f32>(v, v, v);
    }
    return rgb;
}

/// 카메라 RGB에 화이트밸런스·색 변환·원본 위치의 비네팅을 적용해 선형 sRGB로 만든다.
fn camera_to_linear(camera: vec3<f32>, sensor_row: u32, sensor_col: u32) -> vec3<f32> {
    var rgb = camera;
    // 화이트밸런스. 카메라가 기록한 승수를 채널에 적용한다.
    rgb = vec3<f32>(rgb.r * params.wb.r, rgb.g * params.wb.g, rgb.b * params.wb.b);

    // 카메라 색공간 → sRGB. 4번째 성분은 4채널 센서용이며 현재는 0이다.
    let src = vec4<f32>(rgb, 0.0);
    var srgb_linear = vec3<f32>(
        dot(params.matrix_r, src),
        dot(params.matrix_g, src),
        dot(params.matrix_b, src),
    );


    if params.lens_geometry.w != 0.0 && params.lens_vignette.x != 0.0 {
        let uv = (vec2<f32>(f32(sensor_col), f32(sensor_row)) - vec2<f32>(params.active_area.xy) + vec2<f32>(0.5)) / vec2<f32>(params.active_area.zw);
        let radius = sqrt(lens_radius_squared(uv)) / params.lens_vignette.y;
        let t = clamp((radius - params.lens_vignette.z) / (1.0 - params.lens_vignette.z), 0.0, 1.0);
        srgb_linear *= exp2(params.lens_vignette.x * t * t * (3.0 - 2.0 * t));
    }
    return srgb_linear;
}

/// 절대 센서 표본을 선형 sRGB로 현상하고 원본 위치의 비네팅을 톤 전에 적용한다.
fn lens_linear_sample(sensor_row: u32, sensor_col: u32) -> vec3<f32> {
    return camera_to_linear(camera_sample(sensor_row, sensor_col), sensor_row, sensor_col);
}

/// 원본 픽셀 반경 1의 밝기 유도 필터. 강도 0은 기존 산술을 그대로 반환한다.
fn denoise_sample(row: u32, col: u32) -> vec3<f32> {
    let center = lens_linear_sample(row, col);
    if params.denoise.x == 0.0 && params.denoise.y == 0.0 { return center; }
    let y = dot(center, LUMA_709);
    let sigma = 0.005 + 0.195 * (1.0 - params.denoise.z);
    var total = vec3<f32>(0.0);
    var weights = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let pos = clamp(vec2<i32>(i32(col)+dx, i32(row)+dy), vec2<i32>(params.active_area.xy), vec2<i32>(params.active_area.xy + params.active_area.zw - vec2<u32>(1u)));
            let sample = lens_linear_sample(u32(pos.y), u32(pos.x));
            let delta = dot(sample, LUMA_709) - y;
            let spatial = select(0.5, 1.0, dx == 0) * select(0.5, 1.0, dy == 0);
            let w = spatial / (1.0 + delta*delta/(sigma*sigma));
            total += sample*w;
            weights += w;
        }
    }
    let average = total/weights;
    let ay = dot(average, LUMA_709);
    return center + vec3<f32>(params.denoise.x*(ay-y)) + params.denoise.y*((average-vec3<f32>(ay))-(center-vec3<f32>(y)));
}

/// 노이즈 감소 후 휘도의 tent unsharp. 차이 문턱과 ±0.1 상한으로 증폭을 제한한다.
fn sharpen_sample(row: u32, col: u32) -> vec3<f32> {
    let center = denoise_sample(row,col);
    if params.sharpen.x == 0.0 { return center; }
    let r = i32(params.sharpen.y);
    var total = 0.0;
    var weights = 0.0;
    for (var dy = -r; dy <= r; dy++) {
        for (var dx = -r; dx <= r; dx++) {
            let pos = clamp(vec2<i32>(i32(col)+dx, i32(row)+dy), vec2<i32>(params.active_area.xy), vec2<i32>(params.active_area.xy+params.active_area.zw-vec2<u32>(1u)));
            let w = f32((r+1-abs(dx))*(r+1-abs(dy)));
            total += dot(denoise_sample(u32(pos.y),u32(pos.x)),LUMA_709)*w;
            weights += w;
        }
    }
    let detail = dot(center,LUMA_709)-total/weights;
    let delta = clamp(params.sharpen.x*sign(detail)*max(abs(detail)-params.sharpen.z,0.0),-0.1,0.1);
    return center+vec3<f32>(delta);
}

/// 전체 활성 영역과 센서 방향 중심으로 픽셀 등방성 반경을 계산한다.
fn lens_radius_squared(uv: vec2<f32>) -> f32 {
    let dims = vec2<f32>(params.active_area.zw);
    let aspect = dims / max(dims.x, dims.y);
    let center = params.lens_geometry.yz;
    let far = max(center, vec2<f32>(1.0) - center) * aspect;
    let delta = (uv - center) * aspect;
    return dot(delta, delta) / dot(far, far);
}

/// 한 출력 픽셀의 센서 현상과 사용자 보정을 수행한다.
// 디테일 분리 패스에서도 같은 렌즈 역표본 좌표를 계산한다.
fn mask_source_uv(gid:vec2<u32>)->vec2<f32> {
    let dims=vec2<f32>(params.active_area.zw);
    if params.lens_geometry.w==0.0 {
        return (vec2<f32>(params.tile_origin + gid*params.scale - params.active_area.xy)+vec2<f32>(0.5))/dims;
    }
    let output_size=max(params.active_area.zw/params.scale,vec2<u32>(1u));
    let index=(params.tile_origin-params.active_area.xy)/params.scale+gid;
    let q=(vec2<f32>(index)+vec2<f32>(0.5))/vec2<f32>(output_size);
    let center=params.lens_geometry.yz;
    let p=center+(q-center)*(1.0+params.lens_geometry.x*lens_radius_squared(q));
    let pixel=clamp(p*dims-vec2<f32>(0.5),vec2<f32>(0.0),dims-vec2<f32>(1.0));
    return (pixel+vec2<f32>(0.5))/dims;
}

// 래스터 마스크 슬롯(종류4)의 R8 격자. 래스터가 아닌 슬롯은 0인 1×1 텍스처다.
@group(2) @binding(0) var mask_raster0: texture_2d<f32>;
@group(2) @binding(1) var mask_raster1: texture_2d<f32>;
@group(2) @binding(2) var mask_raster2: texture_2d<f32>;
@group(2) @binding(3) var mask_raster3: texture_2d<f32>;
@group(2) @binding(4) var mask_raster_sampler: sampler;
// 텍스처·부분 대비·안개 제거의 안내 영상(카메라 RGB 평균). 5는 촘촘, 6은 성긴 층이다.
@group(2) @binding(5) var guide_fine: texture_2d<f32>;
@group(2) @binding(6) var guide_coarse: texture_2d<f32>;

/// 카메라 RGB 평균에 WB·색 행렬을 적용해 선형 sRGB로 만든다(비네팅 제외).
fn guide_to_linear(camera: vec3<f32>) -> vec3<f32> {
    let src = vec4<f32>(camera.r * params.wb.r, camera.g * params.wb.g, camera.b * params.wb.b, 0.0);
    return vec3<f32>(dot(params.matrix_r, src), dot(params.matrix_g, src), dot(params.matrix_b, src));
}

/// 원본 정규화 좌표의 안내 영상 표본(선형 sRGB).
fn guide_sample(coarse: bool, p: vec2<f32>) -> vec3<f32> {
    let q = clamp(p, vec2<f32>(0.0), vec2<f32>(1.0));
    if coarse {
        return guide_to_linear(textureSampleLevel(guide_coarse, mask_raster_sampler, q, 0.0).rgb);
    }
    return guide_to_linear(textureSampleLevel(guide_fine, mask_raster_sampler, q, 0.0).rgb);
}

/// 안개 제거(Lightroom Dehaze). 성긴 층의 dark channel로 투과율을 추정한다.
///
/// 양수는 `J = (I − A)/t + A`로 안개를 걷어 내고(t 하한 0.3), 음수는 대기광 쪽으로 섞어
/// 안개를 더한다. 대기광은 휘도만 쓴다 — 채널별 대기광은 푸른 하늘·물에서 색이 크게 틀어졌다.
/// 값이 0이면 그대로 돌려준다.
fn apply_dehaze(rgb: vec3<f32>, coarse: vec3<f32>, amount: f32) -> vec3<f32> {
    if amount == 0.0 {
        return rgb;
    }
    let a = vec3<f32>(max(dot(guide_to_linear(params.guide.xyz), LUMA_709), 1e-4));
    if amount < 0.0 {
        return mix(rgb, a, -amount * 0.5);
    }
    let dark = max(min(coarse.r, min(coarse.g, coarse.b)) / a.x, 0.0);
    let t = clamp(1.0 - 0.7 * amount * dark, 0.3, 1.0);
    return max((rgb - a) / t + a, vec3<f32>(0.0));
}

/// 텍스처·부분 대비(Lightroom Texture/Clarity). 톤 곡선 뒤 출력 휘도의 중간 톤에만 건다.
///
/// `texture_band`는 log2(화소/촘촘한 층), `clarity_band`는 log2(촘촘/성긴 층)이다. 대역마다
/// 비율을 늘이거나(양수) 줄여(음수) 세부 대비를 바꾼다. 검정·흰색 끝은 가중치 0이다.
fn apply_local_contrast(
    rgb: vec3<f32>,
    texture_band: f32,
    clarity_band: f32,
    texture: f32,
    clarity: f32,
) -> vec3<f32> {
    if texture == 0.0 && clarity == 0.0 {
        return rgb;
    }
    let lum = dot(rgb, LUMA_709);
    if lum <= 1e-6 {
        return rgb;
    }
    let p = pow(min(lum, 1.0), 1.0 / 2.2);
    let weight = 4.0 * p * (1.0 - p);
    return rgb * exp2(weight * (texture * 0.6 * texture_band + clarity * 0.6 * clarity_band));
}

// CPU RasterMask::sample과 같은 칸 중심·가장자리 유지 쌍선형 표본(하드웨어 선형 필터).
fn mask_raster_sample(slot:u32,p:vec2<f32>)->f32 {
    let q=clamp(p,vec2<f32>(0.0),vec2<f32>(1.0));
    switch slot {
        case 0u: {return textureSampleLevel(mask_raster0,mask_raster_sampler,q,0.0).r;}
        case 1u: {return textureSampleLevel(mask_raster1,mask_raster_sampler,q,0.0).r;}
        case 2u: {return textureSampleLevel(mask_raster2,mask_raster_sampler,q,0.0).r;}
        default: {return textureSampleLevel(mask_raster3,mask_raster_sampler,q,0.0).r;}
    }
}

// 마스크의 정규 고정 payload를 읽는다.
// 0~575는 첫 묶음(마스크 1~4), 576~1151은 두 번째 묶음(마스크 5~8, G2)이다.
fn mask_value(i:u32)->f32 {
    if i < 576u {return params.mask_data[i/4u][i%4u];}
    let j = i - 576u;
    return params.mask_data2[j/4u][j%4u];
}
// CPU와 같은 연속 페더를 계산한다.
fn mask_feather(distance:f32,hardness:f32)->f32 {
    let t=clamp((1.0-distance)/max(1.0-hardness,0.0001),0.0,1.0);return t*t*(3.0-2.0*t);
}
// 원본 좌표에서 선형/방사/브러시 선분/래스터 격자를 순서대로 합성한다.
fn mask_weight(p:vec2<f32>,start:u32)->f32 {
    let kind=mask_value(start);
    if kind==0.0 || mask_value(start+1u)==0.0 {return 0.0;}
    let a=vec2<f32>(mask_value(start+4u),mask_value(start+5u));
    let b=vec2<f32>(mask_value(start+6u),mask_value(start+7u));
    let d=b-a;let len=max(dot(d,d),0.000001);var weight=0.0;
    if kind==1.0 {
        let t=clamp(dot(p-a,d)/len,0.0,1.0);
        let v=clamp((t-0.5)/max(mask_value(start+8u),0.0001)+0.5,0.0,1.0);weight=v*v*(3.0-2.0*v);
    }
    if kind==2.0 {weight=mask_feather(length(p-a)/sqrt(len),1.0-mask_value(start+8u));}
    if kind==4.0 {weight=mask_raster_sample(start/144u,p);}
    if kind==3.0 {
        let n=u32(mask_value(start+12u));
        for(var i=0u;i<n;i++) {
            let j=start+16u+i*8u;
            let a=vec2<f32>(mask_value(j),mask_value(j+1u));let b=vec2<f32>(mask_value(j+2u),mask_value(j+3u));let d=b-a;
            let t=clamp(dot(p-a,d)/max(dot(d,d),1e-12),0.0,1.0);
            let opacity=mask_value(j+6u);
            let coverage=mask_feather(length(p-a-t*d)/mask_value(j+4u),mask_value(j+5u))*abs(opacity);
            if opacity>=0.0 {weight+=coverage*(1.0-weight);} else {weight*=1.0-coverage;}
        }
    }
    if mask_value(start+2u)!=0.0 {weight=1.0-weight;}
    return weight*mask_value(start+3u);
}
/// 범위 마스크 가중치(E6, `MaskLocals::range_weight`와 같은 식). `rgb`는 노출 적용 뒤 선형 값이다.
fn range_weight(mask: u32, rgb: vec3<f32>) -> f32 {
    let kind = local_value(mask, 9u);
    if kind == 0.0 {
        return 1.0;
    }
    if kind == 0.5 {
        let v = pow(clamp(dot(rgb, LUMA_709), 0.0, 1.0), 1.0 / 2.2);
        let s = 0.01 + 0.2 * local_value(mask, 12u);
        let low = local_value(mask, 10u);
        let high = local_value(mask, 11u);
        return smoothstep(low - s, low + s, v) * (1.0 - smoothstep(high - s, high + s, v));
    }
    let y = dot(rgb, LUMA_709);
    let cb = (rgb.b - y) / CB_SCALE;
    let cr = (rgb.r - y) / CR_SCALE;
    if sqrt(cb * cb + cr * cr) < 0.001 {
        return 0.0;
    }
    let hue = atan2(cr, cb) / (2.0 * PI) - HSL_RED_TURNS;
    var d = hue - local_value(mask, 13u);
    d = d - round(d);
    let width = 0.02 + 0.2 * local_value(mask, 14u);
    return 1.0 - smoothstep(width * 0.5, width, abs(d));
}

/// 여덟 마스크의 이 화소 가중치. 마스크가 없으면 0이다. 톤 단계와 끝의 국소 노출이 함께 쓴다.
/// 범위 마스크가 있으면 그 가중치를 곱한다(교차). 지역 벡터의 동적 색인 대신 배열을 쓴다
/// (D3D12 FXC가 벡터 동적 색인을 거부한 적이 있다).
fn mask_weights(p: vec2<f32>, rgb: vec3<f32>) -> array<f32, 8> {
    var w: array<f32, 8>;
    if params.mask_active.x == 0u {
        return w;
    }
    let count = select(4u, 8u, params.mask_active.y != 0u);
    for (var i = 0u; i < count; i++) {
        var v = mask_weight(p, i * 144u);
        if params.mask_local.x != 0u && v > 0.0 {
            v = v * range_weight(i, rgb);
        }
        w[i] = v;
    }
    return w;
}

/// 마스크 `mask`(0~7)의 로컬 슬롯 값.
fn local_value(mask: u32, slot: u32) -> f32 {
    if mask < 4u {
        return params.mask_locals[mask * 4u + slot / 4u][slot % 4u];
    }
    return params.mask_locals2[(mask - 4u) * 4u + slot / 4u][slot % 4u];
}

/// 전역 슬라이더에 마스크 가중치 × 로컬 값을 더한 이 화소의 톤 값(Lightroom 로컬 보정과 같은 식).
fn pixel_tone(weights: array<f32, 8>) -> Tone {
    var t = Tone(
        params.contrast,
        params.shadows,
        params.highlights,
        params.basic[0].x,
        params.basic[0].y,
        params.basic[0].z,
        params.basic[0].w,
        params.basic[1].x,
        params.basic[1].z,
    );
    if params.mask_local.x == 0u {
        return t;
    }
    for (var i = 0u; i < 8u; i++) {
        let w = weights[i];
        if w <= 0.0 {
            continue;
        }
        t.contrast = t.contrast * exp2(w * local_value(i, 0u));
        t.highlights = t.highlights + w * local_value(i, 1u);
        t.shadows = t.shadows + w * local_value(i, 2u);
        t.whites = t.whites + w * local_value(i, 3u);
        t.blacks = t.blacks + w * local_value(i, 4u);
        t.texture = t.texture + w * local_value(i, 5u);
        t.clarity = t.clarity + w * local_value(i, 6u);
        t.dehaze = t.dehaze + w * local_value(i, 7u);
        t.saturation = t.saturation + w * local_value(i, 8u);
    }
    t.highlights = clamp(t.highlights, -1.0, 1.0);
    t.shadows = clamp(t.shadows, -1.0, 1.0);
    t.whites = clamp(t.whites, -1.0, 1.0);
    t.blacks = clamp(t.blacks, -1.0, 1.0);
    t.texture = clamp(t.texture, -1.0, 1.0);
    t.clarity = clamp(t.clarity, -1.0, 1.0);
    t.dehaze = clamp(t.dehaze, -1.0, 1.0);
    t.saturation = clamp(t.saturation, -1.0, 1.0);
    return t;
}

// 렌더 v3: 국소 노출과 적/청 EV를 색 보정 뒤에 적용한다.
fn apply_masks(input:vec3<f32>,weights:array<f32, 8>)->vec3<f32> {
    if params.mask_active.x==0u {return input;}
    var rgb=input;
    for(var i=0u;i<8u;i++) {
        let start=i*144u;let w=weights[i];let ev=mask_value(start+9u);
        rgb*=exp2(vec3<f32>(ev+mask_value(start+10u),ev,ev+mask_value(start+11u))*w);
    }
    return rgb;
}

// 고정 vec4 payload의 스칼라를 읽는다.
fn color_value(i: u32) -> f32 { return params.color_data[i / 4u][i % 4u]; }
// 검증된 최대 8점의 선형 보간. HDR/음수는 끝점 이동량을 연장한다.
fn free_curve(x: f32, channel: u32) -> f32 {
    let start = channel * 17u;
    let n = u32(color_value(start));
    if n == 0u { return x; }
    if x <= 0.0 { return x + color_value(start + 2u); }
    if x >= 1.0 { return x + color_value(start + 2u*n) - 1.0; }
    for (var i=1u; i<n; i++) {
        let ax = color_value(start+1u+(i-1u)*2u);
        let ay = color_value(start+2u+(i-1u)*2u);
        let bx = color_value(start+1u+i*2u);
        let by = color_value(start+2u+i*2u);
        if x <= bx {
            if ax == ay && bx == by { return x; }
            return ay + (x-ax)/(bx-ax)*(by-ay);
        }
    }
    return x;
}
// 마스터/RGB 곡선 뒤 합이 1인 연속 영역 가중치로 RGB EV를 적용한다.
fn apply_color_edit(input: vec3<f32>) -> vec3<f32> {
    if params.color_active.x == 0u { return input; }
    var rgb = vec3<f32>(free_curve(free_curve(input.r,0u),1u),free_curve(free_curve(input.g,0u),2u),free_curve(free_curve(input.b,0u),3u));
    let y = clamp(dot(rgb,LUMA_709),0.0,1.0);
    let weights = vec3<f32>((1.0-y)*(1.0-y),2.0*y*(1.0-y),y*y);
    for (var c=0u; c<3u; c++) {
        let ev = weights.x*color_value(68u+c)+weights.y*color_value(71u+c)+weights.z*color_value(74u+c);
        rgb[c] *= exp2(ev);
    }
    return rgb;
}

/// 이 출력 픽셀의 활성 영역 정규 좌표(렌즈 왜곡 보정 뒤 화면 위치).
fn output_uv(gid: vec2<u32>) -> vec2<f32> {
    let output_size = max(params.active_area.zw / params.scale, vec2<u32>(1u));
    let index = (params.tile_origin - params.active_area.xy) / params.scale + gid;
    return (vec2<f32>(index) + vec2<f32>(0.5)) / vec2<f32>(output_size);
}

/// 정수 격자점의 0~1 해시(타일·배율과 무관하게 같은 점은 같은 값).
fn grain_hash(p: vec2<i32>) -> f32 {
    var h = u32(p.x) * 0x8da6b343u ^ u32(p.y) * 0xd8163841u;
    h = (h ^ (h >> 13u)) * 0x85ebca6bu;
    h = h ^ (h >> 16u);
    return f32(h & 0xffffu) / 65535.0;
}

/// 값 잡음: 격자 해시를 부드럽게(거칠기 0) 또는 각지게(거칠기 1) 잇는다.
fn grain_noise(p: vec2<f32>, roughness: f32) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let s = mix(f * f * (3.0 - 2.0 * f), step(vec2<f32>(0.5), f), roughness * 0.6);
    let a = grain_hash(i);
    let b = grain_hash(i + vec2<i32>(1, 0));
    let c = grain_hash(i + vec2<i32>(0, 1));
    let d = grain_hash(i + vec2<i32>(1, 1));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

/// 파라메트릭 곡선 제어점 i(0~5)의 x·y·접선.
fn curve_point(i: u32) -> vec3<f32> {
    if i == 0u {
        return vec3<f32>(0.0, 0.0, params.extension[4].x);
    }
    if i == 5u {
        return vec3<f32>(1.0, 1.0, params.extension[5].y);
    }
    var t = params.extension[5].x;
    if i < 4u {
        t = params.extension[4][i];
    }
    return vec3<f32>(params.extension[2][i - 1u], params.extension[3][i - 1u], t);
}

/// 파라메트릭 곡선(단조 3차 에르미트). `photo_core::extension::parametric`과 같은 식이다.
fn parametric_curve(x: f32) -> f32 {
    let v = clamp(x, 0.0, 1.0);
    var i = 4u;
    for (var k = 0u; k < 5u; k = k + 1u) {
        if v <= curve_point(k + 1u).x {
            i = k;
            break;
        }
    }
    let a = curve_point(i);
    let b = curve_point(i + 1u);
    let h = b.x - a.x;
    let u = (v - a.x) / h;
    let u2 = u * u;
    let u3 = u2 * u;
    let y = (2.0 * u3 - 3.0 * u2 + 1.0) * a.y + (u3 - 2.0 * u2 + u) * h * a.z
        + (-2.0 * u3 + 3.0 * u2) * b.y + (u3 - u2) * h * b.z;
    return clamp(y, 0.0, 1.0);
}

/// 한 채널에 파라메트릭 곡선을 건다. 0 이하·1 이상은 그대로 둔다.
fn parametric_channel(v: f32) -> f32 {
    if v > 0.0 && v < 1.0 {
        return pow(parametric_curve(pow(v, 1.0 / 2.2)), 2.2);
    }
    return v;
}

/// 채널마다 지각(감마 2.2) 공간에서 파라메트릭 곡선을 건다. 1을 넘는 값은 그대로 둔다.
fn apply_parametric(rgb: vec3<f32>) -> vec3<f32> {
    // 채널을 풀어 쓴다(지역 벡터 동적 색인 회피).
    return vec3<f32>(parametric_channel(rgb.r), parametric_channel(rgb.g), parametric_channel(rgb.b));
}

/// 자르기 후 비네팅과 그레인(Lightroom Effects). 좌표는 최종 자르기 사진 기준이다.
fn apply_effects(input: vec3<f32>, gid: vec2<u32>) -> vec3<f32> {
    let uv = output_uv(gid);
    let crop = vec2<f32>(
        dot(params.effects[2].xyz, vec3<f32>(uv, 1.0)),
        dot(params.effects[3].xyz, vec3<f32>(uv, 1.0)),
    );
    let size = vec2<f32>(params.effects[2].w, params.effects[3].w);
    var rgb = input;
    let amount = params.effects[0].x;
    if amount != 0.0 {
        // 원형도 0은 사진 모양 타원, 1은 원, −1은 더 각진 모양이다.
        let aspect = size / max(size.x, size.y);
        var d = (crop - vec2<f32>(0.5)) * 2.0;
        let round = params.effects[0].z;
        let circle = d * aspect / max(aspect.x, aspect.y);
        d = mix(d, circle, max(round, 0.0));
        let power = mix(2.0, 6.0, max(-round, 0.0));
        let r = pow(pow(abs(d.x), power) + pow(abs(d.y), power), 1.0 / power);
        let start = mix(0.35, 1.2, params.effects[0].y);
        let width = mix(0.05, 1.0, params.effects[0].w);
        let t = smoothstep(start - width * 0.5, start + width * 0.5, r);
        if amount < 0.0 {
            rgb = rgb * (1.0 + amount * t);
        } else {
            rgb = mix(rgb, vec3<f32>(1.0), amount * t);
        }
    }
    let grain = params.effects[1].x;
    if grain != 0.0 {
        // 크기 0~1은 출력 기준 1~5px 알갱이다. 두 옥타브를 섞어 필름처럼 불규칙하게 한다.
        let cell = mix(1.0, 5.0, params.effects[1].y);
        let p = crop * size / cell;
        let roughness = params.effects[1].z;
        let n = grain_noise(p, roughness) * 0.65 + grain_noise(p * 2.3 + vec2<f32>(17.0), roughness) * 0.35;
        let lum = max(dot(rgb, LUMA_709), 0.0);
        // 중간 밝기에서 가장 잘 보이고 검정·흰색 끝에서는 줄인다(지각 공간 기준).
        let v = pow(clamp(lum, 0.0, 1.0), 1.0 / 2.2);
        let weight = 4.0 * v * (1.0 - v);
        rgb = rgb * max(1.0 + grain * 0.6 * weight * (n - 0.5) * 2.0, 0.0);
    }
    return rgb;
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

    var positions: array<vec2<u32>,4>;
    positions[0] = vec2<u32>(sensor_col,sensor_row);
    var fraction = vec2<f32>(0.0);
    if params.lens_geometry.w != 0.0 {
        let dims = vec2<f32>(params.active_area.zw);
        let output_size = max(params.active_area.zw / params.scale, vec2<u32>(1u));
        let index = (params.tile_origin - params.active_area.xy) / params.scale + gid.xy;
        let q = (vec2<f32>(index) + vec2<f32>(0.5)) / vec2<f32>(output_size);
        let center = params.lens_geometry.yz;
        var p = q;
        if params.lens_geometry.x != 0.0 {
            p = center + (q - center) * (1.0 + params.lens_geometry.x * lens_radius_squared(q));
        }
        if any(p < vec2<f32>(0.0)) || any(p > vec2<f32>(1.0)) {
            textureStore(output, vec2<i32>(gid.xy), vec4<f32>(0.0, 0.0, 0.0, 1.0));
            return;
        }
        let pixel = clamp(p * dims - vec2<f32>(0.5), vec2<f32>(0.0), dims - vec2<f32>(1.0));
        let low = vec2<u32>(floor(pixel));
        let high = min(low + vec2<u32>(1u), params.active_area.zw - vec2<u32>(1u));
        let f = fract(pixel);
        let origin = params.active_area.xy;
        positions[0] = origin + low;
        positions[1] = origin + vec2<u32>(high.x,low.y);
        positions[2] = origin + vec2<u32>(low.x,high.y);
        positions[3] = origin + high;
        fraction = f;
    }
    // 동적 표본 수를 사용해 거대한 CFA/필터 본문을 다섯 번 인라인하는 컴파일 비용을 막는다.
    var samples: array<vec3<f32>,4>;
    let count = select(1u,4u,params.lens_geometry.w != 0.0);
    for (var i=0u; i<count; i++) {
        samples[i] = sharpen_sample(positions[i].y,positions[i].x);
    }
    var srgb_linear = samples[0];
    if params.lens_geometry.w != 0.0 {
        srgb_linear = mix(mix(samples[0],samples[1],fraction.x),mix(samples[2],samples[3],fraction.x),fraction.y);
    }

    // 선택한 외관 곡선은 사용자 보정 앞에 적용한다. 끔이면 기존 산술을 그대로 유지한다.
    // (디테일 단계는 위 표식에서 main을 자르므로 이 블록은 직접 경로와 톤 단계에만 들어간다.)
    // 국소 대비·안개 제거는 사진 전체의 저해상도 안내 영상과 비교한다. 노출 앞의 선형 값을 쓰므로
    // 대역 비율은 노출과 무관하다. 조절이 모두 0이거나 안내 영상이 없으면 건너뛴다.
    // 마스크 가중치는 한 번만 계산해 로컬 톤 값과 끝의 국소 노출이 함께 쓴다(E5).
    let weights = mask_weights(mask_source_uv(gid.xy), srgb_linear * exp2(params.exposure_ev));
    let tone = pixel_tone(weights);
    var texture_band = 0.0;
    var clarity_band = 0.0;
    if params.guide.w != 0.0 && (tone.texture != 0.0 || tone.clarity != 0.0 || tone.dehaze != 0.0) {
        let uv = mask_source_uv(gid.xy);
        let fine = guide_sample(false, uv);
        let coarse = guide_sample(true, uv);
        let lp = max(dot(srgb_linear, LUMA_709), 1e-5);
        let lf = max(dot(fine, LUMA_709), 1e-5);
        let lc = max(dot(coarse, LUMA_709), 1e-5);
        texture_band = clamp(log2(lp / lf), -2.0, 2.0);
        clarity_band = clamp(log2(lf / lc), -2.0, 2.0);
        srgb_linear = apply_dehaze(srgb_linear, coarse, tone.dehaze);
    }

    if params.look_active != 0u {
        srgb_linear = vec3<f32>(
            camera_look_channel(srgb_linear.r, 0u),
            camera_look_channel(srgb_linear.g, 1u),
            camera_look_channel(srgb_linear.b, 2u),
        );
    }

    // 노출 보정. EV는 2의 거듭제곱이므로 선형 공간에서 곱셈이다.
    srgb_linear = srgb_linear * exp2(params.exposure_ev);
    // 노출 뒤 1을 넘은 정도. 밝은 영역을 누를 때 잘린 하이라이트를 탈색하는 데 쓴다.
    let overflow = max(srgb_linear.r, max(srgb_linear.g, srgb_linear.b)) - 1.0;

    // 톤 곡선. 노출 뒤, 감마 앞이다 — 곡선은 **선형 공간의 장면 값**에 걸어야 하고,
    // 감마를 먼저 적용하면 곡선의 축(중간 회색)이 엉뚱한 곳에 놓인다.
    // 블랙·화이트 포인트. 톤 곡선 **앞**이다 — 곡선이 다룰 입력 범위를 먼저 정한다.
    srgb_linear = apply_levels(srgb_linear, params.black_point, params.white_point);

    srgb_linear = apply_tone(srgb_linear, tone);
    srgb_linear = apply_local_contrast(srgb_linear, texture_band, clarity_band, tone.texture, tone.clarity);
    // 파라메트릭 곡선(E3). Basic 톤 뒤, 색 조절 앞이다.
    if params.extension[1].w != 0.0 {
        srgb_linear = apply_parametric(srgb_linear);
    }
    srgb_linear = desaturate_compressed_highlights(srgb_linear, overflow, tone);

    // 색상·채도·휘도 조절. 톤 곡선 **뒤**다 — 밝기가 정해진 뒤에 색을 다루어야
    // 밴드 가중치가 의도한 색에 걸린다. 채도를 올리면 색역 밖으로 나갈 수 있고
    // 그것은 뒤의 색역 맞춤이 처리한다.
    srgb_linear = apply_hsl(srgb_linear);
    srgb_linear = apply_vibrance_saturation(srgb_linear, tone.saturation);
    // 흑백 처리(V). 색상 믹서의 광도가 흑백 혼합 역할을 하고, 뒤의 색 보정으로 분할 톤을 줄 수 있다.
    if params.basic[1].w != 0.0 {
        srgb_linear = vec3<f32>(dot(srgb_linear, LUMA_709));
    }
    srgb_linear = apply_color_edit(srgb_linear);
    srgb_linear = apply_masks(srgb_linear, weights);

    // 화이트 레벨을 넘는 밝기를 표현 범위로 눌러 담는다. 색역 맞춤 **앞**이어야 한다 —
    // 색역 맞춤은 목표 휘도를 0~1로 자르므로, 1을 넘는 휘도가 먼저 정리되어야 혼합
    // 대상이 의미를 갖는다.
    srgb_linear = apply_highlight_headroom(srgb_linear, params.highlight_headroom);

    // 범위를 넘는 색을 색상을 유지한 채 되돌린다. 목표 휘도는 톤 곡선이 의도한 밝기다.
    //
    // 휘도를 0~1로 자르는 것은 **의도된 것**이다. 혼합 대상이 표현 가능한 회색이어야
    // 하며, 그러지 않으면 혼합해도 범위 안으로 들어오지 않는다.
    let target_luminance = clamp(dot(srgb_linear, LUMA_709), 0.0, 1.0);
    // 출력 색공간이 sRGB가 아니면 색역 맞춤 앞에서 목표 원색으로 옮긴다. 백색이 같아(D65)
    // 휘도·회색은 그대로이므로 sRGB 기준 목표 휘도를 그대로 쓴다.
    if params.output[0].w != 0.0 {
        srgb_linear = vec3<f32>(
            dot(params.output[0].xyz, srgb_linear),
            dot(params.output[1].xyz, srgb_linear),
            dot(params.output[2].xyz, srgb_linear),
        );
    }
    srgb_linear = fit_to_gamut(srgb_linear, target_luminance);

    // 자르기 후 효과는 표현 범위로 정리된 값에 건다. 먼저 걸면 센서에서 잘린 흰색(채널이 1을
    // 넘는 WB 비율)이 어두워지며 자홍으로 드러난다(DJI 흰 벽에서 확인).
    if params.effects[1].w != 0.0 {
        srgb_linear = clamp(apply_effects(srgb_linear, gid.xy), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    // 클리핑 표시(J, 화면 전용): 채널이 흰색에 닿으면 빨강, 모든 채널이 검정이면 파랑.
    if params.display.x != 0u {
        let top = max(srgb_linear.r, max(srgb_linear.g, srgb_linear.b));
        if top >= 0.999 {
            srgb_linear = vec3<f32>(1.0, 0.0, 0.0);
        } else if top <= 0.0005 {
            srgb_linear = vec3<f32>(0.0, 0.3, 1.0);
        }
    }

    let out_color = vec4<f32>(
        encode_output(srgb_linear.r),
        encode_output(srgb_linear.g),
        encode_output(srgb_linear.b),
        1.0,
    );
    textureStore(output, vec2<i32>(i32(gid.x), i32(gid.y)), out_color);
}
